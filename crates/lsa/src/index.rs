//! The index at the start of an archive.
//!
//! A 9-byte signature, a `u32` entry count, then one record per entry, back
//! to back: the name in UTF-16LE ended by CR LF, a marker (`FF` or `00 FF`),
//! the start sample followed by `FF` (absent from the first record, which
//! starts at 0), and the length in samples. All integers are little-endian.
//! The Ogg stream starts where the last record ends.

use std::io::{BufReader, Read};

use crate::{Entry, Error, corrupt};

/// UTF-16LE `L9SA`, then `FF`.
const SIGNATURE: [u8; 9] = [b'L', 0, b'9', 0, b'S', 0, b'A', 0, 0xFF];

/// The longest name read, in UTF-16 code units. Real names are words or
/// short phrases; the format itself sets no limit.
const MAX_NAME_UNITS: usize = 1024;

/// The fewest bytes a record takes: an empty name's CR LF, the marker and
/// the length.
const MIN_RECORD_LEN: u64 = 4 + 1 + 4;

/// The most entries room is made for before any is read. The largest real
/// archives hold about 36,000.
const MAX_INITIAL_CAPACITY: u32 = 1 << 16;

/// The index of an archive `file_len` bytes long, read from its start.
pub(crate) struct Index {
    pub entries: Vec<Entry>,
    /// Where the Ogg stream starts.
    pub ogg_start: u64,
}

pub(crate) fn read(file: impl Read, file_len: u64) -> Result<Index, Error> {
    let mut reader = Reader { inner: BufReader::new(file), position: 0 };
    let mut signature = [0; 9];
    reader.bytes(&mut signature).map_err(|_| not_an_archive())?;
    if signature != SIGNATURE {
        return Err(not_an_archive());
    }
    let count = reader.u32()?;
    // Every record takes some bytes, so the file's size bounds the count.
    if u64::from(count) > file_len.saturating_sub(reader.position) / MIN_RECORD_LEN {
        return Err(corrupt(format!("the index claims {count} sounds, more than the file can hold")));
    }
    // A huge file can still claim more than memory holds.
    let mut entries = Vec::with_capacity(count.min(MAX_INITIAL_CAPACITY) as usize);
    for i in 0..count {
        let record = reader.position;
        let name = reader.name()?;
        match reader.u8()? {
            0xFF => {}
            0x00 if reader.u8()? == 0xFF => {}
            _ => return Err(corrupt(format!("sound {name:?} has no marker after its name"))),
        }
        let start = if i == 0 {
            0
        } else {
            let start = reader.u32()?;
            if reader.u8()? != 0xFF {
                return Err(corrupt(format!("sound {name:?} has no marker after its start")));
            }
            start
        };
        let length = reader.u32()?;
        if u64::from(start) + u64::from(length) > u64::from(u32::MAX) {
            return Err(corrupt(format!("sound {name:?} ends past the last sample an archive can address")));
        }
        entries.push(Entry { name, record, start, length });
    }
    let ogg_start = reader.position;
    let mut capture = [0; 4];
    if reader.bytes(&mut capture).is_err() || &capture != b"OggS" {
        return Err(corrupt("no Ogg stream follows the index"));
    }
    Ok(Index { entries, ogg_start })
}

struct Reader<R> {
    inner: BufReader<R>,
    position: u64,
}

impl<R: Read> Reader<R> {
    fn bytes(&mut self, buf: &mut [u8]) -> Result<(), Error> {
        self.inner.read_exact(buf).map_err(|e| match e.kind() {
            std::io::ErrorKind::UnexpectedEof => corrupt("the index is cut short"),
            _ => Error::Io(e),
        })?;
        self.position += buf.len() as u64;
        Ok(())
    }

    fn u8(&mut self) -> Result<u8, Error> {
        let mut buf = [0; 1];
        self.bytes(&mut buf)?;
        Ok(buf[0])
    }

    fn u16(&mut self) -> Result<u16, Error> {
        let mut buf = [0; 2];
        self.bytes(&mut buf)?;
        Ok(u16::from_le_bytes(buf))
    }

    fn u32(&mut self) -> Result<u32, Error> {
        let mut buf = [0; 4];
        self.bytes(&mut buf)?;
        Ok(u32::from_le_bytes(buf))
    }

    /// A name: UTF-16LE code units up to CR LF.
    fn name(&mut self) -> Result<String, Error> {
        let mut units = Vec::new();
        loop {
            match self.u16()? {
                0x0D => break,
                unit if units.len() < MAX_NAME_UNITS => units.push(unit),
                _ => return Err(corrupt(format!("a sound's name is longer than {MAX_NAME_UNITS} characters"))),
            }
        }
        if self.u16()? != 0x0A {
            return Err(corrupt("a sound's name is not ended by a line break"));
        }
        Ok(String::from_utf16_lossy(&units))
    }
}

fn not_an_archive() -> Error {
    corrupt("not a Lingvo sound archive (no L9SA signature)")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The count is checked against the file's size, which a huge file
    /// doesn't bound, so the entries are not all allocated up front.
    #[test]
    fn a_huge_count_is_not_allocated_up_front() {
        let mut bytes = SIGNATURE.to_vec();
        bytes.extend(u32::MAX.to_le_bytes());
        let error = read(bytes.as_slice(), u64::MAX).err().expect("cut short");
        assert!(error.to_string().contains("cut short"), "{error}");
    }
}
