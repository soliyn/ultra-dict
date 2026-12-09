//! Kindle (MOBI 6) dictionaries (`.mobi`, `.azw`, `.prc`), through the
//! `mobi` crate.
//!
//! This is the only file that uses that crate; its types and errors stay
//! here.
//!
//! Each orthographic index entry with an article is a headword; homographs
//! are several. Since text records may decompress to varying sizes, a
//! headword's locator packs the article's text record (16 bits) and its
//! offset in that record (16 bits), computed while enumerating the
//! headwords, which decompresses the whole text once, and its orth entry's
//! number (32 bits), which gives the article's length and tells which entry
//! is shown. Opening reads only the headers and the index. An article is
//! cleaned up (`markup.rs`) and put after the adapter's stylesheet.
//!
//! A `filepos` link becomes an `entry://` link to the headword whose article
//! holds the position, found through the orth index; one into front or back
//! matter, or to the word shown (its own entry or a homograph, which would
//! only open it again), becomes plain text.
//!
//! An index redirect (an article-less orth entry naming another by number,
//! `24/7` → `twenty-four-seven`) is a headword too, whose entry redirects to
//! the target's headword through [`Dictionary::redirect_target`], so the
//! library follows it to every entry of that key. Its locator names record
//! 0, which holds no text, and the target's entry number; its entry is a
//! private marker, neither cleaned up nor styled. A redirect outside the
//! index, or to its own key, is left out.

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
        let mut by_start: Vec<(mobi::Article, usize)> =
            book.orth_entries().iter().enumerate().filter_map(|(i, e)| Some((e.article?, i))).collect();
        by_start.sort_by_key(|(article, _)| article.start);
        Ok(Box::new(MobiDictionary { book, metadata, path: path.to_owned(), by_start }))
    }
}

struct MobiDictionary {
    book: mobi::Book,
    metadata: Metadata,
    path: PathBuf,
    /// The orth entries with an article, each with its number, by the
    /// article's start in the text.
    by_start: Vec<(mobi::Article, usize)>,
}

impl Dictionary for MobiDictionary {
    fn metadata(&self) -> &Metadata {
        &self.metadata
    }

    fn icon_file(&self) -> Option<PathBuf> {
        super::icon_beside(&self.path)
    }

    fn headword_count(&self) -> u64 {
        let entries = self.book.orth_entries();
        entries.iter().filter(|e| e.article.is_some() || self.index_redirect(e).is_some()).count() as u64
    }

    fn headwords(&self) -> Box<dyn Iterator<Item = Result<Headword, FormatError>> + '_> {
        let map = match self.book.text_map() {
            Ok(map) => map,
            Err(e) => return Box::new(std::iter::once(Err(convert_error(e)))),
        };
        Box::new(self.book.orth_entries().iter().enumerate().filter_map(move |(n, entry)| {
            let Some(article) = entry.article else {
                let to = self.index_redirect(entry)?;
                return Some(Ok(Headword { text: entry.key.clone(), locator: redirect_to(to) }));
            };
            Some(match map.locate(article) {
                Some(at) => Ok(Headword { text: entry.key.clone(), locator: pack(at.record, at.offset, n) }),
                None => Err(FormatError::Corrupt(format!("the article of {:?} lies outside the text", entry.key))),
            })
        }))
    }

    fn entry(&self, locator: EntryLocator) -> Result<String, FormatError> {
        let (record, offset, n) = unpack(locator);
        let entry = self.book.orth_entries().get(n);
        if (record, offset) == REDIRECT_AT {
            let target =
                entry.ok_or_else(|| FormatError::Corrupt("the entry redirects outside the headword index".to_owned()))?;
            return Ok(format!("{REDIRECT}{}", target.key));
        }
        let (entry, article) = entry
            .and_then(|e| Some((e, e.article?)))
            .ok_or_else(|| FormatError::Corrupt("no such article in the headword index".to_owned()))?;
        let html = self.book.read(mobi::Locator { record, offset, length: article.length }).map_err(convert_error)?;
        // A link to the word shown, this entry or a homograph, would only
        // open it again.
        let link = |position: u64| Some(self.entry_at(position)?.key.clone()).filter(|key| *key != entry.key);
        Ok(format!("<style>{STYLESHEET}</style>{}", markup::clean(&html, &link)))
    }

    fn redirect_target<'a>(&self, entry: &'a str) -> Option<&'a str> {
        entry.strip_prefix(REDIRECT)
    }

    fn resource(&self, _path: &str) -> Result<Option<Vec<u8>>, FormatError> {
        Ok(None)
    }
}

impl MobiDictionary {
    /// The orth entry whose article holds text position `position`, if
    /// any: the last to start at or before it, if it reaches it.
    fn entry_at(&self, position: u64) -> Option<&mobi::OrthEntry> {
        let i = self.by_start.partition_point(|(a, _)| u64::from(a.start) <= position).checked_sub(1)?;
        let (article, n) = self.by_start[i];
        (position < u64::from(article.start) + u64::from(article.length)).then(|| &self.book.orth_entries()[n])
    }

    /// The orth entry number an article-less `entry` redirects to (tag 22),
    /// unless it points outside the index or to an entry of its own key,
    /// which adds nothing.
    fn index_redirect(&self, entry: &mobi::OrthEntry) -> Option<usize> {
        let to = usize::try_from(entry.redirect?).ok()?;
        let target = self.book.orth_entries().get(to)?;
        (target.key != entry.key).then_some(to)
    }
}

/// The record and offset a redirect's locator names: record 0 holds the
/// headers, never text, so no article's locator names it (and a locator of
/// 0 names nothing).
const REDIRECT_AT: (u16, u16) = (0, 1);

/// What [`Dictionary::entry`] returns for a redirect: this, then the target
/// headword. The NUL keeps it from being mistaken for an article.
const REDIRECT: &str = "\0redirect:";

/// The locator of a headword redirecting to orth entry `to`: record
/// and offset [`REDIRECT_AT`], and the target's entry number. Index
/// redirects and inflected forms both use it.
fn redirect_to(to: usize) -> EntryLocator {
    let (record, offset) = REDIRECT_AT;
    pack(record, offset, to)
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

/// A locator: a text record, an offset in it and an orth entry number, in
/// 16, 16 and 32 bits. The entry gives the article's length, and which
/// entry is shown (for its links).
fn pack(record: u16, offset: u16, entry: usize) -> EntryLocator {
    // An index of more than 2^32 entries can't fit in a PDB's records.
    let entry = entry as u32;
    EntryLocator::from_raw((u64::from(record) << 48) | (u64::from(offset) << 32) | u64::from(entry))
}

/// What [`pack`] packed.
fn unpack(locator: EntryLocator) -> (u16, u16, usize) {
    let raw = locator.to_raw();
    ((raw >> 48) as u16, (raw >> 32) as u16, raw as u32 as usize)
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
