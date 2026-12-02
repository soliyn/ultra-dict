//! The bytes of a DSL file, read from any offset.

use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// A DSL file's text bytes.
#[derive(Debug)]
pub(crate) struct Source {
    path: PathBuf,
    len: u64,
}

impl Source {
    pub fn open(path: &Path) -> io::Result<Self> {
        let len = File::open(path)?.metadata()?.len();
        Ok(Self { path: path.to_owned(), len })
    }

    /// Length of the text in bytes.
    pub fn len(&self) -> u64 {
        self.len
    }

    /// A reader from byte `offset` of the text to its end.
    pub fn reader_at(&self, offset: u64) -> io::Result<Box<dyn BufRead + '_>> {
        let mut file = File::open(&self.path)?;
        file.seek(SeekFrom::Start(offset))?;
        Ok(Box::new(BufReader::new(file)))
    }

    /// Up to `len` bytes from `offset`; fewer at the end of the text.
    pub fn read_at(&self, offset: u64, len: usize) -> io::Result<Vec<u8>> {
        let mut bytes = Vec::with_capacity(len);
        self.reader_at(offset)?.take(len as u64).read_to_end(&mut bytes)?;
        Ok(bytes)
    }
}
