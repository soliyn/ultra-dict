//! Kindle (MOBI 6) dictionaries (`.mobi`, `.azw`, `.prc`), through the
//! `mobi` crate.
//!
//! This is the only file that uses that crate; its types and errors stay
//! here.
//!
//! Each orthographic index entry with an article is a headword; homographs
//! are several. Since text records may decompress to varying sizes, a
//! headword's locator packs the article's text record (16 bits), its offset
//! in that record (16 bits) and its length (32 bits), computed while
//! enumerating the headwords, which decompresses the whole text once.
//! Opening reads only the headers and the index. An article is cleaned up
//! (`markup.rs`) and put after the adapter's stylesheet.

use std::path::{Path, PathBuf};

mod markup;

use super::{Dictionary, EntryLocator, FileDetails, Format, FormatError, Headword, Metadata, display_title};

/// The format's name, also given as a dictionary's declared format.
const FORMAT_NAME: &str = "Kindle (MOBI)";

/// The stylesheet put before every entry. Kindle readers set paragraphs
/// and block quotes tight, leaving the spacing to the dictionary's own
/// `height` and `width` (which `markup.rs` turns into CSS).
const STYLESHEET: &str = "p { margin: 0; } blockquote { margin: 0 0 0 1.5em; }";

pub(super) struct Mobi;

impl Format for Mobi {
    fn name(&self) -> &'static str {
        FORMAT_NAME
    }

    fn suffixes(&self) -> &'static [&'static str] {
        &["mobi", "azw", "prc"]
    }

    /// E-books share the suffixes: only a file whose record 0 declares an
    /// orth index, or is a KF8 header (whose orth index field is unknown;
    /// opening it then says KF8-only isn't supported), is a dictionary.
    fn holds_dictionary(&self, path: &Path) -> bool {
        mobi::declares_dictionary(path).unwrap_or(true)
    }

    fn open(&self, path: &Path) -> Result<Box<dyn Dictionary>, FormatError> {
        let book = mobi::Book::open(path).map_err(convert_error)?;
        let title = book.title().filter(|t| !t.trim().is_empty()).unwrap_or(book.full_name());
        let metadata = Metadata {
            title: display_title(Some(title), path),
            description: book.description().map(str::to_owned),
            details: details(&book),
        };
        Ok(Box::new(MobiDictionary { book, metadata, path: path.to_owned() }))
    }
}

struct MobiDictionary {
    book: mobi::Book,
    metadata: Metadata,
    path: PathBuf,
}

impl Dictionary for MobiDictionary {
    fn metadata(&self) -> &Metadata {
        &self.metadata
    }

    fn icon_file(&self) -> Option<PathBuf> {
        super::icon_beside(&self.path)
    }

    fn headword_count(&self) -> u64 {
        self.book.orth_entries().iter().filter(|e| e.article.is_some()).count() as u64
    }

    fn headwords(&self) -> Box<dyn Iterator<Item = Result<Headword, FormatError>> + '_> {
        let map = match self.book.text_map() {
            Ok(map) => map,
            Err(e) => return Box::new(std::iter::once(Err(convert_error(e)))),
        };
        Box::new(self.book.orth_entries().iter().filter_map(move |entry| {
            let article = entry.article?;
            Some(match map.locate(article) {
                Some(at) => Ok(Headword { text: entry.key.clone(), locator: pack(at) }),
                None => Err(FormatError::Corrupt(format!("the article of {:?} lies outside the text", entry.key))),
            })
        }))
    }

    fn entry(&self, locator: EntryLocator) -> Result<String, FormatError> {
        let html = self.book.read(unpack(locator)).map_err(convert_error)?;
        Ok(format!("<style>{STYLESHEET}</style>{}", markup::clean(&html)))
    }

    fn resource(&self, _path: &str) -> Result<Option<Vec<u8>>, FormatError> {
        Ok(None)
    }
}

/// What the book declares about itself, omitting what it doesn't.
fn details(book: &mobi::Book) -> FileDetails {
    let joined = |names: Vec<&str>| (!names.is_empty()).then(|| names.join("; "));
    let declared = [
        ("Author", joined(book.authors())),
        ("Publisher", joined(book.publishers())),
        ("Input language", book.input_language()),
        ("Output language", book.output_language()),
        ("Creator", book.creator()),
    ];
    FileDetails {
        format: FORMAT_NAME.to_owned(),
        other: declared.into_iter().filter_map(|(name, value)| Some((name.to_owned(), value?))).collect(),
        ..FileDetails::default()
    }
}

/// `at` as a locator: record, offset and length in 16, 16 and 32 bits.
fn pack(at: mobi::Locator) -> EntryLocator {
    EntryLocator::from_raw((u64::from(at.record) << 48) | (u64::from(at.offset) << 32) | u64::from(at.length))
}

fn unpack(locator: EntryLocator) -> mobi::Locator {
    let raw = locator.to_raw();
    mobi::Locator { record: (raw >> 48) as u16, offset: (raw >> 32) as u16, length: raw as u32 }
}

fn convert_error(error: mobi::Error) -> FormatError {
    match error {
        mobi::Error::Io(e) => FormatError::Io(e),
        mobi::Error::Unsupported(what) => FormatError::Unsupported(what),
        mobi::Error::Corrupt(what) => FormatError::Corrupt(what),
        mobi::Error::Drm => FormatError::Refused("This dictionary is DRM-protected and can't be read"),
        mobi::Error::Kf8Only => FormatError::Refused("KF8-only Kindle dictionaries aren't supported yet"),
        mobi::Error::NotADictionary => FormatError::Refused("Not a dictionary (no headword index)"),
    }
}
