//! An opened dictionary: its `.ifo`, and where its `.idx` and `.dict` are.

use std::fs;
use std::path::{Path, PathBuf};

use crate::entry;
use crate::render;
use crate::source::Source;
use crate::{Error, Index, Info};

/// An opened dictionary. Opening reads only the `.ifo`.
#[derive(Debug)]
pub struct Dictionary {
    info: Info,
    idx: PathBuf,
    dict: Source,
}

impl Dictionary {
    /// Opens the dictionary whose `.ifo` file is at `path`, its `.idx` and
    /// `.dict` beside it under the same name.
    pub fn open(path: &Path) -> Result<Self, Error> {
        let info = Info::parse(&fs::read(path)?)?;
        let base = base_name(path);
        Ok(Self { info, idx: sibling(path, &base, "idx"), dict: Source::Plain(sibling(path, &base, "dict")) })
    }

    pub fn info(&self) -> &Info {
        &self.info
    }

    /// Reads the whole `.idx` file.
    pub fn index(&self) -> Result<Index, Error> {
        Ok(Index::new(fs::read(&self.idx)?))
    }

    /// The article of `size` bytes at `offset` in the `.dict` file, as
    /// HTML (to be styled by [`STYLESHEET`](crate::STYLESHEET)).
    pub fn article(&self, offset: u64, size: u32) -> Result<String, Error> {
        let data = self.dict.read_at(offset, size)?;
        let types = self.info.same_type_sequence().unwrap_or_default();
        Ok(render::article(&entry::fields(&data, types.as_bytes())))
    }
}

/// The `.ifo` file's name without its extension.
fn base_name(path: &Path) -> String {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    match name.rsplit_once('.') {
        Some((stem, ext)) if ext.eq_ignore_ascii_case("ifo") => stem.to_owned(),
        _ => name,
    }
}

/// The file `base.extension` beside `path`.
fn sibling(path: &Path, base: &str, extension: &str) -> PathBuf {
    path.with_file_name(format!("{base}.{extension}"))
}
