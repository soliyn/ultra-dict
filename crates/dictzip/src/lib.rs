//! Random access to gzip files, fast for dictzip ones.
//!
//! A dictzip file is gzip whose deflate stream is fully flushed every
//! `chunk` bytes of input, so each chunk decompresses on its own. Its `RA`
//! extra field lists every chunk's compressed size. Plain gzip has no such
//! table and can only be read from the start.
//!
//! The DSL reader uses it for `.dsl.dz` files. It has no app code and
//! doesn't log.

use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use flate2::read::MultiGzDecoder;
use flate2::{Decompress, FlushDecompress, Status};

/// The first two bytes of every gzip file.
pub const MAGIC: [u8; 2] = [0x1F, 0x8B];

/// An opened gzip file.
#[derive(Debug)]
pub struct Gzip {
    path: PathBuf,
    /// Uncompressed length, from the trailer (modulo 4 GiB).
    len: u64,
    index: Option<ChunkIndex>,
}

/// The chunk table of a dictzip file.
#[derive(Debug)]
struct ChunkIndex {
    /// Uncompressed bytes per chunk (the last one may be shorter).
    chunk_len: u64,
    /// Where each chunk's compressed bytes start in the file, and one more
    /// entry for where the last one ends.
    starts: Vec<u64>,
    /// The chunk decompressed last, as reads usually stay within one.
    cached: Mutex<Option<(usize, Arc<Vec<u8>>)>>,
}

impl Gzip {
    /// Opens a gzip file, reading its header and, for dictzip, its chunk
    /// table. Anything that isn't gzip is `InvalidData`.
    pub fn open(path: &Path) -> io::Result<Self> {
        let mut file = File::open(path)?;
        let file_len = file.metadata()?.len();
        let mut header = BufReader::new(&mut file);
        let index = read_header(&mut header)?;
        let data_start = header.stream_position()?;
        if file_len < data_start + 8 {
            return Err(corrupt("gzip file ends early"));
        }
        file.seek(SeekFrom::End(-4))?;
        let mut size = [0u8; 4];
        file.read_exact(&mut size)?;
        let index = index.map(|(chunk_len, sizes)| {
            let mut starts = Vec::with_capacity(sizes.len() + 1);
            starts.push(data_start);
            for size in sizes {
                starts.push(starts.last().unwrap() + u64::from(size));
            }
            ChunkIndex { chunk_len: u64::from(chunk_len), starts, cached: Mutex::default() }
        });
        if index.as_ref().is_some_and(|index| *index.starts.last().unwrap() > file_len) {
            return Err(corrupt("dictzip chunk table runs past the end of the file"));
        }
        Ok(Self { path: path.to_owned(), len: u64::from(u32::from_le_bytes(size)), index })
    }

    /// Uncompressed length in bytes (modulo 4 GiB, as gzip records it).
    pub fn len(&self) -> u64 {
        self.len
    }

    /// Whether the uncompressed data is empty (or a multiple of 4 GiB).
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// A reader of the uncompressed bytes from `offset` to the end.
    pub fn reader_at(&self, offset: u64) -> io::Result<Box<dyn BufRead + '_>> {
        let file = File::open(&self.path)?;
        match &self.index {
            Some(index) => {
                let chunk = usize::try_from(offset / index.chunk_len).unwrap_or(usize::MAX);
                let skip = (offset % index.chunk_len) as usize;
                Ok(Box::new(BufReader::new(Chunks { index, file, next: chunk, current: None, pos: skip })))
            }
            None => {
                // Without a chunk table, decompress from the start and skip.
                let mut reader = BufReader::new(MultiGzDecoder::new(BufReader::new(file)));
                io::copy(&mut (&mut reader).take(offset), &mut io::sink())?;
                Ok(Box::new(reader))
            }
        }
    }
}

/// Reads the gzip header up to the compressed data, and returns the chunk
/// length and compressed chunk sizes from its `RA` field, if it has one.
fn read_header(reader: &mut impl Read) -> io::Result<Option<(u16, Vec<u16>)>> {
    let mut fixed = [0u8; 10];
    reader.read_exact(&mut fixed)?;
    if fixed[..2] != MAGIC || fixed[2] != 8 {
        return Err(corrupt("not a gzip file"));
    }
    let flags = fixed[3];
    let mut index = None;
    if flags & 0x04 != 0 {
        let len = read_u16(reader)?;
        let mut extra = vec![0u8; usize::from(len)];
        reader.read_exact(&mut extra)?;
        let mut rest = &extra[..];
        while rest.len() >= 4 {
            let id = &rest[..2];
            let len = usize::from(u16::from_le_bytes([rest[2], rest[3]]));
            let data = rest.get(4..4 + len).ok_or_else(|| corrupt("gzip extra field is cut short"))?;
            if id == b"RA" {
                index = Some(chunk_table(data)?);
            }
            rest = &rest[4 + len..];
        }
    }
    // File name and comment, zero-terminated.
    for flag in [0x08, 0x10] {
        if flags & flag != 0 {
            let mut byte = [0u8; 1];
            loop {
                reader.read_exact(&mut byte)?;
                if byte[0] == 0 {
                    break;
                }
            }
        }
    }
    if flags & 0x02 != 0 {
        read_u16(reader)?;
    }
    Ok(index)
}

/// The `RA` field's version, chunk length, chunk count and sizes.
fn chunk_table(data: &[u8]) -> io::Result<(u16, Vec<u16>)> {
    let words: Vec<u16> = data.as_chunks::<2>().0.iter().map(|&w| u16::from_le_bytes(w)).collect();
    match words.as_slice() {
        [1, chunk_len, count, sizes @ ..] if *chunk_len > 0 && sizes.len() == usize::from(*count) => {
            Ok((*chunk_len, sizes.to_vec()))
        }
        _ => Err(corrupt("unsupported dictzip chunk table")),
    }
}

fn read_u16(reader: &mut impl Read) -> io::Result<u16> {
    let mut bytes = [0u8; 2];
    reader.read_exact(&mut bytes)?;
    Ok(u16::from_le_bytes(bytes))
}

fn corrupt(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

impl ChunkIndex {
    fn count(&self) -> usize {
        self.starts.len() - 1
    }

    /// Chunk `n`, decompressed, from the cache if it was the last one read.
    fn chunk(&self, file: &mut File, n: usize) -> io::Result<Arc<Vec<u8>>> {
        let mut cached = self.cached.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((cached_n, bytes)) = cached.as_ref()
            && *cached_n == n
        {
            return Ok(Arc::clone(bytes));
        }
        let (start, end) = (self.starts[n], self.starts[n + 1]);
        file.seek(SeekFrom::Start(start))?;
        let mut compressed = vec![0u8; (end - start) as usize];
        file.read_exact(&mut compressed)?;
        let bytes = Arc::new(inflate(&compressed, self.chunk_len as usize)?);
        *cached = Some((n, Arc::clone(&bytes)));
        Ok(bytes)
    }
}

/// Decompresses one chunk: raw deflate data that ends at a full flush (or,
/// for the last chunk, at the end of the stream).
fn inflate(compressed: &[u8], expected: usize) -> io::Result<Vec<u8>> {
    let mut inflater = Decompress::new(false);
    let mut out = Vec::with_capacity(expected);
    loop {
        if out.len() == out.capacity() {
            out.reserve(expected.max(1024));
        }
        let (read, written) = (inflater.total_in(), inflater.total_out());
        let status = inflater
            .decompress_vec(&compressed[read as usize..], &mut out, FlushDecompress::Sync)
            .map_err(|e| corrupt(&format!("damaged dictzip chunk: {e}")))?;
        let consumed = inflater.total_in() as usize == compressed.len();
        if status == Status::StreamEnd || consumed && out.len() < out.capacity() {
            break;
        }
        if inflater.total_in() == read && inflater.total_out() == written && out.len() < out.capacity() {
            return Err(corrupt("damaged dictzip chunk"));
        }
    }
    if out.len() > expected {
        return Err(corrupt("dictzip chunk longer than the chunk length"));
    }
    Ok(out)
}

/// The uncompressed bytes from some chunk onward.
struct Chunks<'a> {
    index: &'a ChunkIndex,
    file: File,
    /// The chunk to load once `current` is used up.
    next: usize,
    current: Option<Arc<Vec<u8>>>,
    /// Position in `current`, or bytes to skip in the next chunk.
    pos: usize,
}

impl Read for Chunks<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            if let Some(current) = &self.current
                && self.pos < current.len()
            {
                let n = buf.len().min(current.len() - self.pos);
                buf[..n].copy_from_slice(&current[self.pos..self.pos + n]);
                self.pos += n;
                return Ok(n);
            }
            if self.next >= self.index.count() {
                return Ok(0);
            }
            if self.current.is_some() {
                self.pos = 0;
            }
            self.current = Some(self.index.chunk(&mut self.file, self.next)?);
            self.next += 1;
        }
    }
}
