//! Decoding one entry: its range of the archive's Ogg Vorbis stream.
//!
//! Symphonia's Ogg reader reads the archive through [`Shifted`], which hides
//! the index so the stream seems to start the file. An accurate seek lands
//! at or before the entry's start; the samples before it are discarded, and
//! exactly `length` samples are kept. The decoder trims the stream's last
//! packet to its final granule position, so an entry that ends with the
//! stream comes out whole and no longer.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::ops::Range;

use symphonia::core::codecs::CodecParameters;
use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::{MediaSource, MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::units::Timestamp;
use symphonia::default::codecs::VorbisDecoder;
use symphonia::default::formats::OggReader;

use crate::header::check_sample_rate;
use crate::{Entry, Error, OggStream, Wav, corrupt};

/// The longest sound decoded. Real ones last a second or two.
const MAX_SECONDS: u64 = 10 * 60;

pub(crate) fn decode(stream: &OggStream, entry: &Entry) -> Result<Wav, Error> {
    let source = Shifted::new(File::open(&stream.path)?, stream.start)?;
    let stream = MediaSourceStream::new(Box::new(source), MediaSourceStreamOptions::default());
    let mut reader = OggReader::try_new(stream, FormatOptions::default()).map_err(damaged)?;
    let track = reader.tracks().first().ok_or_else(|| corrupt("the archive's Ogg stream has no track"))?;
    let track_id = track.id;
    let Some(CodecParameters::Audio(params)) = &track.codec_params else {
        return Err(corrupt("the archive's Ogg stream is not audio"));
    };
    let sample_rate = params.sample_rate.ok_or_else(|| corrupt("the archive's stream has no sample rate"))?;
    let channels = params.channels.as_ref().map_or(0, |c| c.count());
    if sample_rate == 0 || !(1..=2).contains(&channels) {
        return Err(corrupt("the archive's stream is neither mono nor stereo"));
    }
    check_sample_rate(sample_rate)?;
    if u64::from(entry.length) > MAX_SECONDS * u64::from(sample_rate) {
        return Err(corrupt(format!("sound {:?} is longer than {} minutes", entry.name, MAX_SECONDS / 60)));
    }
    let mut wav = Wav { sample_rate, channels: channels as u16, samples: Vec::new() };
    if entry.length == 0 {
        return Ok(wav);
    }
    let mut decoder = VorbisDecoder::try_new(params, &AudioDecoderOptions::default()).map_err(damaged)?;

    let start = u64::from(entry.start);
    let end = start + u64::from(entry.length);
    if start > 0 {
        let to = SeekTo::Timestamp { ts: Timestamp::from(start as i64), track_id };
        reader.seek(SeekMode::Accurate, to).map_err(damaged)?;
        decoder.reset();
    }
    wav.samples.reserve_exact(entry.length as usize * channels);
    let mut buffer: Vec<i16> = Vec::new();
    while let Some(packet) = reader.next_packet().map_err(damaged)? {
        if packet.track_id != track_id {
            continue;
        }
        let decoded = decoder.decode(&packet).map_err(damaged)?;
        let frames = decoded.frames() as u64;
        if frames == 0 {
            continue;
        }
        // The first frame's timestamp: the packet's, once the decoder has
        // trimmed what it had to.
        let first = u64::try_from(packet.pts.get()).unwrap_or(0);
        let last = first + frames;
        if last <= start {
            continue;
        }
        // Past the end with samples missing: a damaged page was skipped.
        if first >= end {
            break;
        }
        buffer.clear();
        decoded.copy_to_vec_interleaved(&mut buffer);
        let from = start.saturating_sub(first) as usize;
        let to = (end.min(last) - first) as usize;
        let frames = frames_of(&buffer, decoded.spec().channels().count(), channels, from..to)?;
        wav.samples.extend_from_slice(frames);
        if last >= end {
            break;
        }
    }
    let expected = entry.length as usize * channels;
    if wav.samples.len() != expected {
        return Err(corrupt(format!("sound {:?} runs past the end of the archive's stream", entry.name)));
    }
    Ok(wav)
}

/// The archive file seen from `offset` on, so that it starts with `OggS`.
struct Shifted {
    file: File,
    offset: u64,
    len: u64,
}

impl Shifted {
    fn new(mut file: File, offset: u64) -> io::Result<Self> {
        let len = file.metadata()?.len().saturating_sub(offset);
        file.seek(SeekFrom::Start(offset))?;
        Ok(Self { file, offset, len })
    }
}

impl Read for Shifted {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.file.read(buf)
    }
}

impl Seek for Shifted {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let target = match pos {
            SeekFrom::Start(pos) => SeekFrom::Start(self.offset + pos),
            other => other,
        };
        let position = self.file.seek(target)?;
        position
            .checked_sub(self.offset)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "seek before the Ogg stream"))
    }
}

impl MediaSource for Shifted {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        Some(self.len)
    }
}

fn damaged(error: symphonia::core::errors::Error) -> Error {
    match error {
        symphonia::core::errors::Error::IoError(e) if e.kind() != io::ErrorKind::UnexpectedEof => Error::Io(e),
        other => Error::Corrupt(format!("the archive's sound stream is damaged: {other}")),
    }
}

/// Frames `range` of `buffer`, interleaved samples in `buffer_channels`
/// channels, which must be the stream's `channels`.
fn frames_of(buffer: &[i16], buffer_channels: usize, channels: usize, range: Range<usize>) -> Result<&[i16], Error> {
    if buffer_channels != channels {
        return Err(corrupt(format!(
            "the archive's stream changes from {channels} to {buffer_channels} channels"
        )));
    }
    buffer
        .get(range.start * channels..range.end * channels)
        .ok_or_else(|| corrupt("the archive's stream decoded to fewer samples than it said"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_buffer_with_other_channels_than_the_stream_is_an_error() {
        let stereo = [1, 2, 3, 4, 5, 6];
        assert_eq!(frames_of(&stereo, 2, 2, 1..3).unwrap(), [3, 4, 5, 6]);
        let error = frames_of(&stereo, 2, 1, 0..3).unwrap_err().to_string();
        assert!(error.contains("changes from 1 to 2 channels"), "{error}");
        assert!(frames_of(&stereo, 1, 2, 0..1).is_err());
        assert!(frames_of(&stereo, 2, 2, 2..4).is_err(), "past the buffer");
    }
}
