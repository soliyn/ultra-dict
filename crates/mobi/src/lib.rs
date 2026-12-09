//! Reads Kindle (MOBI 6) dictionaries: the headword (orthographic) index
//! and the articles it points to.
//!
//! A Kindle file is a Palm database whose record 0 holds the headers, whose
//! next records hold the book's compressed text, and whose orthographic
//! index lists each headword with the start and length of its article in
//! that text. The layout is described, with sources, in
//! `docs/research/mobi-format.md`.
//!
//! Opening a book parses record 0 and the indexes, never the text. Because
//! text records may decompress to varying sizes, an article is read by a
//! [`Locator`] (its record, the offset in that record, and its length),
//! which a [`TextMap`] computes once from the whole text.

mod encoding;
mod header;
mod huff;
mod index;
mod pdb;
mod text;

use std::fmt;
use std::path::{Path, PathBuf};

use header::Header;
use pdb::Pdb;

/// One entry of the orthographic index: a headword and its article.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrthEntry {
    /// The headword, as the index stores it.
    pub key: String,
    /// Where the entry's article is in the text, if it has one.
    pub article: Option<Article>,
}

/// An article's place in the book's text: a byte position in the whole
/// decompressed text and a length in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Article {
    pub start: u32,
    pub length: u32,
}

/// Where an article is, by text record: the record (counting from record 0
/// of the file), the byte offset in that record's decompressed text, and
/// the article's length in bytes, which may run on into the next records.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Locator {
    pub record: u16,
    pub offset: u16,
    pub length: u32,
}

/// An opened book: its headers and its orthographic index, read in full.
pub struct Book {
    path: PathBuf,
    pdb: Pdb,
    header: Header,
    codec: text::Codec,
    orth: Vec<OrthEntry>,
}

impl Book {
    /// Opens the book at `path` and reads its headers and orthographic
    /// index, without reading any of its text.
    pub fn open(path: &Path) -> Result<Self, Error> {
        let pdb = Pdb::open(path)?;
        let mut records = pdb.reader(path)?;
        let header = Header::read(&records.read(0)?)?;
        if let text::Compression::Unknown(n) = header.compression {
            return Err(corrupt(format!("unknown compression {n}")));
        }
        if ![encoding::UTF8, encoding::CP1252].contains(&header.encoding) {
            return Err(Error::Unsupported(format!("text encoding {} isn't supported yet", header.encoding)));
        }
        let Some(orth_record) = header.orth_index else {
            return Err(Error::Unsupported("not a dictionary (no headword index)".to_owned()));
        };
        let orth = index::read_orth(&mut records, orth_record)?;
        // The HUFF/CDIC tables are not text: they are read here, once.
        let codec = match (header.compression, header.huff) {
            (text::Compression::PalmDoc, _) => text::Codec::PalmDoc,
            (text::Compression::Huff, Some((first, count))) => text::Codec::Huff(Box::new(huff::Huff::read(&mut records, first, count)?)),
            (text::Compression::Huff, None) => return Err(corrupt("the HUFF record is missing")),
            _ => text::Codec::None,
        };
        Ok(Self { path: path.to_owned(), pdb, header, codec, orth })
    }

    /// Every orthographic index entry, in index order. Homographs are
    /// separate entries with the same key.
    pub fn orth_entries(&self) -> &[OrthEntry] {
        &self.orth
    }

    /// The book's title as its EXTH header updates it (EXTH 503), if it does.
    pub fn title(&self) -> Option<&str> {
        self.header.title.as_deref()
    }

    /// The full name record 0 gives the book.
    pub fn full_name(&self) -> &str {
        &self.header.full_name
    }

    /// Decompresses the whole text once to learn each text record's size,
    /// so that articles can be [located](TextMap::locate). The text ends at
    /// the header's text length, even where the records run on.
    ///
    /// A record that won't decompress is taken to be the header's record
    /// size (4096 bytes), what every PalmDOC record but the last is, so the
    /// articles after it are still located; the articles that cover it fail
    /// when read. (A HUFF/CDIC record may decompress to fewer, so after a
    /// damaged one of those, later articles may be located wrong.) Only if
    /// no record decompresses is that an error.
    pub fn text_map(&self) -> Result<TextMap, Error> {
        let nominal = match self.header.record_size {
            0 => 4096,
            size => u64::from(size),
        };
        let mut records = self.pdb.reader(&self.path)?;
        let mut starts = Vec::with_capacity(usize::from(self.header.text_records) + 1);
        let mut total = 0u64;
        let mut first_error = None;
        let mut readable = false;
        starts.push(0);
        for record in 1..=self.header.text_records {
            total += match self.text_record(&mut records, record) {
                Ok(text) => {
                    readable = true;
                    text.len() as u64
                }
                Err(Error::Io(e)) => return Err(Error::Io(e)),
                Err(e) => {
                    first_error.get_or_insert(e);
                    nominal
                }
            };
            starts.push(total);
        }
        if let (false, Some(e)) = (readable, first_error) {
            return Err(e);
        }
        Ok(TextMap { starts, length: total.min(u64::from(self.header.text_length)) })
    }

    /// The article at `at`, decoded to a string. Only the records it covers
    /// are read. An article over 16 MiB is refused.
    pub fn read(&self, at: Locator) -> Result<String, Error> {
        let records_end = self.header.text_records;
        if at.record == 0 || at.record > records_end {
            return Err(corrupt(format!("no text record {}", at.record)));
        }
        if at.length as usize > ARTICLE_LIMIT {
            return Err(corrupt("an article is over 16 MiB"));
        }
        let mut records = self.pdb.reader(&self.path)?;
        let wanted = usize::from(at.offset) + at.length as usize;
        let mut bytes = Vec::with_capacity(wanted);
        let mut record = at.record;
        while bytes.len() < wanted {
            if record > records_end {
                return Err(corrupt("an article runs past the text"));
            }
            bytes.extend(self.text_record(&mut records, record)?);
            record += 1;
        }
        Ok(encoding::decode(self.header.encoding, &bytes[usize::from(at.offset)..wanted]))
    }

    /// Text record `n`, its trailing entries stripped, decompressed.
    fn text_record(&self, records: &mut pdb::Reader<'_>, n: u16) -> Result<Vec<u8>, Error> {
        let raw = records.read(usize::from(n))?;
        let stripped = text::strip_trailing_entries(&raw, self.header.extra_flags)?;
        self.codec.decompress(stripped)
    }
}

/// The longest article [`Book::read`] reads.
const ARTICLE_LIMIT: usize = 16 * 1024 * 1024;

/// The size of every text record once decompressed, which turns a position
/// in the text into a [`Locator`].
pub struct TextMap {
    /// Where each text record starts in the decompressed records, then
    /// where they end.
    starts: Vec<u64>,
    /// The text's length: the header's, unless the records end before it.
    length: u64,
}

impl TextMap {
    /// Where `article` is, or `None` if it lies (partly) outside the text or
    /// starts further into its record than a locator can say.
    pub fn locate(&self, article: Article) -> Option<Locator> {
        let start = u64::from(article.start);
        if start + u64::from(article.length) > self.length {
            return None;
        }
        // The last record starting at or before `start`.
        let i = self.starts.partition_point(|&s| s <= start).checked_sub(1)?;
        let offset = u16::try_from(start - self.starts[i]).ok()?;
        let record = u16::try_from(i + 1).ok()?;
        Some(Locator { record, offset, length: article.length })
    }
}

/// Why a book could not be read.
#[derive(Debug)]
pub enum Error {
    /// The file could not be read.
    Io(std::io::Error),
    /// The file uses something this reader doesn't read (yet).
    Unsupported(String),
    /// The file is not a Kindle book, or is damaged.
    Corrupt(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "cannot read file: {e}"),
            Self::Unsupported(what) | Self::Corrupt(what) => f.write_str(what),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            Self::Unsupported(_) | Self::Corrupt(_) => None,
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

/// A [`Error::Corrupt`] saying `what`.
pub(crate) fn corrupt(what: impl Into<String>) -> Error {
    Error::Corrupt(what.into())
}

/// The big-endian `u16` at `at` in `bytes`, if it is there.
pub(crate) fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(bytes.get(at..at.checked_add(2)?)?.try_into().ok()?))
}

/// The big-endian `u32` at `at` in `bytes`, if it is there.
pub(crate) fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at.checked_add(4)?)?.try_into().ok()?))
}
