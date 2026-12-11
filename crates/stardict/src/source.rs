//! Where articles are read from: the `.dict` file, or its dictzip
//! `.dict.dz`.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// A dictionary's `.dict` file, opened for each read so that no file stays
/// open between them.
#[derive(Debug)]
pub(crate) enum Source {
    /// An uncompressed `.dict`.
    Plain(PathBuf),
    /// A `.dict.dz`: dictzip, read through its chunk table (the chunk read
    /// last cached), or plain gzip, read from the start.
    Dictzip { path: PathBuf, gzip: dictzip::Gzip },
}

impl Source {
    /// The file read.
    pub(crate) fn path(&self) -> &Path {
        match self {
            Self::Plain(path) | Self::Dictzip { path, .. } => path,
        }
    }

    /// The `size` bytes at `offset`. Bytes past the end of the data are an
    /// `UnexpectedEof` error.
    pub(crate) fn read_at(&self, offset: u64, size: u32) -> io::Result<Vec<u8>> {
        let mut bytes = vec![0; size as usize];
        match self {
            Self::Plain(path) => {
                let mut file = File::open(path)?;
                file.seek(SeekFrom::Start(offset))?;
                file.read_exact(&mut bytes)?;
            }
            Self::Dictzip { gzip, .. } => gzip.reader_at(offset)?.read_exact(&mut bytes)?,
        }
        Ok(bytes)
    }
}
