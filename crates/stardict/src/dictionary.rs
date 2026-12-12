//! An opened dictionary: its `.ifo`, and where its `.idx`, `.dict` and
//! `.syn` are.

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::entry;
use crate::media::{self, Place, Resource};
use crate::render;
use crate::source::Source;
use crate::{Error, Index, Info, Synonyms, VERSIONS};


/// An opened dictionary. Opening reads the `.ifo`, and the gzip header of a
/// `.dict.dz`.
#[derive(Debug)]
pub struct Dictionary {
    info: Info,
    idx: PathBuf,
    /// Whether the `.idx` is a gzipped `.idx.gz`.
    idx_gzipped: bool,
    /// Whether the `.idx` offsets are 64-bit.
    wide_offsets: bool,
    dict: Source,
    /// The `res` folder beside the `.ifo`, which may not exist.
    res: PathBuf,
    syn: PathBuf,
    /// Where every `.idx` record's article is, sorted, read the first time
    /// inline data is asked for, so that only an article the dictionary has
    /// is ever read for it.
    places: OnceLock<Vec<Place>>,
}

impl Dictionary {
    /// Opens the dictionary whose `.ifo` file is at `path`, its `.idx` (or
    /// `.idx.gz`) and `.dict` (or `.dict.dz`) beside it under the same
    /// name, the compressed one first if both are there. A version not
    /// among [`VERSIONS`] is [`Error::UnsupportedVersion`],
    /// and the `.idx` or `.dict` missing [`Error::Missing`].
    pub fn open(path: &Path) -> Result<Self, Error> {
        let info = Info::parse(&fs::read(path)?)?;
        let version = info.version().unwrap_or_default();
        if !VERSIONS.contains(&version) {
            return Err(Error::UnsupportedVersion(version.to_owned()));
        }
        let wide_offsets = version == "3.0.0" && info.get("idxoffsetbits") == Some("64");
        let base = base_name(path);
        let idx = required(path, &base, &["idx.gz", "idx"])?;
        let idx_gzipped = idx.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("gz"));
        let dict_path = required(path, &base, &["dict.dz", "dict"])?;
        let dict = if dict_path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("dz")) {
            Source::Dictzip { gzip: dictzip::Gzip::open(&dict_path)?, path: dict_path }
        } else {
            Source::Plain(dict_path)
        };
        Ok(Self { info, idx, idx_gzipped, wide_offsets, dict, res: path.with_file_name("res"), syn: sibling(path, &base, "syn"), places: OnceLock::new() })
    }

    /// Whether its articles are read from a `.dict.dz`.
    pub fn is_dictzip(&self) -> bool {
        matches!(self.dict, Source::Dictzip { .. })
    }

    pub fn info(&self) -> &Info {
        &self.info
    }

    /// The files read besides the `.ifo`: the `.idx` (or `.idx.gz`), the
    /// `.dict` (or `.dict.dz`), then the `.syn` if there is one.
    pub fn companion_files(&self) -> Vec<&Path> {
        let mut files = vec![self.idx.as_path(), self.dict.path()];
        if self.syn.is_file() {
            files.push(&self.syn);
        }
        files
    }

    /// Reads the whole `.idx` file, decompressing a `.idx.gz` whole.
    pub fn index(&self) -> Result<Index, Error> {
        let bytes = if self.idx_gzipped {
            let gzip = dictzip::Gzip::open(&self.idx)?;
            let mut bytes = Vec::new();
            gzip.reader_at(0)?.read_to_end(&mut bytes)?;
            bytes
        } else {
            fs::read(&self.idx)?
        };
        Ok(if self.wide_offsets { Index::with_64_bit_offsets(bytes) } else { Index::new(bytes) })
    }

    /// Reads the whole `.syn` file, if there is one.
    pub fn synonyms(&self) -> Result<Option<Synonyms>, Error> {
        match fs::read(&self.syn) {
            Ok(bytes) => Ok(Some(Synonyms::new(bytes))),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// The article of `size` bytes at `offset` in the `.dict` file, as
    /// HTML (to be styled by [`STYLESHEET`](crate::STYLESHEET)).
    pub fn article(&self, offset: u64, size: u32) -> Result<String, Error> {
        let place = Place { offset, size };
        let data = self.read(place)?;
        Ok(render::article(&entry::fields(&data, self.types()), place))
    }

    /// The resource an article names by `path` (relative, with `/` or `\`
    /// separators): a file in the `res` folder beside the `.ifo`, or the
    /// inline sound or picture data an article's HTML gave a made-up path,
    /// if an `.idx` record's article is at the place it names. `None` if
    /// there is none, or the path could leave the folder.
    pub fn resource(&self, path: &str) -> Result<Option<Vec<u8>>, Error> {
        match media::parse(path) {
            None => Ok(None),
            Some(Resource::File(segments)) => Ok(media::read_file(&self.res, &segments)?),
            Some(Resource::Inline { place, field, extension }) => {
                if !self.has_article(place)? {
                    return Ok(None);
                }
                let data = self.read(place)?;
                Ok(media::inline_data(&entry::fields(&data, self.types()), field, &extension))
            }
        }
    }

    /// The bytes of the article at `place`.
    fn read(&self, place: Place) -> Result<Vec<u8>, Error> {
        self.dict.read_at(place.offset, place.size).map_err(|e| match e.kind() {
            io::ErrorKind::UnexpectedEof => Error::PastEnd,
            _ => Error::Io(e),
        })
    }

    /// The content type characters every article holds, or none if each
    /// field names its own.
    fn types(&self) -> &[u8] {
        self.info.same_type_sequence().unwrap_or_default().as_bytes()
    }

    /// Whether an `.idx` record's article is at `place` (a `.syn` record
    /// names one of theirs).
    fn has_article(&self, place: Place) -> Result<bool, Error> {
        let places = match self.places.get() {
            Some(places) => places,
            None => {
                let mut places: Vec<Place> = self.index()?.entries().map(|entry| entry.place()).collect();
                places.sort_unstable();
                places.dedup();
                self.places.get_or_init(|| places)
            }
        };
        Ok(places.binary_search(&place).is_ok())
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
