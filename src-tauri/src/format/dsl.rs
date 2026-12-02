//! ABBYY Lingvo DSL dictionaries, through the `dsl` crate.
//!
//! This is the only file that uses that crate; its types and errors stay
//! here.
//!
//! A DSL dictionary `x.dsl` (or `x.dsl.dz`) may have companion files beside
//! it: `x_abrv.dsl` explains its labels. They are read when first needed,
//! and read again whenever they change, so editing one needs no reindex.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use super::{Dictionary, EntryLocator, FileDetails, Format, FormatError, Headword, Metadata, display_title};

pub(super) struct Dsl;

impl Format for Dsl {
    fn name(&self) -> &'static str {
        "DSL"
    }

    fn suffixes(&self) -> &'static [&'static str] {
        &["dsl", "dsl.dz"]
    }

    fn is_companion(&self, name: &str) -> bool {
        stem(name).is_some_and(|stem| stem.ends_with("_abrv"))
    }

    fn open(&self, path: &Path) -> Result<Box<dyn Dictionary>, FormatError> {
        let dsl = dsl::Dictionary::open(path).map_err(convert_error)?;
        let metadata = Metadata {
            title: display_title(dsl.header().name.as_deref(), path),
            description: None,
            details: FileDetails {
                format: if dsl.is_compressed() { "DSL (dictzip)" } else { "DSL" }.to_owned(),
                encoding: Some(dsl.encoding().to_owned()),
                ..FileDetails::default()
            },
        };
        Ok(Box::new(DslDictionary {
            dsl,
            metadata,
            path: path.to_owned(),
            abbreviations: Fresh::default(),
        }))
    }
}

/// A DSL file name without its `.dsl` or `.dsl.dz` suffix (in any letter
/// case), or `None` if it has neither.
fn stem(name: &str) -> Option<&str> {
    let lower = name.to_ascii_lowercase();
    [".dsl.dz", ".dsl"]
        .into_iter()
        .find(|suffix| lower.ends_with(suffix))
        .map(|suffix| &name[..name.len() - suffix.len()])
}

struct DslDictionary {
    dsl: dsl::Dictionary,
    metadata: Metadata,
    path: PathBuf,
    abbreviations: Fresh<dsl::Abbreviations>,
}

impl DslDictionary {
    /// `<name><ending>` beside the dictionary, for the first of `endings`
    /// that exists.
    fn companion(&self, endings: &[&str]) -> Option<PathBuf> {
        let name = self.path.file_name()?.to_str()?;
        let stem = stem(name)?;
        endings.iter().map(|ending| self.path.with_file_name(format!("{stem}{ending}"))).find(|path| path.is_file())
    }

    fn abbreviations_file(&self) -> Option<PathBuf> {
        self.companion(&["_abrv.dsl.dz", "_abrv.dsl"])
    }
}

impl Dictionary for DslDictionary {
    fn metadata(&self) -> &Metadata {
        &self.metadata
    }

    fn companion_files(&self) -> Vec<PathBuf> {
        self.abbreviations_file().into_iter().collect()
    }

    fn headword_count(&self) -> u64 {
        self.dsl.estimated_card_count()
    }

    fn headwords(&self) -> Box<dyn Iterator<Item = Result<Headword, FormatError>> + '_> {
        match self.dsl.headwords() {
            Ok(headwords) => Box::new(headwords.map(|headword| {
                let headword = headword.map_err(convert_error)?;
                Ok(Headword { text: headword.text, locator: EntryLocator::from_raw(headword.offset) })
            })),
            Err(e) => Box::new(std::iter::once(Err(convert_error(e)))),
        }
    }

    fn entry(&self, locator: EntryLocator) -> Result<String, FormatError> {
        // A damaged abbreviations file only costs the tooltips.
        let abbreviations = self
            .abbreviations
            .get(self.abbreviations_file(), |path| dsl::Abbreviations::open(path).ok())
            .unwrap_or_default();
        let card = self.dsl.card_html_with(locator.to_raw(), &abbreviations).map_err(convert_error)?;
        Ok(format!("<style>{}</style>{card}", dsl::STYLESHEET))
    }

    fn resource(&self, _path: &str) -> Result<Option<Vec<u8>>, FormatError> {
        Ok(None)
    }
}

/// What was read from a companion file, kept while the file stays as it was.
struct Fresh<T> {
    cached: Mutex<Option<Cached<T>>>,
}

struct Cached<T> {
    path: PathBuf,
    stamp: (u64, Option<SystemTime>),
    value: Option<Arc<T>>,
}

impl<T> Default for Fresh<T> {
    fn default() -> Self {
        Self { cached: Mutex::new(None) }
    }
}

impl<T> Fresh<T> {
    /// What `load` reads from `path`, from the cache if the file's size and
    /// modification time are unchanged since. `None` if there is no file or
    /// `load` failed.
    fn get(&self, path: Option<PathBuf>, load: impl FnOnce(&Path) -> Option<T>) -> Option<Arc<T>> {
        let mut cached = self.cached.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(path) = path else {
            *cached = None;
            return None;
        };
        let meta = fs::metadata(&path).ok()?;
        let stamp = (meta.len(), meta.modified().ok());
        if let Some(hit) = cached.as_ref().filter(|c| c.path == path && c.stamp == stamp) {
            return hit.value.clone();
        }
        let value = load(&path).map(Arc::new);
        *cached = Some(Cached { path, stamp, value: value.clone() });
        value
    }
}

fn convert_error(error: dsl::Error) -> FormatError {
    match error {
        dsl::Error::Io(e) => FormatError::Io(e),
        dsl::Error::Unsupported(what) => FormatError::Unsupported(what),
        dsl::Error::NoSuchCard(offset) => FormatError::NoSuchEntry(EntryLocator::from_raw(offset)),
    }
}
