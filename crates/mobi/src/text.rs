//! Text records: their trailing entries and their compression.

use crate::{Error, corrupt};

/// How the text records are compressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Compression {
    None,
    PalmDoc,
    Huff,
    Unknown(u16),
}

impl Compression {
    pub fn from_code(code: u16) -> Self {
        match code {
            1 => Self::None,
            2 => Self::PalmDoc,
            0x4448 => Self::Huff,
            n => Self::Unknown(n),
        }
    }
}

/// `record` without the trailing entries the extra-data `flags` say end
/// it: for each set bit above bit 0, from the highest down, an entry whose
/// size (itself included) is a varint read backwards from its last byte;
/// then for bit 0, the multibyte bytes, as many as the last byte's low two
/// bits plus one.
pub(crate) fn strip_trailing_entries(record: &[u8], flags: u16) -> Result<&[u8], Error> {
    let cut = || corrupt("a text record is shorter than its trailing entries");
    let mut end = record.len();
    for bit in (1..16).rev() {
        if flags & (1 << bit) == 0 {
            continue;
        }
        let mut size = 0usize;
        let mut shift = 0;
        let mut at = end;
        loop {
            at = at.checked_sub(1).ok_or_else(cut)?;
            let byte = record[at];
            size |= usize::from(byte & 0x7F) << shift;
            shift += 7;
            if byte & 0x80 != 0 || shift >= 28 {
                break;
            }
        }
        end = end.checked_sub(size).ok_or_else(cut)?;
    }
    if flags & 1 != 0 {
        let last = *record[..end].last().ok_or_else(cut)?;
        end = end.checked_sub(usize::from(last & 3) + 1).ok_or_else(cut)?;
    }
    Ok(&record[..end])
}

/// `data`, a text record without its trailing entries, decompressed.
pub(crate) fn decompress(compression: Compression, data: &[u8]) -> Result<Vec<u8>, Error> {
    match compression {
        Compression::None => Ok(data.to_vec()),
        Compression::PalmDoc => palmdoc(data),
        Compression::Huff | Compression::Unknown(_) => Err(Error::Unsupported("unsupported compression".to_owned())),
    }
}

/// PalmDOC's LZ77: literals, runs copied as they are, back-references of
/// 3 to 10 bytes, and a space with a character in one byte.
fn palmdoc(data: &[u8]) -> Result<Vec<u8>, Error> {
    let truncated = || corrupt("a PalmDOC record is cut short");
    let mut out = Vec::with_capacity(4096);
    let mut i = 0;
    while i < data.len() {
        let c = data[i];
        i += 1;
        match c {
            0x00 | 0x09..=0x7F => out.push(c),
            0x01..=0x08 => {
                let run = data.get(i..i + usize::from(c)).ok_or_else(truncated)?;
                out.extend_from_slice(run);
                i += usize::from(c);
            }
            0x80..=0xBF => {
                let next = *data.get(i).ok_or_else(truncated)?;
                i += 1;
                let value = (usize::from(c) << 8) | usize::from(next);
                let distance = (value >> 3) & 0x7FF;
                let length = (value & 7) + 3;
                if distance == 0 || distance > out.len() {
                    return Err(corrupt("a PalmDOC back-reference points before the record's start"));
                }
                for _ in 0..length {
                    out.push(out[out.len() - distance]);
                }
            }
            0xC0..=0xFF => {
                out.push(b' ');
                out.push(c ^ 0x80);
            }
        }
    }
    Ok(out)
}
