//! Reads StarDict dictionaries: the `.ifo` header, the `.idx` headword
//! index (or `.idx.gz`) and the articles in the `.dict` file (or dictzip
//! `.dict.dz`), which it renders as HTML.
//!
//! The format is described in `docs/spec-v2.md`, "StarDict dictionaries".
//! It has no app code and doesn't log.

mod dictionary;
mod entry;
mod idx;
mod ifo;
mod markup;
mod media;
mod pango;
mod render;
mod source;
mod syn;
mod xdxf;

use std::fmt;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

pub use dictionary::Dictionary;
pub use idx::{Index, IndexEntry, IntoEntries};
pub use ifo::Info;
pub use render::STYLESHEET;
pub use syn::{SynEntries, Synonyms};

/// The versions read: 2.4.2, and 3.0.0, which may declare 64-bit offsets.
pub const VERSIONS: [&str; 2] = ["2.4.2", "3.0.0"];

/// Why a dictionary can't be read.
#[derive(Debug)]
pub enum Error {
    /// A file couldn't be read.
    Io(io::Error),
    /// The `.ifo` file doesn't start with the magic line of a dictionary.
    NotStarDict,
    /// The `.ifo` declares a version not among [`VERSIONS`] (empty if it
    /// declares none).
    UnsupportedVersion(String),
    /// The `.ifo` file is empty.
    EmptyIfo,
    /// A file the dictionary needs, named here, isn't beside its `.ifo`.
    Missing(String),
    /// An article lies, at least partly, past the end of the `.dict` file.
    PastEnd,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => e.fmt(f),
            Self::NotStarDict => f.write_str("not a StarDict dictionary (no StarDict magic line)"),
            Self::UnsupportedVersion(version) if version.is_empty() => {
                write!(f, "no StarDict version declared (only {} are read)", VERSIONS.join(" and "))
            }
            Self::UnsupportedVersion(version) => {
                write!(f, "unsupported StarDict version {version} (only {} are read)", VERSIONS.join(" and "))
            }
            Self::EmptyIfo => f.write_str("the .ifo file is empty"),
            Self::Missing(name) => write!(f, "{name} is missing"),
            Self::PastEnd => f.write_str("the article lies past the end of the .dict file"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            Self::NotStarDict | Self::UnsupportedVersion(_) | Self::EmptyIfo | Self::Missing(_) | Self::PastEnd => None,
        }
    }
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

/// Whether the `.ifo` file at `path` may be a dictionary's: `false` only
/// if it reads fine but doesn't start with a dictionary's magic line (a
/// tree dictionary, a resource database, an unrelated file). An empty one
/// may be, so that adding it shows why it can't be read.
pub fn declares_dictionary(path: &Path) -> io::Result<bool> {
    let mut start = Vec::new();
    File::open(path)?.take(ifo::MAGIC_LINE_MAX as u64).read_to_end(&mut start)?;
    Ok(start.is_empty() || ifo::starts_with_magic(&start))
}
