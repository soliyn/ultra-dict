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
mod media;
mod pango;
mod render;
mod source;
mod syn;
mod xdxf;

use std::fmt;
use std::io;

pub use dictionary::Dictionary;
pub use idx::{Index, IndexEntry};
pub use ifo::Info;
pub use render::STYLESHEET;
pub use syn::Synonyms;

/// Why a dictionary can't be read.
#[derive(Debug)]
pub enum Error {
    /// A file couldn't be read.
    Io(io::Error),
    /// The `.ifo` file doesn't start with the magic line of a dictionary.
    NotStarDict,
    /// The `.ifo` declares a version other than 2.4.2 and 3.0.0 (empty if
    /// it declares none).
    UnsupportedVersion(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => e.fmt(f),
            Self::NotStarDict => f.write_str("not a StarDict dictionary (no StarDict magic line)"),
            Self::UnsupportedVersion(version) if version.is_empty() => {
                f.write_str("no StarDict version declared (only 2.4.2 and 3.0.0 are read)")
            }
            Self::UnsupportedVersion(version) => {
                write!(f, "unsupported StarDict version {version} (only 2.4.2 and 3.0.0 are read)")
            }
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            Self::NotStarDict | Self::UnsupportedVersion(_) => None,
        }
    }
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}
