//! The Palm database container: a 78-byte header, the record list, then the
//! records back to back.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::{Error, corrupt, u16_at, u32_at};

/// The size of the header before the record list.
const HEADER: usize = 78;

/// The type and creator a Kindle file's database header gives, at 60.
const SIGNATURE: &[u8; 8] = b"BOOKMOBI";

/// Whether the file at `path` starts with a Palm database header signed
/// as a Kindle file (BOOKMOBI), whatever follows it.
pub(crate) fn is_kindle_file(path: &Path) -> Result<bool, std::io::Error> {
    let mut header = Vec::with_capacity(HEADER);
    File::open(path)?.take(HEADER as u64).read_to_end(&mut header)?;
    Ok(header.len() == HEADER && &header[60..68] == SIGNATURE)
}

/// Where every record of a database is.
pub(crate) struct Pdb {
    /// Each record's start, then the file's length.
    bounds: Vec<u64>,
}

impl Pdb {
    /// Reads the record list of the database at `path`.
    pub fn open(path: &Path) -> Result<Self, Error> {
        let mut file = File::open(path)?;
        let len = file.metadata()?.len();
        let mut header = [0u8; HEADER];
        file.read_exact(&mut header).map_err(|_| corrupt("not a Kindle file: too short"))?;
        if &header[60..68] != SIGNATURE {
            return Err(corrupt("not a Kindle file: no BOOKMOBI signature"));
        }
        let count = usize::from(u16_at(&header, 76).unwrap_or(0));
        let mut list = vec![0u8; 8 * count];
        file.read_exact(&mut list).map_err(|_| corrupt("the record list is cut short"))?;
        let mut bounds = Vec::with_capacity(count + 1);
        for i in 0..count {
            let start = u64::from(u32_at(&list, 8 * i).unwrap_or(0));
            if start > len || bounds.last().is_some_and(|&previous| start < previous) {
                return Err(corrupt(format!("record {i} is out of place")));
            }
            bounds.push(start);
        }
        bounds.push(len);
        Ok(Self { bounds })
    }

    /// How many records the database has.
    pub fn len(&self) -> usize {
        self.bounds.len() - 1
    }

    /// A reader of the records, over a new handle on `path`.
    pub fn reader(&self, path: &Path) -> Result<Reader<'_>, Error> {
        Ok(Reader { file: File::open(path)?, bounds: &self.bounds })
    }
}

/// Reads whole records.
pub(crate) struct Reader<'a> {
    file: File,
    bounds: &'a [u64],
}

impl Reader<'_> {
    /// Record `n`.
    pub fn read(&mut self, n: usize) -> Result<Vec<u8>, Error> {
        let (Some(&start), Some(&end)) = (self.bounds.get(n), self.bounds.get(n + 1)) else {
            return Err(corrupt(format!("no record {n}")));
        };
        let mut bytes = vec![0u8; (end - start) as usize];
        self.file.seek(SeekFrom::Start(start))?;
        self.file.read_exact(&mut bytes)?;
        Ok(bytes)
    }
}
