//! StarDict dictionaries (`.ifo` + `.idx` or `.idx.gz` + `.dict` or
//! dictzip `.dict.dz`), versions 2.4.2 and 3.0.0, through the `stardict`
//! crate.
//!
//! This is the only file that uses that crate; its types and errors stay
//! here.
//!
//! Each `.idx` record is a headword. Its locator packs the article's offset
//! in the `.dict` file (40 bits) and its size (24 bits), so opening a
//! dictionary reads only its `.ifo`, never its `.idx`, and records sharing
//! an article share a locator. Each whole `.syn` record naming an `.idx`
//! record is a headword too, carrying that record's locator, so it is found
//! and shown like that record's word, with no redirect. A record that doesn't fit (an article over
//! 16 MiB, or starting past 1 TiB) is skipped while indexing, and logged.
//! The crate renders an article as HTML, which goes after its stylesheet.

use std::path::{Path, PathBuf};

use super::{Dictionary, EntryLocator, FileDetails, Format, FormatError, Headword, Metadata, display_title};

/// The format's name, also given as a dictionary's declared format.
const FORMAT_NAME: &str = "StarDict";
/// The declared format of a dictionary read from a `.dict.dz`.
const DICTZIP_FORMAT_NAME: &str = "StarDict (dictzip)";

/// The bits of a locator that hold the article's size.
const SIZE_BITS: u32 = 24;
/// The bits of a locator that hold the article's offset.
const OFFSET_BITS: u32 = 40;

pub(super) struct StarDict;

impl Format for StarDict {
    fn name(&self) -> &'static str {
        FORMAT_NAME
    }

    fn suffixes(&self) -> &'static [&'static str] {
        &["ifo"]
    }

    /// Folder scans skip a `.ifo` that reads fine but doesn't start with a
    /// dictionary's magic line.
    fn holds_dictionary(&self, path: &Path) -> bool {
        stardict::declares_dictionary(path).unwrap_or(true)
    }

    fn open(&self, path: &Path) -> Result<Box<dyn Dictionary>, FormatError> {
        let dictionary = stardict::Dictionary::open(path).map_err(convert_error)?;
        let info = dictionary.info();
        let metadata = Metadata {
            title: display_title(info.bookname(), path),
            description: info.get("description").filter(|d| !d.is_empty()).map(str::to_owned),
            details: details(info, dictionary.is_dictzip()),
        };
        Ok(Box::new(StarDictDictionary { dictionary, metadata, path: path.to_owned() }))
    }
}

struct StarDictDictionary {
    dictionary: stardict::Dictionary,
    metadata: Metadata,
    path: PathBuf,
}

impl Dictionary for StarDictDictionary {
    fn metadata(&self) -> &Metadata {
        &self.metadata
    }

    fn icon_file(&self) -> Option<PathBuf> {
        super::icon_beside(&self.path)
    }

    fn companion_files(&self) -> Vec<PathBuf> {
        self.dictionary.companion_files().into_iter().map(Path::to_owned).collect()
    }

    /// The `.idx` and `.syn` record counts the `.ifo` declares, which may
    /// be wrong.
    fn headword_count(&self) -> u64 {
        let info = self.dictionary.info();
        let synonyms = info.get("synwordcount").and_then(|count| count.parse::<u64>().ok());
        info.word_count().unwrap_or(0).saturating_add(synonyms.unwrap_or(0))
    }

    fn headwords(&self) -> Box<dyn Iterator<Item = Result<Headword, FormatError>> + '_> {
        let read = self.dictionary.index().and_then(|index| Ok((self.dictionary.synonyms()?, index)));
        let (synonyms, index) = match read {
            Ok(read) => read,
            Err(e) => return Box::new(std::iter::once(Err(convert_error(e)))),
        };
        let mut synonyms = synonyms.map(|synonyms| synonyms.into_entries(&index));
        let path = self.path.clone();
        let mut entries = index.into_entries();
        let mut idx_done = false;
        Box::new(std::iter::from_fn(move || {
            loop {
                let entry = match entries.next() {
                    Some(entry) => entry,
                    None => {
                        if !idx_done {
                            idx_done = true;
                            if entries.cut_short() {
                                tracing::warn!(path = %path.display(), "a StarDict .idx file ends in a record cut short; kept the records before it");
                            }
                        }
                        let syn = synonyms.as_mut()?;
                        match syn.next() {
                            Some(entry) => entry,
                            None => {
                                if syn.cut_short() {
                                    tracing::warn!(path = %path.display(), "a StarDict .syn file ends in a record cut short; kept the records before it");
                                }
                                synonyms = None;
                                return None;
                            }
                        }
                    }
                };
                match pack(entry.offset, entry.size) {
                    Some(locator) => return Some(Ok(Headword { text: entry.word, locator })),
                    None => tracing::warn!(
                        path = %path.display(),
                        offset = entry.offset,
                        size = entry.size,
                        "skipped a StarDict article too large to index"
                    ),
                }
            }
        })
        .fuse())
    }

    fn entry(&self, locator: EntryLocator) -> Result<String, FormatError> {
        let (offset, size) = unpack(locator);
        let html = self.dictionary.article(offset, size).map_err(convert_error)?;
        Ok(format!("<style>{}</style>{html}", stardict::STYLESHEET))
    }

    /// A file in the `res` folder beside the `.ifo`, or an article's inline
    /// sound or picture data by the path its HTML gave it.
    fn resource(&self, path: &str) -> Result<Option<Vec<u8>>, FormatError> {
        self.dictionary.resource(path).map_err(convert_error)
    }
}

/// What the `.ifo` declares beyond the title and description.
fn details(info: &stardict::Info, dictzip: bool) -> FileDetails {
    let declared = |key: &str| info.get(key).filter(|value| !value.is_empty()).map(str::to_owned);
    let other = [
        ("Author", "author"),
        ("Email", "email"),
        ("Website", "website"),
        ("Word count", "wordcount"),
        ("Synonym count", "synwordcount"),
    ]
    .into_iter()
    .filter_map(|(name, key)| Some((name.to_owned(), declared(key)?)))
    .collect();
    let format = if dictzip { DICTZIP_FORMAT_NAME } else { FORMAT_NAME };
    FileDetails { format: format.to_owned(), created: declared("date"), other, ..FileDetails::default() }
}

/// The locator of the article of `size` bytes at `offset`, if both fit.
fn pack(offset: u64, size: u32) -> Option<EntryLocator> {
    (offset < 1 << OFFSET_BITS && size < 1 << SIZE_BITS)
        .then(|| EntryLocator::from_raw((offset << SIZE_BITS) | u64::from(size)))
}

/// The offset and size [`pack`] packed.
fn unpack(locator: EntryLocator) -> (u64, u32) {
    let raw = locator.to_raw();
    (raw >> SIZE_BITS, (raw & ((1 << SIZE_BITS) - 1)) as u32)
}

fn convert_error(error: stardict::Error) -> FormatError {
    match error {
        stardict::Error::Io(e) => FormatError::Io(e),
        stardict::Error::NotStarDict => FormatError::Corrupt("not a StarDict dictionary (no StarDict magic line)".to_owned()),
        stardict::Error::UnsupportedVersion(_) => {
            FormatError::Refused("This StarDict version isn't supported (only 2.4.2 and 3.0.0 are)")
        }
        stardict::Error::EmptyIfo => FormatError::Refused("The .ifo file is empty"),
        stardict::Error::Missing(name) => FormatError::Missing(name),
        e @ stardict::Error::PastEnd => FormatError::Corrupt(e.to_string()),
    }
}
