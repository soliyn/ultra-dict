//! The stream's length, from its last whole Ogg page alone: that page's
//! granule position is the number of samples decoded up to its end.

use std::io::{Read, Seek, SeekFrom};

use crate::Error;

/// An Ogg page header without its segment table.
const PAGE_HEADER_LEN: usize = 27;
/// The longest page: the header, 255 segments and 255 bytes in each.
const MAX_PAGE_LEN: u64 = PAGE_HEADER_LEN as u64 + 255 + 255 * 255;
/// How much of the file's end is searched: room for a whole last page even
/// when the file ends partway through another.
const WINDOW: u64 = 2 * MAX_PAGE_LEN;

/// The number of samples in the Ogg stream that starts at byte `ogg_start`
/// of `file`, `file_len` bytes long: the granule position of the last page
/// in the file's final stretch that is whole, passes its checksum and ends a
/// packet. 0 if there is none.
pub(crate) fn total_samples(mut file: impl Read + Seek, ogg_start: u64, file_len: u64) -> Result<u64, Error> {
    let window = file_len.saturating_sub(ogg_start).min(WINDOW);
    file.seek(SeekFrom::Start(file_len - window))?;
    let mut tail = Vec::with_capacity(window as usize);
    file.take(window).read_to_end(&mut tail)?;
    let found = (0..tail.len().saturating_sub(3))
        .rev()
        .filter(|&at| tail[at..].starts_with(b"OggS"))
        .find_map(|at| granule(&tail[at..]));
    Ok(found.unwrap_or(0))
}

/// The granule position of the page at the start of `bytes`, if it is whole,
/// passes its checksum and ends a packet (the position isn't -1).
fn granule(bytes: &[u8]) -> Option<u64> {
    let header = bytes.get(..PAGE_HEADER_LEN)?;
    if header[4] != 0 {
        return None;
    }
    let segments = usize::from(header[26]);
    let table = bytes.get(PAGE_HEADER_LEN..PAGE_HEADER_LEN + segments)?;
    let body: usize = table.iter().map(|&n| usize::from(n)).sum();
    let page = bytes.get(..PAGE_HEADER_LEN + segments + body)?;
    let stored = u32::from_le_bytes([page[22], page[23], page[24], page[25]]);
    if crc(page) != stored {
        return None;
    }
    let granule = i64::from_le_bytes(page[6..14].try_into().ok()?);
    u64::try_from(granule).ok()
}

/// The Ogg page checksum: CRC-32 with polynomial 0x04C11DB7, unreflected,
/// over the page with its checksum field read as zero.
fn crc(page: &[u8]) -> u32 {
    page.iter().enumerate().fold(0, |crc, (i, &byte)| {
        let byte = if (22..26).contains(&i) { 0 } else { byte };
        (crc << 8) ^ CRC_TABLE[usize::from((crc >> 24) as u8 ^ byte)]
    })
}

const CRC_TABLE: [u32; 256] = {
    let mut table = [0; 256];
    let mut i = 0;
    while i < 256 {
        let mut crc = (i as u32) << 24;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 0x8000_0000 != 0 { (crc << 1) ^ 0x04C1_1DB7 } else { crc << 1 };
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
};
