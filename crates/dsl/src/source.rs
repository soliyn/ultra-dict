//! The text bytes of a DSL file, plain or gzip-compressed, read from any
//! offset of the uncompressed text.

use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::dictzip::{self, Gzip};

#[derive(Debug)]
pub(crate) enum Source {
    Plain { path: PathBuf, len: u64 },
    Compressed(Gzip),
}

impl Source {
    /// Opens `path`, compressed if it starts like gzip, whatever its name.
    pub fn open(path: &Path) -> io::Result<Self> {
        let mut file = File::open(path)?;
        let len = file.metadata()?.len();
        let mut magic = [0u8; 2];
        let compressed = file.read(&mut magic)? == 2 && magic == dictzip::MAGIC;
        if compressed {
            Ok(Self::Compressed(Gzip::open(path)?))
        } else {
            Ok(Self::Plain { path: path.to_owned(), len })
        }
    }

    pub fn is_compressed(&self) -> bool {
        matches!(self, Self::Compressed(_))
    }

    /// Length of the text in bytes (for compressed files, modulo 4 GiB).
    pub fn len(&self) -> u64 {
        match self {
            Self::Plain { len, .. } => *len,
            Self::Compressed(gzip) => gzip.len(),
        }
    }

    /// A reader from byte `offset` of the text to its end.
    pub fn reader_at(&self, offset: u64) -> io::Result<Box<dyn BufRead + '_>> {
        match self {
            Self::Plain { path, .. } => {
                let mut file = File::open(path)?;
                file.seek(SeekFrom::Start(offset))?;
                Ok(Box::new(BufReader::new(file)))
            }
            Self::Compressed(gzip) => gzip.reader_at(offset),
        }
    }

    /// Up to `len` bytes from `offset`; fewer at the end of the text.
    pub fn read_at(&self, offset: u64, len: usize) -> io::Result<Vec<u8>> {
        let mut bytes = Vec::with_capacity(len);
        self.reader_at(offset)?.take(len as u64).read_to_end(&mut bytes)?;
        Ok(bytes)
    }
}
