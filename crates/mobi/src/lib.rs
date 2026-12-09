//! Reads Kindle (MOBI 6) dictionaries: the headword (orthographic) index,
//! the articles it points to, and the inflected forms the inflection index
//! gives its headwords.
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
mod image;
mod index;
mod infl;
mod info;
mod pdb;
mod text;

use std::fmt;
use std::path::{Path, PathBuf};

use header::Header;
pub use image::{Image, ImageKind};
use pdb::Pdb;

/// One entry of the orthographic index: a headword and its article.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrthEntry {
    /// The headword, as the index stores it.
    pub key: String,
    /// Where the entry's article is in the text, if it has one.
    pub article: Option<Article>,
    /// The entry this one redirects to (tag 22), by its global number: its
    /// position in [`Book::orth_entries`], which may lie outside them in a
    /// damaged index.
    pub redirect: Option<u32>,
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
    /// Each orth entry's inflection groups, by global entry number in
    /// `inflections`.
    groups: Vec<Vec<u64>>,
    inflections: Option<index::InflectionIndex>,
}

impl Book {
    /// Opens the book at `path` and reads its headers and orthographic
    /// index, without reading any of its text.
    pub fn open(path: &Path) -> Result<Self, Error> {
        let pdb = Pdb::open(path)?;
        let mut records = pdb.reader(path)?;
        let header = Header::read(&records.read(0)?)?;
        // KF8 first: whether a KF8 header declares an orth index is unknown.
        if header.kf8 {
            return Err(Error::Kf8Only);
        }
        let Some(orth_record) = header.orth_index else {
            return Err(Error::NotADictionary);
        };
        if header.encryption != 0 {
            return Err(Error::Drm);
        }
        if let text::Compression::Unknown(n) = header.compression {
            return Err(corrupt(format!("unknown compression {n}")));
        }
        if ![encoding::UTF8, encoding::CP1252].contains(&header.encoding) {
            return Err(Error::Unsupported(format!("text encoding {} isn't supported yet", header.encoding)));
        }
        let (orth, groups) = index::read_orth(&mut records, orth_record)?;
        let inflections = match header.infl_index {
            Some(first) => index::read_inflections(&mut records, first)?,
            None => None,
        };
        // The HUFF/CDIC tables are not text: they are read here, once.
        let codec = match (header.compression, header.huff) {
            (text::Compression::PalmDoc, _) => text::Codec::PalmDoc,
            (text::Compression::Huff, Some((first, count))) => text::Codec::Huff(Box::new(huff::Huff::read(&mut records, first, count)?)),
            (text::Compression::Huff, None) => return Err(corrupt("the HUFF record is missing")),
            _ => text::Codec::None,
        };
        Ok(Self { path: path.to_owned(), pdb, header, codec, orth, groups, inflections })
    }

    /// Every orthographic index entry, in index order. Homographs are
    /// separate entries with the same key.
    pub fn orth_entries(&self) -> &[OrthEntry] {
        &self.orth
    }

    /// The inflected forms of orth entry `entry` (its position in
    /// [`orth_entries`](Self::orth_entries)): what the inflection rules of
    /// its groups make of its key, each form once, in group and rule order.
    /// A rule that fails gives no form, nor does one giving the key itself.
    /// Empty for an entry out of range, and for a book without an
    /// inflection index (or with one in the older scheme, which isn't read).
    pub fn inflected_forms(&self, entry: usize) -> Vec<String> {
        match (&self.inflections, self.orth.get(entry), self.groups.get(entry)) {
            (Some(index), Some(orth), Some(groups)) => infl::forms(index, &orth.key, groups),
            _ => Vec::new(),
        }
    }

    /// The book's title as its EXTH header updates it (EXTH 503), if it does.
    pub fn title(&self) -> Option<&str> {
        self.header.title.as_deref()
    }

    /// The full name record 0 gives the book.
    pub fn full_name(&self) -> &str {
        &self.header.full_name
    }

    /// The authors EXTH 100 names, in order.
    pub fn authors(&self) -> Vec<&str> {
        self.header.info.authors.iter().map(String::as_str).collect()
    }

    /// The publishers EXTH 101 names, in order.
    pub fn publishers(&self) -> Vec<&str> {
        self.header.info.publishers.iter().map(String::as_str).collect()
    }

    /// The description (EXTH 103), as written (it may hold HTML).
    pub fn description(&self) -> Option<&str> {
        self.header.info.description.as_deref()
    }

    /// The tool that built the book (EXTH 204 to 207 and 535), e.g.
    /// "kindlegen (Windows) 2.9.0, build 0730-890adc2".
    pub fn creator(&self) -> Option<String> {
        self.header.info.creator.clone()
    }

    /// The dictionary's input language: EXTH 531 as written (`en-gb`),
    /// else record 0's locale code as a language code (`en`).
    pub fn input_language(&self) -> Option<String> {
        self.header.info.input_language.clone()
    }

    /// The dictionary's output language, as [`Book::input_language`]
    /// (EXTH 532, else record 0's locale code).
    pub fn output_language(&self) -> Option<String> {
        self.header.info.output_language.clone()
    }

    /// Decompresses the whole text once to learn each text record's size,
    /// so that articles can be [located](TextMap::locate). The text ends at
    /// the header's text length, even where the records run on.
    ///
    /// A PalmDOC record that won't decompress is taken to be the header's
    /// record size (4096 bytes), what every PalmDOC record but the last is,
    /// so the articles after it are still located; the articles that cover
    /// it fail when read. A HUFF/CDIC record decompresses to a size of its
    /// own, so a damaged one hides where every later record starts: the
    /// articles that start in it or after it are [lost](Unlocated::Lost),
    /// and those before it that run into it fail when read. Only if no
    /// record decompresses (before a damaged HUFF/CDIC one) is that an
    /// error.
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
        let mut lost_from = None;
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
                    if let text::Codec::Huff(_) = self.codec {
                        lost_from = Some(total);
                        break;
                    }
                    nominal
                }
            };
            starts.push(total);
        }
        if let (false, Some(e)) = (readable, first_error) {
            return Err(e);
        }
        let length = match lost_from {
            // Where the records really end is unknown.
            Some(_) => u64::from(self.header.text_length),
            None => total.min(u64::from(self.header.text_length)),
        };
        Ok(TextMap { starts, length, lost_from })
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

    /// The image `recindex` names: record `n` counting from 1 at the first
    /// image record. `None` if the book has no such record or it holds no
    /// image (a `RESC` or `FLIS` record among them, say).
    pub fn image(&self, recindex: u32) -> Result<Option<Image>, Error> {
        let record = self
            .header
            .first_image
            .zip(usize::try_from(recindex).ok())
            .filter(|&(_, n)| n > 0)
            .and_then(|(first, n)| first.checked_add(n - 1));
        let Some(record) = record.filter(|&r| r > 0 && r < self.pdb.len()) else {
            return Ok(None);
        };
        let bytes = self.pdb.reader(&self.path)?.read(record)?;
        Ok(ImageKind::sniff(&bytes).map(|kind| Image { kind, bytes }))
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

/// Whether the file at `path` is a Kindle dictionary as far as record 0
/// tells, without reading anything else: a MOBI header that declares an
/// orth index, or a KF8 header (a KF8-only file, taken so that opening it
/// can say it isn't supported). E-books, PalmDOC files without a MOBI
/// header, and files that are no Kindle file (BOOKMOBI) at all, are not. A
/// Kindle file whose record list or record 0 can't be read is, so that
/// opening it can say why. Only failing to read the file is an error.
pub fn declares_dictionary(path: &Path) -> Result<bool, std::io::Error> {
    if !pdb::is_kindle_file(path)? {
        return Ok(false);
    }
    match Pdb::open(path).and_then(|pdb| pdb.reader(path)?.read(0)) {
        Ok(record0) => Ok(header::declares_dictionary(&record0)),
        Err(Error::Io(e)) => Err(e),
        Err(_) => Ok(true),
    }
}

/// The size of every text record once decompressed, which turns a position
/// in the text into a [`Locator`].
pub struct TextMap {
    /// Where each text record starts in the decompressed records, then
    /// where they end.
    /// (After a damaged HUFF/CDIC record, they end with that record's
    /// start.)
    starts: Vec<u64>,
    /// The text's length: the header's, unless the records end before it.
    length: u64,
    /// Where a damaged HUFF/CDIC record starts, from which on no position
    /// can be mapped to its record.
    lost_from: Option<u64>,
}

/// Why [`TextMap::locate`] can't locate an article.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unlocated {
    /// The article lies (partly) outside the text, or starts further into
    /// its record than a locator can say: the index is damaged.
    Outside,
    /// The article starts in or after a HUFF/CDIC text record that won't
    /// decompress, so which record it starts in is unknown.
    Lost,
}

impl TextMap {
    /// Where `article` is.
    pub fn locate(&self, article: Article) -> Result<Locator, Unlocated> {
        let start = u64::from(article.start);
        if start + u64::from(article.length) > self.length {
            return Err(Unlocated::Outside);
        }
        if self.lost_from.is_some_and(|lost| start >= lost) {
            return Err(Unlocated::Lost);
        }
        // The last record starting at or before `start`.
        let i = self.starts.partition_point(|&s| s <= start).checked_sub(1).ok_or(Unlocated::Outside)?;
        let offset = u16::try_from(start - self.starts[i]).map_err(|_| Unlocated::Outside)?;
        let record = u16::try_from(i + 1).map_err(|_| Unlocated::Outside)?;
        Ok(Locator { record, offset, length: article.length })
    }
}

/// Why a book could not be read.
#[derive(Debug)]
pub enum Error {
    /// The file could not be read.
    Io(std::io::Error),
    /// The file is DRM-protected (its encryption field isn't 0).
    Drm,
    /// The file is KF8 only, with no MOBI 6 part.
    Kf8Only,
    /// The book has no orth index: it is not a dictionary.
    NotADictionary,
    /// The file uses something this reader doesn't read (yet).
    Unsupported(String),
    /// The file is not a Kindle book, or is damaged.
    Corrupt(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "cannot read file: {e}"),
            Self::Drm => f.write_str("DRM-protected"),
            Self::Kf8Only => f.write_str("KF8 only, with no MOBI 6 part"),
            Self::NotADictionary => f.write_str("not a dictionary (no orth index)"),
            Self::Unsupported(what) | Self::Corrupt(what) => f.write_str(what),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            Self::Drm | Self::Kf8Only | Self::NotADictionary | Self::Unsupported(_) | Self::Corrupt(_) => None,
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
