//! Dictionary file formats.
//!
//! Each supported format is one child module implementing [`Format`] and
//! [`Dictionary`]. Everything outside this module (indexing, search,
//! articles, UI) works only with the types defined here and never names a
//! concrete format or a third-party parser.
//!
//! Adding a format means writing its module and listing it in [`FORMATS`].

mod dsl;
mod lsa;
mod mdict;
mod mobi;
mod stardict;

use std::borrow::Cow;
use std::fmt;
use std::path::{Path, PathBuf};

/// A compiled-in dictionary format.
pub trait Format: Sync {
    /// Short human-readable name, e.g. `"MDict"`.
    fn name(&self) -> &'static str;

    /// Lowercase file-name suffixes this format opens, without the leading
    /// dot: `"mdx"`, or a compound one such as `"dsl.dz"`. A file matches
    /// when its name is a non-empty stem, a dot and the suffix, in any letter
    /// case. If several formats match, the one with the longest suffix wins,
    /// and on a tie the one listed first in [`FORMATS`].
    fn suffixes(&self) -> &'static [&'static str];

    /// Whether a file with this (lowercase) name, though it has one of the
    /// format's suffixes, is part of another dictionary rather than one of
    /// its own (DSL abbreviation files, `x_abrv.dsl`). Formats without such
    /// files keep the default.
    fn is_companion(&self, name: &str) -> bool {
        let _ = name;
        false
    }

    /// Whether this format's dictionaries are sound archives, whose
    /// resources other dictionaries' missing sounds fall back to (see
    /// [`is_sound_archive`]). Other formats keep the default.
    fn is_sound_archive(&self) -> bool {
        false
    }

    /// Whether the file at `path`, which has one of the format's suffixes,
    /// holds a dictionary by its content, for [`is_dictionary_file`]: a
    /// cheap peek for formats whose suffixes other files share too. A file
    /// that can't be read counts as one, so that adding it reports why.
    /// Formats whose suffix says enough keep the default.
    fn holds_dictionary(&self, path: &Path) -> bool {
        let _ = path;
        true
    }

    /// Opens the dictionary at `path` and reads its metadata.
    ///
    /// Opening must be cheap compared to enumerating headwords: it is also
    /// used to fetch articles and resources from an already indexed file.
    fn open(&self, path: &Path) -> Result<Box<dyn Dictionary>, FormatError>;
}

/// An opened dictionary file.
pub trait Dictionary: Send + Sync {
    /// Title, description, and what else the file declares about itself.
    fn metadata(&self) -> &Metadata;

    /// The dictionary's description as it is now (may contain HTML). Formats
    /// that keep it in a separate file (DSL `.ann`) read it here, each time,
    /// rather than when opening; the default is the metadata's.
    fn description(&self) -> Option<String> {
        self.metadata().description.clone()
    }

    /// The picture file the dictionary shows as its icon, if it has one
    /// (see [`icon_beside`]).
    fn icon_file(&self) -> Option<PathBuf> {
        None
    }

    /// The files besides the main one that this dictionary reads, in the
    /// order it reads them (MDict `.mdd` volumes; a DSL dictionary's
    /// abbreviations, annotation and resources). Formats without any keep
    /// the default.
    fn companion_files(&self) -> Vec<PathBuf> {
        Vec::new()
    }

    /// The sound archive this dictionary names as the one its sounds are
    /// in, by the archive's file name without extension (DSL
    /// `#SOUND_DICTIONARY`). Formats that can't name one keep the default.
    fn sound_archive(&self) -> Option<&str> {
        None
    }

    /// Number of headwords [`Dictionary::headwords`] will yield, for
    /// progress reporting. May be an estimate for formats that don't know.
    fn headword_count(&self) -> u64;

    /// Every headword with the locator of its entry, in file order.
    ///
    /// Duplicate headwords are yielded once per entry. After yielding an
    /// error the iterator ends. Dropping the iterator early is how callers
    /// cancel.
    fn headwords(&self) -> Box<dyn Iterator<Item = Result<Headword, FormatError>> + '_>;

    /// The raw article HTML of the entry at `locator`.
    ///
    /// Redirects (MDict `@@@LINK=target`) are returned as-is, not followed:
    /// see [`Dictionary::redirect_target`].
    fn entry(&self, locator: EntryLocator) -> Result<String, FormatError>;

    /// The headword that `entry` (as [`Dictionary::entry`] returned it)
    /// redirects to, if it is a redirect rather than an article. Formats
    /// without redirects keep the default.
    fn redirect_target<'a>(&self, entry: &'a str) -> Option<&'a str> {
        let _ = entry;
        None
    }

    /// The bytes of a resource bundled inside the dictionary's own files,
    /// or `None` if it has none by that name.
    ///
    /// `path` is relative to the dictionary, as written in article HTML,
    /// with `/` separators (`img/a.png`); a leading `/` is ignored. Loose
    /// files next to the dictionary are not this trait's concern.
    fn resource(&self, path: &str) -> Result<Option<Vec<u8>>, FormatError>;
}

/// Every compiled-in format.
static FORMATS: &[&dyn Format] = &[&mdict::Mdict, &dsl::Dsl, &lsa::Lsa, &mobi::Mobi, &stardict::StarDict];

/// Opens `path` with the format its file-name suffix selects.
pub fn open(path: &Path) -> Result<Box<dyn Dictionary>, FormatError> {
    format_for(path)
        .ok_or_else(|| FormatError::Unsupported("not a supported dictionary file".to_owned()))?
        .open(path)
}

/// Whether some compiled-in format opens files like `path` (by file-name
/// suffix), as a dictionary of its own rather than part of another, and the
/// file holds one as far as that format's [peek](Format::holds_dictionary)
/// tells. The one check for what counts as a dictionary file.
pub fn is_dictionary_file(path: &Path) -> bool {
    let name = path.file_name().map(|name| name.to_string_lossy().to_lowercase()).unwrap_or_default();
    format_for(path).is_some_and(|format| !format.is_companion(&name) && format.holds_dictionary(path))
}

/// Whether `path` (by file-name suffix) is a sound archive: a dictionary
/// whose resources are sounds, found by name in any letter case and with
/// any [audio extension](without_audio_extension), which other
/// dictionaries' missing sounds fall back to.
pub fn is_sound_archive(path: &Path) -> bool {
    format_for(path).is_some_and(|format| format.is_sound_archive())
}

/// Extensions a sound's name may have, in any letter case.
const AUDIO_EXTENSIONS: &[&str] = &["wav", "ogg", "mp3", "spx"];

/// `name` without an audio extension (`.wav`, `.ogg`, `.mp3` or `.spx`, in
/// any letter case), or `name` itself if it has none.
pub fn without_audio_extension(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && AUDIO_EXTENSIONS.iter().any(|a| ext.eq_ignore_ascii_case(a)) => stem,
        _ => name,
    }
}

/// `files` (dictionary files found together, e.g. by a folder scan) less
/// those that are an uncompressed copy of another: `x.dsl` is left out when
/// `x.dsl.dz` is there too. Order is kept.
pub fn without_uncompressed_copies(files: Vec<PathBuf>) -> Vec<PathBuf> {
    let key = |path: &Path| path.to_string_lossy().to_lowercase();
    let all: std::collections::HashSet<String> = files.iter().map(|path| key(path)).collect();
    files
        .into_iter()
        .filter(|path| !all.contains(&format!("{}.dz", key(path))))
        .collect()
}

/// Picture extensions an icon file may have.
const ICON_EXTENSIONS: &[&str] = &["bmp", "ico", "png", "jpg"];

/// The icon beside the dictionary file at `path`: a picture of the same
/// name, `x.mdx`, `x.dsl`, `x.dsl.dz` or `x.lsa` having `x.bmp`, `x.ico`, `x.png` or
/// `x.jpg`, the first that exists.
pub(crate) fn icon_beside(path: &Path) -> Option<PathBuf> {
    let stem = stem(path.file_name()?.to_str()?)?;
    ICON_EXTENSIONS
        .iter()
        .map(|ext| path.with_file_name(format!("{stem}.{ext}")))
        .find(|candidate| candidate.is_file())
}

/// The picture file `relative` (as a dictionary names it) in the folder of
/// the dictionary at `path`, if it exists, has an icon extension and lies
/// inside that folder.
pub(crate) fn icon_named(path: &Path, relative: &str) -> Option<PathBuf> {
    let folder = dunce::canonicalize(path.parent()?).ok()?;
    let file = dunce::canonicalize(folder.join(relative)).ok()?;
    let extension = file.extension()?.to_str()?.to_ascii_lowercase();
    (ICON_EXTENSIONS.contains(&extension.as_str()) && file.starts_with(&folder) && file.is_file()).then_some(file)
}

/// A dictionary file name without the format suffix it matches (`x` for
/// `x.mdx` or `x.dsl.dz`, in any letter case), or `None` if it matches none.
pub(crate) fn stem(name: &str) -> Option<&str> {
    let lower = name.to_ascii_lowercase();
    FORMATS
        .iter()
        .flat_map(|format| format.suffixes())
        .filter(|suffix| has_suffix(&lower, suffix))
        .map(|suffix| suffix.len())
        .max()
        .map(|len| &name[..name.len() - len - 1])
}

fn format_for(path: &Path) -> Option<&'static dyn Format> {
    format_among(FORMATS, path)
}

/// The format in `formats` with the longest suffix matching `path`'s file
/// name; on a tie, the earlier one.
fn format_among(formats: &[&'static dyn Format], path: &Path) -> Option<&'static dyn Format> {
    let name = path.file_name()?.to_str()?.to_ascii_lowercase();
    formats
        .iter()
        .flat_map(|&format| format.suffixes().iter().map(move |&suffix| (format, suffix)))
        .filter(|(_, suffix)| has_suffix(&name, suffix))
        .reduce(|best, next| if next.1.len() > best.1.len() { next } else { best })
        .map(|(format, _)| format)
}

/// Whether `name` is a non-empty stem, a dot and `suffix`.
fn has_suffix(name: &str, suffix: &str) -> bool {
    name.strip_suffix(suffix)
        .and_then(|rest| rest.strip_suffix('.'))
        .is_some_and(|stem| !stem.is_empty())
}

/// Dictionary metadata shown in the library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Metadata {
    /// Display title: plain text, never empty. Falls back to the file name.
    pub title: String,
    /// Description as the dictionary provides it (may contain HTML).
    pub description: Option<String>,
    /// What else the file declares about itself.
    pub details: FileDetails,
}

/// What a dictionary file declares about itself beyond its title and
/// description, for the dictionary's information. `None` where the file
/// declares nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileDetails {
    /// The format and the version of it the file was written in, e.g.
    /// `"MDict 2.0"`.
    pub format: String,
    /// The oldest reader version the file asks for.
    pub required_version: Option<String>,
    /// When the file was made, as it writes it (not necessarily a date).
    pub created: Option<String>,
    /// The text encoding it declares, e.g. `"UTF-8"`.
    pub encoding: Option<String>,
    /// How its entries are written, as it declares it, e.g. `"Html"`.
    pub content_format: Option<String>,
    /// Whether looking a headword up tells upper from lower case.
    pub case_sensitive_keys: bool,
    pub encryption: Encryption,
    /// Whether the file carries a stylesheet for its entries.
    pub has_stylesheet: bool,
    /// Its other declared properties, by name, as written. Never secrets
    /// such as a registration code.
    pub other: Vec<(String, String)>,
}

/// How much of a dictionary file is encrypted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Encryption {
    #[default]
    None,
    /// Only the headword index, which readers decrypt without a key.
    Index,
    /// Content that only the user's registration key unlocks.
    NeedsKey,
}

/// A headword and where its entry lives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Headword {
    /// The headword exactly as stored in the dictionary.
    pub text: String,
    /// Where to fetch the entry with [`Dictionary::entry`].
    pub locator: EntryLocator,
}

/// Opaque position of one entry inside one unchanged dictionary file.
///
/// It is the entry's physical position in the file (zero-based, in file
/// order), not anything a particular parser defines, so it stays valid if
/// the reader behind a format is replaced. Store it with
/// [`EntryLocator::to_raw`] and restore it with [`EntryLocator::from_raw`];
/// it is meaningless for any other file or after the file changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EntryLocator(u64);

impl EntryLocator {
    /// Restores a locator previously produced by [`EntryLocator::to_raw`].
    pub const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }

    /// The value to persist.
    pub const fn to_raw(self) -> u64 {
        self.0
    }
}

/// Why a dictionary file could not be opened or read.
#[derive(Debug)]
pub enum FormatError {
    /// The file could not be read (missing, permissions, …).
    Io(std::io::Error),
    /// The dictionary is locked to a registration key, which is unsupported.
    NeedsRegistrationKey,
    /// The file uses a format or feature this build does not support.
    Unsupported(String),
    /// The file is damaged or not what its extension claims.
    Corrupt(String),
    /// The file can't be read, for a reason the format words for the user
    /// as a whole sentence, shown as it is (a DRM-protected Kindle book).
    Refused(Cow<'static, str>),
    /// A file the dictionary needs beside its main file, named here, is
    /// missing.
    Missing(String),
    /// A locator does not name an entry in this file.
    NoSuchEntry(EntryLocator),
}

impl fmt::Display for FormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "cannot read file: {e}"),
            Self::NeedsRegistrationKey => f.write_str("unsupported: needs registration key"),
            Self::Unsupported(what) => write!(f, "unsupported: {what}"),
            Self::Corrupt(what) => write!(f, "damaged dictionary file: {what}"),
            Self::Refused(why) => f.write_str(why),
            Self::Missing(name) => write!(f, "The file {name} is missing"),
            Self::NoSuchEntry(locator) => write!(f, "no entry at position {}", locator.0),
        }
    }
}

impl std::error::Error for FormatError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            _ => None,
        }
    }
}

/// `text` escaped for HTML text and attribute values.
pub(crate) fn escape_html(text: &str) -> String {
    let mut html = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => html.push_str("&amp;"),
            '<' => html.push_str("&lt;"),
            '>' => html.push_str("&gt;"),
            '"' => html.push_str("&quot;"),
            '\'' => html.push_str("&#39;"),
            _ => html.push(ch),
        }
    }
    html
}

/// Builds a display title from a format's raw title: HTML stripped,
/// entities decoded, whitespace collapsed. Falls back to the file stem when
/// the title is absent, blank, or a known authoring-tool placeholder.
pub(crate) fn display_title(raw: Option<&str>, path: &Path) -> String {
    const PLACEHOLDERS: &[&str] = &["Title (No HTML code allowed)"];
    let title = raw.map(strip_html).unwrap_or_default();
    if title.is_empty() || PLACEHOLDERS.iter().any(|p| title.eq_ignore_ascii_case(p)) {
        path.file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default()
    } else {
        title
    }
}

/// Removes tags, decodes common entities and collapses whitespace.
fn strip_html(html: &str) -> String {
    let mut text = String::with_capacity(html.len());
    let mut in_tag = false;
    for ch in html.chars() {
        match ch {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => text.push(ch),
            _ => {}
        }
    }
    decode_entities(&text)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn decode_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp..];
        let decoded = rest.find(';').filter(|&semi| semi <= 10).and_then(|semi| {
            let name = &rest[1..semi];
            let ch = match name {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                _ => {
                    let code = if let Some(hex) = name.strip_prefix("#x").or(name.strip_prefix("#X")) {
                        u32::from_str_radix(hex, 16).ok()
                    } else {
                        name.strip_prefix('#').and_then(|dec| dec.parse().ok())
                    };
                    code.and_then(char::from_u32)
                }
            };
            ch.map(|ch| (ch, semi))
        });
        match decoded {
            Some((ch, semi)) => {
                out.push(ch);
                rest = &rest[semi + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn title(raw: Option<&str>) -> String {
        display_title(raw, Path::new("/dicts/My Dict.mdx"))
    }

    #[test]
    fn title_strips_html_and_entities() {
        assert_eq!(title(Some("<b>Big</b>&nbsp;Dict &amp; Co")), "Big Dict & Co");
        assert_eq!(title(Some("  <font color=red>A</font>\n  B ")), "A B");
        assert_eq!(title(Some("caf&#233; &#x263A;")), "café ☺");
        assert_eq!(title(Some("AT&T")), "AT&T");
    }

    #[test]
    fn title_falls_back_to_file_stem() {
        assert_eq!(title(None), "My Dict");
        assert_eq!(title(Some("")), "My Dict");
        assert_eq!(title(Some("<br/>")), "My Dict");
        assert_eq!(title(Some("Title (No HTML code allowed)")), "My Dict");
    }

    struct Stub(&'static str, &'static [&'static str]);

    impl Format for Stub {
        fn name(&self) -> &'static str {
            self.0
        }

        fn suffixes(&self) -> &'static [&'static str] {
            self.1
        }

        fn open(&self, _: &Path) -> Result<Box<dyn Dictionary>, FormatError> {
            Err(FormatError::Unsupported("stub".to_owned()))
        }
    }

    fn chosen(formats: &[&'static dyn Format], name: &str) -> Option<&'static str> {
        format_among(formats, Path::new(name)).map(|format| format.name())
    }

    #[test]
    fn the_longest_matching_suffix_wins() {
        static FORMATS: &[&dyn Format] = &[&Stub("gzip", &["dz"]), &Stub("dsl", &["dsl", "dsl.dz"])];
        assert_eq!(chosen(FORMATS, "en-ru.dsl.dz"), Some("dsl"));
        assert_eq!(chosen(FORMATS, "EN-RU.DSL.DZ"), Some("dsl"));
        assert_eq!(chosen(FORMATS, "en-ru.dsl"), Some("dsl"));
        assert_eq!(chosen(FORMATS, "en-ru.txt.dz"), Some("gzip"));
        assert_eq!(chosen(FORMATS, ".dsl.dz"), Some("gzip"), "the stem of dsl.dz would be empty");
        assert_eq!(chosen(FORMATS, "dsl.dz.bak"), None);
    }

    #[test]
    fn the_earlier_format_wins_a_tie() {
        static FORMATS: &[&dyn Format] = &[&Stub("first", &["dict"]), &Stub("second", &["dict"])];
        assert_eq!(chosen(FORMATS, "a.dict"), Some("first"));
    }
}
