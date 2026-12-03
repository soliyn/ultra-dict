//! Reads ABBYY Lingvo sound archives (`.lsa`) and decodes their sounds to
//! 16-bit PCM WAV.
//!
//! An archive is an index of named entries followed by one Ogg Vorbis
//! stream; each entry is a range of the stream's decoded samples. The layout
//! is described, with sources, in `docs/research/lsa-format.md`.

mod decode;
mod header;
mod index;
mod ogg;

use std::fmt;
use std::fs::File;
use std::path::{Path, PathBuf};

/// The fastest sample rate accepted, so that the 10-minute limit on a sound
/// bounds its decoded size too.
pub(crate) const MAX_SAMPLE_RATE: u32 = 192_000;

/// One sound in an archive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The name as stored, extension included (`hello.wav`).
    pub name: String,
    /// The byte offset of the entry's record in the archive, which tells it
    /// from every other entry.
    pub record: u64,
    /// The first sample (per channel) of the sound in the decoded stream.
    pub start: u32,
    /// The number of samples (per channel).
    pub length: u32,
}

/// An opened archive: its index, read in full.
pub struct Archive {
    stream: OggStream,
    entries: Vec<Entry>,
}

/// Where an archive's Ogg stream is: the file, and the byte it starts at.
pub(crate) struct OggStream {
    pub path: PathBuf,
    pub start: u64,
}

impl Archive {
    /// Opens the archive at `path` and reads its index. Entries that start
    /// or end past the stream's last sample, as its last whole page gives
    /// it, are left out: they could never decode.
    pub fn open(path: &Path) -> Result<Self, Error> {
        let file = File::open(path)?;
        let len = file.metadata()?.len();
        let index = index::read(&file, len)?;
        let total = ogg::total_samples(&file, index.ogg_start, len)?;
        let mut entries = index.entries;
        entries.retain(|entry| u64::from(entry.start) + u64::from(entry.length) <= total);
        Ok(Self { stream: OggStream { path: path.to_owned(), start: index.ogg_start }, entries })
    }

    /// Every entry, in file order.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// The entry whose record starts at byte `record`, if there is one.
    pub fn entry_at(&self, record: u64) -> Option<&Entry> {
        let i = self.entries.binary_search_by_key(&record, |entry| entry.record).ok()?;
        Some(&self.entries[i])
    }

    /// Decodes `entry` (one of this archive's) to exactly `length` samples
    /// per channel, at the stream's rate. A zero-length entry decodes to no
    /// samples. Refuses an entry longer than 10 minutes, and fails if the
    /// stream is damaged or ends before the entry does.
    pub fn decode(&self, entry: &Entry) -> Result<Wav, Error> {
        decode::decode(&self.stream, entry)
    }

    /// The stream's format, read from its first header alone, without
    /// decoding any audio. A stream faster than 192 kHz is refused.
    pub fn stream(&self) -> Result<Stream, Error> {
        header::read(&self.stream)
    }
}

/// The format of an archive's Ogg Vorbis stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stream {
    pub sample_rate: u32,
    pub channels: u16,
}

/// Decoded audio: 16-bit samples, interleaved if stereo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wav {
    /// The playback rate, from the stream.
    pub sample_rate: u32,
    /// 1 or 2, from the stream.
    pub channels: u16,
    pub samples: Vec<i16>,
}

impl Wav {
    /// The audio as a RIFF WAVE file: 16-bit little-endian PCM. A size too
    /// big for its header field is written as the field's largest value;
    /// decoded sounds, at most 10 minutes at 192 kHz, never come near.
    pub fn to_bytes(&self) -> Vec<u8> {
        let block_align = u16::try_from(u32::from(self.channels) * 2).unwrap_or(u16::MAX);
        let byte_rate = u32::try_from(u64::from(self.sample_rate) * u64::from(block_align)).unwrap_or(u32::MAX);
        let data_len = u32::try_from(self.samples.len() as u64 * 2).unwrap_or(u32::MAX);
        let mut out = Vec::with_capacity(44 + self.samples.len() * 2);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&data_len.saturating_add(36).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes()); // PCM
        out.extend_from_slice(&self.channels.to_le_bytes());
        out.extend_from_slice(&self.sample_rate.to_le_bytes());
        out.extend_from_slice(&byte_rate.to_le_bytes());
        out.extend_from_slice(&block_align.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_len.to_le_bytes());
        for sample in &self.samples {
            out.extend_from_slice(&sample.to_le_bytes());
        }
        out
    }
}

/// Why an archive could not be read or a sound decoded.
#[derive(Debug)]
pub enum Error {
    /// The file could not be read.
    Io(std::io::Error),
    /// The file is not an archive, or is damaged.
    Corrupt(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "cannot read file: {e}"),
            Self::Corrupt(what) => f.write_str(what),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            Self::Corrupt(_) => None,
        }
    }
}

/// A [`Error::Corrupt`] saying `what`.
pub(crate) fn corrupt(what: impl Into<String>) -> Error {
    Error::Corrupt(what.into())
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
