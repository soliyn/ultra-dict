//! The stream's format, from its first Ogg page alone: the Vorbis
//! identification header, which gives the channels and the sample rate.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::{Error, Stream};

/// An Ogg page header without its segment table.
const PAGE_HEADER_LEN: usize = 27;
/// The identification header's packet type and `vorbis`.
const IDENTIFICATION: &[u8; 7] = b"\x01vorbis";

pub(crate) fn read(path: &Path, ogg_start: u64) -> Result<Stream, Error> {
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(ogg_start))?;
    // A first page carries the identification header alone: the page
    // header, a segment table and a 30-byte packet.
    let mut page = Vec::new();
    file.take(PAGE_HEADER_LEN as u64 + 255 + 30).read_to_end(&mut page)?;
    if page.len() < PAGE_HEADER_LEN || &page[..4] != b"OggS" {
        return Err(no_header());
    }
    let segments = usize::from(page[26]);
    let packet = page.get(PAGE_HEADER_LEN + segments..).ok_or_else(no_header)?;
    // The type and `vorbis`, a zero version, then the channels and the rate.
    if packet.len() < 16 || &packet[..7] != IDENTIFICATION || packet[7..11] != [0; 4] {
        return Err(no_header());
    }
    let channels = u16::from(packet[11]);
    let sample_rate = u32::from_le_bytes([packet[12], packet[13], packet[14], packet[15]]);
    if channels == 0 || sample_rate == 0 {
        return Err(no_header());
    }
    Ok(Stream { sample_rate, channels })
}

fn no_header() -> Error {
    Error::Corrupt("the archive's stream does not start with a Vorbis header".to_owned())
}
