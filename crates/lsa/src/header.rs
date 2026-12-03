//! The stream's format, from its first Ogg page alone: the Vorbis
//! identification header, which gives the channels and the sample rate.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

use crate::{Error, MAX_SAMPLE_RATE, OggStream, Stream, corrupt};

/// An Ogg page header without its segment table.
const PAGE_HEADER_LEN: usize = 27;
/// The identification header's packet type and `vorbis`.
const IDENTIFICATION: &[u8; 7] = b"\x01vorbis";

pub(crate) fn read(stream: &OggStream) -> Result<Stream, Error> {
    let mut file = File::open(&stream.path)?;
    file.seek(SeekFrom::Start(stream.start))?;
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
    check_sample_rate(sample_rate)?;
    Ok(Stream { sample_rate, channels })
}

/// Refuses a sample rate above [`MAX_SAMPLE_RATE`].
pub(crate) fn check_sample_rate(sample_rate: u32) -> Result<(), Error> {
    if sample_rate > MAX_SAMPLE_RATE {
        return Err(corrupt(format!(
            "the archive's stream has a sample rate of {sample_rate} Hz, above {} kHz",
            MAX_SAMPLE_RATE / 1000
        )));
    }
    Ok(())
}

fn no_header() -> Error {
    corrupt("the archive's stream does not start with a Vorbis header")
}
