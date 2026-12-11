//! Where articles are read from: the `.dict` file.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// A dictionary's `.dict` file, opened for each read so that no file stays
/// open between them.
#[derive(Debug)]
pub(crate) enum Source {
    /// An uncompressed `.dict`.
    Plain(PathBuf),
}

impl Source {
    /// The file read.
    pub(crate) fn path(&self) -> &Path {
        match self {
            Self::Plain(path) => path,
        }
    }

    /// The `size` bytes at `offset`. Bytes past the end of the file are an
    /// `UnexpectedEof` error.
    pub(crate) fn read_at(&self, offset: u64, size: u32) -> io::Result<Vec<u8>> {
        match self {
            Self::Plain(path) => {
                let mut file = File::open(path)?;
                file.seek(SeekFrom::Start(offset))?;
                let mut bytes = vec![0; size as usize];
                file.read_exact(&mut bytes)?;
                Ok(bytes)
            }
        }
    }
}
