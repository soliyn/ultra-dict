//! Where articles are read from: the `.dict` file, or its dictzip
//! `.dict.dz`.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// The most memory [`Source::read_at`] reserves before reading.
const INITIAL_CAPACITY: usize = 1 << 16;

/// A dictionary's `.dict` file, opened for each read so that no file stays
/// open between them.
#[derive(Debug)]
pub(crate) enum Source {
    /// An uncompressed `.dict`.
    Plain(PathBuf),
    /// A `.dict.dz`: dictzip, read through its chunk table (the chunk read
    /// last cached), or plain gzip, read from the start.
    Dictzip { path: PathBuf, gzip: dictzip::Gzip },
}

impl Source {
    /// The file read.
    pub(crate) fn path(&self) -> &Path {
        match self {
            Self::Plain(path) | Self::Dictzip { path, .. } => path,
        }
    }

    /// The `size` bytes at `offset`. Bytes past the end of the data are an
    /// `UnexpectedEof` error. Memory grows with the bytes actually read, so
    /// a size past the end of the data never allocates it.
    pub(crate) fn read_at(&self, offset: u64, size: u32) -> io::Result<Vec<u8>> {
        let reader: Box<dyn Read + '_> = match self {
            Self::Plain(path) => {
                let mut file = File::open(path)?;
                file.seek(SeekFrom::Start(offset))?;
                Box::new(file)
            }
            Self::Dictzip { gzip, .. } => Box::new(gzip.reader_at(offset)?),
        };
        let mut bytes = Vec::with_capacity((size as usize).min(INITIAL_CAPACITY));
        reader.take(u64::from(size)).read_to_end(&mut bytes)?;
        if bytes.len() < size as usize {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        Ok(bytes)
    }
}
