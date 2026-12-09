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
//! Opening reads only the headers and the indexes. Articles are returned as
//! stored.
//!
//! Inflected forms are headwords too, whose entries are redirects (see
//! [`Dictionary::redirect_target`]) to the key of the orth entry they
//! inflect; their locators name that entry and sort after every article's.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use super::{Dictionary, EntryLocator, FileDetails, Format, FormatError, Headword, Metadata, display_title};

/// The format's name, also given as a dictionary's declared format.
const FORMAT_NAME: &str = "Kindle (MOBI)";

pub(super) struct Mobi;

impl Format for Mobi {
    fn name(&self) -> &'static str {
        FORMAT_NAME
    }

    fn suffixes(&self) -> &'static [&'static str] {
        &["mobi", "azw", "prc"]
    }

    fn open(&self, path: &Path) -> Result<Box<dyn Dictionary>, FormatError> {
        let book = mobi::Book::open(path).map_err(convert_error)?;
        let title = book.title().filter(|t| !t.trim().is_empty()).unwrap_or(book.full_name());
        let metadata = Metadata {
            title: display_title(Some(title), path),
            description: None,
            details: FileDetails { format: FORMAT_NAME.to_owned(), ..FileDetails::default() },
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
        self.targets().count() as u64
    }

    fn headwords(&self) -> Box<dyn Iterator<Item = Result<Headword, FormatError>> + '_> {
        let map = match self.book.text_map() {
            Ok(map) => map,
            Err(e) => return Box::new(std::iter::once(Err(convert_error(e)))),
        };
        Box::new(self.targets().map(move |(text, target)| {
            let locator = match target {
                Target::Article(article) => match map.locate(article).and_then(pack) {
                    Some(locator) => locator,
                    None => return Err(FormatError::Corrupt(format!("the article of {text:?} lies outside the text"))),
                },
                Target::Redirect(entry) => redirect_locator(entry),
            };
            Ok(Headword { text, locator })
        }))
    }

    fn entry(&self, locator: EntryLocator) -> Result<String, FormatError> {
        match unpack(locator) {
            Unpacked::Article(at) => self.book.read(at).map_err(convert_error),
            Unpacked::Redirect(entry) => match self.book.orth_entries().get(entry) {
                Some(target) => Ok(format!("{REDIRECT_MARK}{}", target.key)),
                None => Err(FormatError::Corrupt(format!("no headword index entry {entry}"))),
            },
        }
    }

    fn redirect_target<'a>(&self, entry: &'a str) -> Option<&'a str> {
        entry.strip_prefix(REDIRECT_MARK)
    }

    fn resource(&self, _path: &str) -> Result<Option<Vec<u8>>, FormatError> {
        Ok(None)
    }
}

impl MobiDictionary {
    /// Every headword and what it leads to, in index order: each orth entry
    /// with an article, then the forms it inflects into (each form of one
    /// key once, however many homographs or groups give it).
    fn targets(&self) -> impl Iterator<Item = (String, Target)> + '_ {
        let mut seen: HashSet<(String, String)> = HashSet::new();
        self.book.orth_entries().iter().enumerate().flat_map(move |(i, entry)| {
            let own = entry.article.map(|article| (entry.key.clone(), Target::Article(article)));
            let forms: Vec<(String, Target)> = self
                .book
                .inflected_forms(i)
                .into_iter()
                .filter(|form| seen.insert((form.clone(), entry.key.clone())))
                .map(|form| (form, Target::Redirect(i)))
                .collect();
            own.into_iter().chain(forms)
        })
    }
}

/// What a headword leads to.
enum Target {
    Article(mobi::Article),
    /// A redirect to the key of the orth entry at this position: an
    /// inflected form (or an index redirect) of it.
    Redirect(usize),
}

/// What [`Dictionary::entry`] returns for a redirect, before the target's
/// key. No article starts with it, as no stored text holds a NUL there.
const REDIRECT_MARK: &str = "\0redirect\0";

/// The top 16 bits of a redirect's locator: above every article's (whose
/// text record must be lower), so a word's own entries, in locator order,
/// come before the entries it redirects to. Locators are compared as
/// signed 64-bit integers, hence not 0xFFFF.
const REDIRECT_RECORD: u16 = 0x7FFF;

/// `at` as a locator: record, offset and length in 16, 16 and 32 bits, or
/// `None` if its record is too far into the file to sort before redirects.
fn pack(at: mobi::Locator) -> Option<EntryLocator> {
    (at.record < REDIRECT_RECORD).then(|| {
        EntryLocator::from_raw((u64::from(at.record) << 48) | (u64::from(at.offset) << 32) | u64::from(at.length))
    })
}

/// The locator of a redirect to orth entry `entry`.
fn redirect_locator(entry: usize) -> EntryLocator {
    EntryLocator::from_raw((u64::from(REDIRECT_RECORD) << 48) | (entry as u64 & 0xFFFF_FFFF_FFFF))
}

/// What a locator names.
enum Unpacked {
    Article(mobi::Locator),
    Redirect(usize),
}

fn unpack(locator: EntryLocator) -> Unpacked {
    let raw = locator.to_raw();
    let record = (raw >> 48) as u16;
    if record == REDIRECT_RECORD {
        Unpacked::Redirect((raw & 0xFFFF_FFFF_FFFF) as usize)
    } else {
        Unpacked::Article(mobi::Locator { record, offset: (raw >> 32) as u16, length: raw as u32 })
    }
}

fn convert_error(error: mobi::Error) -> FormatError {
    match error {
        mobi::Error::Io(e) => FormatError::Io(e),
        mobi::Error::Unsupported(what) => FormatError::Unsupported(what),
        mobi::Error::Corrupt(what) => FormatError::Corrupt(what),
    }
}
