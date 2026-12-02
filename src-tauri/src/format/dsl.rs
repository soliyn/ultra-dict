//! ABBYY Lingvo DSL dictionaries, through the `dsl` crate.
//!
//! This is the only file that uses that crate; its types and errors stay
//! here.
//!
//! A DSL dictionary `x.dsl` (or `x.dsl.dz`) may have companion files beside
//! it: `x_abrv.dsl` explains its labels, `x.ann` describes it, and
//! `x.dsl.files.zip` or an `x.dsl.files` folder holds its pictures and
//! sounds. They are read when first needed, and read again whenever they
//! change, so editing one needs no reindex. A picture is its icon, which the
//! library looks for only when indexing.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Read;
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
        let header = dsl.header();
        let languages = [("Index language", &header.index_language), ("Contents language", &header.contents_language)];
        let metadata = Metadata {
            title: display_title(header.name.as_deref(), path),
            // Read from the annotation each time: see `description`.
            description: None,
            details: FileDetails {
                format: if dsl.is_compressed() { "DSL (dictzip)" } else { "DSL" }.to_owned(),
                encoding: Some(dsl.encoding().to_owned()),
                other: languages
                    .into_iter()
                    .filter_map(|(name, value)| Some((name.to_owned(), value.clone()?)))
                    .collect(),
                ..FileDetails::default()
            },
        };
        Ok(Box::new(DslDictionary {
            dsl,
            metadata,
            path: path.to_owned(),
            abbreviations: Fresh::default(),
            archive: Fresh::default(),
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
    archive: Fresh<Archive>,
}

impl DslDictionary {
    /// `<name><ending>` beside the dictionary, `<name>` being its file name
    /// without `.dsl` or `.dsl.dz`, for the first of `endings` that is a
    /// file (or a folder, if `folder`).
    fn companion(&self, endings: &[&str], folder: bool) -> Option<PathBuf> {
        let name = self.path.file_name()?.to_str()?;
        let stem = stem(name)?;
        endings
            .iter()
            .map(|ending| self.path.with_file_name(format!("{stem}{ending}")))
            .find(|path| if folder { path.is_dir() } else { path.is_file() })
    }

    fn abbreviations_file(&self) -> Option<PathBuf> {
        self.companion(&["_abrv.dsl.dz", "_abrv.dsl"], false)
    }

    fn annotation_file(&self) -> Option<PathBuf> {
        self.companion(&[".ann"], false)
    }

    fn resource_archive(&self) -> Option<PathBuf> {
        self.companion(&[".dsl.files.zip", ".dsl.dz.files.zip"], false)
    }

    fn resource_folder(&self) -> Option<PathBuf> {
        self.companion(&[".dsl.files", ".dsl.dz.files", ".files"], true)
    }
}

impl Dictionary for DslDictionary {
    fn metadata(&self) -> &Metadata {
        &self.metadata
    }

    /// The annotation file's text, escaped, its lines kept apart.
    fn description(&self) -> Option<String> {
        let text = dsl::read_annotation(&self.annotation_file()?).ok()?;
        let lines: Vec<String> = text.lines().map(escape_html).collect();
        (!text.is_empty()).then(|| lines.join("<br>"))
    }

    /// The file `#ICON_FILE` names, else the picture of the same name.
    fn icon_file(&self) -> Option<PathBuf> {
        let named = self.dsl.header().icon_file.as_deref();
        named.and_then(|name| super::icon_named(&self.path, name)).or_else(|| super::icon_beside(&self.path))
    }

    fn companion_files(&self) -> Vec<PathBuf> {
        [
            self.abbreviations_file(),
            self.annotation_file(),
            self.icon_file(),
            self.resource_archive(),
            self.resource_folder(),
        ]
        .into_iter()
        .flatten()
        .collect()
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

    /// From the resource archive first, then the resource folder.
    fn resource(&self, path: &str) -> Result<Option<Vec<u8>>, FormatError> {
        let segments: Vec<&str> = path.split(['/', '\\']).filter(|s| !s.is_empty() && *s != ".").collect();
        if segments.is_empty() || segments.iter().any(|s| *s == ".." || s.contains(':')) {
            return Ok(None);
        }
        let name = segments.join("/");
        if let Some(archive) = self.archive.get(self.resource_archive(), |path| Archive::open(path).ok())
            && let Some(bytes) = archive.read(&name)?
        {
            return Ok(Some(bytes));
        }
        let Some(folder) = self.resource_folder() else {
            return Ok(None);
        };
        let file = segments.iter().fold(folder.clone(), |path, segment| path.join(segment));
        // Only a file really inside the folder, not one a link leads to.
        let inside = match (file.canonicalize(), folder.canonicalize()) {
            (Ok(file), Ok(folder)) => file.starts_with(folder) && file.is_file(),
            _ => false,
        };
        if !inside {
            return Ok(None);
        }
        Ok(Some(fs::read(file).map_err(FormatError::Io)?))
    }
}

/// An opened resource archive, its entries also findable in any letter case.
struct Archive {
    zip: Mutex<zip::ZipArchive<File>>,
    by_lowercase: HashMap<String, String>,
}

impl Archive {
    fn open(path: &Path) -> Result<Self, zip::result::ZipError> {
        let zip = zip::ZipArchive::new(File::open(path)?)?;
        let by_lowercase = zip
            .file_names()
            .filter_map(Result::ok)
            .map(|name| (name.to_lowercase(), name.into_owned()))
            .collect();
        Ok(Self { zip: Mutex::new(zip), by_lowercase })
    }

    /// The bytes of entry `name` (a `/`-separated path), or `None` if there
    /// is none by that name.
    fn read(&self, name: &str) -> Result<Option<Vec<u8>>, FormatError> {
        let mut zip = self.zip.lock().unwrap_or_else(PoisonError::into_inner);
        let name = match self.by_lowercase.get(&name.to_lowercase()) {
            Some(stored) => stored.clone(),
            None => return Ok(None),
        };
        let mut entry = zip.by_name(&name).map_err(|e| FormatError::Corrupt(e.to_string()))?;
        let mut bytes = Vec::with_capacity(usize::try_from(entry.size()).unwrap_or(0).min(1 << 24));
        entry.read_to_end(&mut bytes).map_err(FormatError::Io)?;
        Ok(Some(bytes))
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

fn escape_html(text: &str) -> String {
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

fn convert_error(error: dsl::Error) -> FormatError {
    match error {
        dsl::Error::Io(e) => FormatError::Io(e),
        dsl::Error::Unsupported(what) => FormatError::Unsupported(what),
        dsl::Error::NoSuchCard(offset) => FormatError::NoSuchEntry(EntryLocator::from_raw(offset)),
    }
}
