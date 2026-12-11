//! An opened dictionary: its `.ifo`, and where its `.idx` and `.dict` are.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::entry;
use crate::media::{self, Place, Resource};
use crate::render;
use crate::source::Source;
use crate::{Error, Index, Info};

/// An opened dictionary. Opening reads only the `.ifo`.
#[derive(Debug)]
pub struct Dictionary {
    info: Info,
    idx: PathBuf,
    dict: Source,
    /// The `res` folder beside the `.ifo`, which may not exist.
    res: PathBuf,
}

impl Dictionary {
    /// Opens the dictionary whose `.ifo` file is at `path`, its `.idx` and
    /// `.dict` beside it under the same name. Either missing is
    /// [`Error::Missing`].
    pub fn open(path: &Path) -> Result<Self, Error> {
        let info = Info::parse(&fs::read(path)?)?;
        let base = base_name(path);
        let idx = required(path, &base, &["idx"])?;
        let dict = Source::Plain(required(path, &base, &["dict"])?);
        Ok(Self { info, idx, dict, res: path.with_file_name("res") })
    }

    pub fn info(&self) -> &Info {
        &self.info
    }

    /// The files read besides the `.ifo`: the `.idx`, then the `.dict`.
    pub fn companion_files(&self) -> Vec<&Path> {
        vec![&self.idx, self.dict.path()]
    }

    /// Reads the whole `.idx` file.
    pub fn index(&self) -> Result<Index, Error> {
        Ok(Index::new(fs::read(&self.idx)?))
    }

    /// The article of `size` bytes at `offset` in the `.dict` file, as
    /// HTML (to be styled by [`STYLESHEET`](crate::STYLESHEET)).
    pub fn article(&self, offset: u64, size: u32) -> Result<String, Error> {
        let data = self.dict.read_at(offset, size).map_err(|e| match e.kind() {
            io::ErrorKind::UnexpectedEof => Error::PastEnd,
            _ => Error::Io(e),
        })?;
        let types = self.info.same_type_sequence().unwrap_or_default();
        Ok(render::article(&entry::fields(&data, types.as_bytes()), Place { offset, size }))
    }

    /// The resource an article names by `path` (relative, with `/` or `\`
    /// separators): a file in the `res` folder beside the `.ifo`, or the
    /// inline sound or picture data an article's HTML gave a made-up path.
    /// `None` if there is none, or the path could leave the folder.
    pub fn resource(&self, path: &str) -> Result<Option<Vec<u8>>, Error> {
        match media::parse(path) {
            None => Ok(None),
            Some(Resource::File(segments)) => Ok(media::read_file(&self.res, &segments)?),
            Some(Resource::Inline { place, field, extension }) => {
                let data = self.dict.read_at(place.offset, place.size)?;
                let types = self.info.same_type_sequence().unwrap_or_default();
                Ok(media::inline_data(&entry::fields(&data, types.as_bytes()), field, &extension))
            }
        }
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

/// The first of the files `base.extension` beside `path` that exists, for
/// each of `extensions` in turn, or [`Error::Missing`] naming the last.
fn required(path: &Path, base: &str, extensions: &[&str]) -> Result<PathBuf, Error> {
    let candidates: Vec<PathBuf> = extensions.iter().map(|extension| sibling(path, base, extension)).collect();
    match candidates.iter().find(|candidate| candidate.is_file()) {
        Some(found) => Ok(found.clone()),
        None => {
            let last = candidates.last().expect("an extension");
            Err(Error::Missing(last.file_name().unwrap_or_default().to_string_lossy().into_owned()))
        }
    }
}

/// The file `base.extension` beside `path`.
fn sibling(path: &Path, base: &str, extension: &str) -> PathBuf {
    path.with_file_name(format!("{base}.{extension}"))
}
