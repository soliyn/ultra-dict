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
//! is shown. An article whose record can't be known (it starts in or after
//! a damaged HUFF/CDIC record) names record 0 instead, and reading it is an
//! error. Opening reads only the headers and the index. An article is
//! cleaned up (`markup.rs`) and put after the adapter's stylesheet.
//!
//! A `filepos` link becomes an `entry://` link to the headword whose article
//! holds the position, found through the orth index; one into front or back
//! matter, or to the word shown (its own entry or a homograph, which would
//! only open it again), becomes plain text.
//!
//! The book's images are its resources, at `img/<recindex>.<ext>` with the
//! extension of the kind their bytes show; the cleanup points each
//! `<img recindex>` there.
//!
//! An index redirect (an article-less orth entry naming another by number,
//! `24/7` → `twenty-four-seven`) is a headword too, whose entry redirects to
//! the target's headword through [`Dictionary::redirect_target`], so the
//! library follows it to every entry of that key. Its locator names record
//! 0xFFFF, which no file has, and the target's entry number; its entry is a
//! private marker, neither cleaned up nor styled. A redirect outside the
//! index, or to its own key, is left out.
//!
//! Inflected forms are redirect headwords the same way, to the key of the
//! orth entry they inflect. Redirects' locators sort after every
//! article's, so a word that is also a form of another shows its own
//! entries first.

use std::collections::{HashMap, HashSet};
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
    /// opening it then says KF8-only isn't supported), is a dictionary. So
    /// is a Kindle file the peek can't read (or can't read at all), so that
    /// opening it shows why.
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
        self.targets().count() as u64
    }

    fn headwords(&self) -> Box<dyn Iterator<Item = Result<Headword, FormatError>> + '_> {
        let map = match self.book.text_map() {
            Ok(map) => map,
            Err(e) => return Box::new(std::iter::once(Err(convert_error(e)))),
        };
        Box::new(self.targets().map(move |(text, target)| {
            let locator = match target {
                Target::Article(article, n) => match map.locate(article) {
                    Ok(at) => pack(Place::Article { record: at.record, offset: at.offset, entry: n }),
                    Err(mobi::Unlocated::Lost) => pack(Place::Lost(n)),
                    Err(mobi::Unlocated::Outside) => {
                        return Err(FormatError::Corrupt(format!("the article of {text:?} lies outside the text")));
                    }
                },
                Target::Redirect(to) => pack(Place::Redirect(to)),
            };
            Ok(Headword { text, locator })
        }))
    }

    fn entry(&self, locator: EntryLocator) -> Result<String, FormatError> {
        let (record, offset, n) = match unpack(locator) {
            Place::Article { record, offset, entry } => (record, offset, entry),
            Place::Redirect(to) => {
                let target = self.book.orth_entries().get(to).ok_or_else(|| {
                    FormatError::Corrupt("the entry redirects outside the headword index".to_owned())
                })?;
                return Ok(redirect_entry(&target.key));
            }
            Place::Lost(_) => {
                return Err(FormatError::Corrupt(
                    "a damaged text record before this article hides where the article is".to_owned(),
                ));
            }
        };
        let (entry, article) = self
            .book
            .orth_entries()
            .get(n)
            .and_then(|e| Some((e, e.article?)))
            .ok_or_else(|| FormatError::Corrupt("no such article in the headword index".to_owned()))?;
        let html = self.book.read(mobi::Locator { record, offset, length: article.length }).map_err(convert_error)?;
        let mut extensions = HashMap::new();
        let mut image = |n| *extensions.entry(n).or_insert_with(|| self.image(n).map(|i| i.kind.extension()));
        // A link to the word shown, this entry or a homograph, would only
        // open it again.
        let link = |position: u64| Some(self.entry_at(position)?.key.clone()).filter(|key| *key != entry.key);
        Ok(format!("<style>{STYLESHEET}</style>{}", markup::clean(&html, &mut image, &link)))
    }

    fn redirect_target<'a>(&self, entry: &'a str) -> Option<&'a str> {
        entry.strip_prefix(REDIRECT)
    }

    /// Images only, at `img/<recindex>.<ext>`, the extension their kind's.
    fn resource(&self, path: &str) -> Result<Option<Vec<u8>>, FormatError> {
        let Some((n, extension)) = path.trim_start_matches('/').strip_prefix("img/").and_then(|name| name.split_once('.'))
        else {
            return Ok(None);
        };
        if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
            return Ok(None);
        }
        let image = n.parse().ok().and_then(|n| self.image(n));
        Ok(image.filter(|i| i.kind.extension().eq_ignore_ascii_case(extension)).map(|i| i.bytes))
    }
}

impl MobiDictionary {
    /// Every headword and what it leads to, in index order: each orth entry
    /// with an article or an index redirect, then the forms it inflects
    /// into (each form of one key once, however many homographs or groups
    /// give it).
    fn targets(&self) -> impl Iterator<Item = (String, Target)> + '_ {
        let mut seen: HashSet<(String, String)> = HashSet::new();
        self.book.orth_entries().iter().enumerate().flat_map(move |(i, entry)| {
            let own = match entry.article {
                Some(article) => Some(Target::Article(article, i)),
                None => self.index_redirect(entry).map(Target::Redirect),
            };
            let forms: Vec<(String, Target)> = self
                .book
                .inflected_forms(i)
                .into_iter()
                .filter(|form| seen.insert((form.clone(), entry.key.clone())))
                .map(|form| (form, Target::Redirect(i)))
                .collect();
            own.map(|target| (entry.key.clone(), target)).into_iter().chain(forms)
        })
    }

    /// The image `recindex` names, if it is one. A record that can't be
    /// read counts as none: the image just doesn't show.
    fn image(&self, recindex: u32) -> Option<mobi::Image> {
        self.book.image(recindex).ok().flatten()
    }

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

/// What a headword leads to.
enum Target {
    /// The article of the orth entry at this position.
    Article(mobi::Article, usize),
    /// A redirect to the key of the orth entry at this position: an index
    /// redirect's target, or the headword an inflected form inflects.
    Redirect(usize),
}

/// What [`Dictionary::entry`] returns for a redirect: this, then the target
/// headword. The NUL keeps it from being mistaken for an article.
const REDIRECT: &str = "\0redirect:";

/// The entry of a headword whose locator is a [`Place::Redirect`] to an
/// entry of `key`, which [`Dictionary::redirect_target`] reads back.
fn redirect_entry(key: &str) -> String {
    format!("{REDIRECT}{key}")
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

/// What a locator names. Each packs into an [`EntryLocator`] as a text
/// record, an offset in it and an orth entry number, in 16, 16 and 32 bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    /// An article: where it starts, and its orth entry, which gives its
    /// length and tells which entry is shown (for its links).
    Article { record: u16, offset: u16, entry: usize },
    /// A redirect to the key of this orth entry (an index redirect or an
    /// inflected form): record 0xFFFF, which no file has (a Palm database
    /// has at most 65,535 records, numbered from 0), offset 0. It sorts
    /// after every article in locator order, so a word's own entries come
    /// before those it redirects to.
    Redirect(usize),
    /// The article of this orth entry, which starts in or after a HUFF/CDIC
    /// text record that won't decompress, so its record is unknown: record
    /// 0, which holds the headers, never text, offset 0. Reading it is an
    /// error, for that entry alone.
    Lost(usize),
}

/// The record and offset of a [`Place::Redirect`] and a [`Place::Lost`].
const REDIRECT_AT: (u16, u16) = (0xFFFF, 0);
const LOST_AT: (u16, u16) = (0, 0);

fn pack(place: Place) -> EntryLocator {
    let ((record, offset), entry) = match place {
        Place::Article { record, offset, entry } => ((record, offset), entry),
        Place::Redirect(entry) => (REDIRECT_AT, entry),
        Place::Lost(entry) => (LOST_AT, entry),
    };
    // An index of more than 2^32 entries can't fit in a PDB's records.
    let entry = entry as u32;
    EntryLocator::from_raw((u64::from(record) << 48) | (u64::from(offset) << 32) | u64::from(entry))
}

/// What [`pack`] packed.
fn unpack(locator: EntryLocator) -> Place {
    let raw = locator.to_raw();
    let (record, offset, entry) = ((raw >> 48) as u16, (raw >> 32) as u16, raw as u32 as usize);
    match (record, offset) {
        REDIRECT_AT => Place::Redirect(entry),
        LOST_AT => Place::Lost(entry),
        _ => Place::Article { record, offset, entry },
    }
}

fn convert_error(error: mobi::Error) -> FormatError {
    match error {
        mobi::Error::Io(e) => FormatError::Io(e),
        mobi::Error::Unsupported(what) => FormatError::Unsupported(what),
        mobi::Error::Corrupt(what) => FormatError::Corrupt(what),
        mobi::Error::Drm => FormatError::Refused("This dictionary is DRM-protected and can't be read".into()),
        mobi::Error::Kf8Only => FormatError::Refused("KF8-only Kindle dictionaries aren't supported yet".into()),
        mobi::Error::NotADictionary => FormatError::Refused("Not a dictionary (no headword index)".into()),
    }
}
