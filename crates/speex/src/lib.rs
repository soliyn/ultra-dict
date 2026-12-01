//! Decodes Ogg Speex (`.spx`) to 16-bit PCM WAV, over the vendored libspeex
//! reference decoder, so the webview can play Speex pronunciations.

mod decode;
mod ffi;

#[cfg(feature = "encode")]
mod encode;
#[cfg(feature = "encode")]
pub use encode::{EncodeOptions, Mode, encode};

/// Decoded audio: 16-bit samples, interleaved if stereo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wav {
    /// The playback rate, from the stream header.
    pub sample_rate: u32,
    /// 1 or 2.
    pub channels: u16,
    pub samples: Vec<i16>,
}

impl Wav {
    /// The audio as a RIFF WAVE file: 16-bit little-endian PCM.
    pub fn to_bytes(&self) -> Vec<u8> {
        let block_align = self.channels * 2;
        // The decoder's limits keep every size far below 4 GiB.
        let data_len = (self.samples.len() * 2) as u32;
        let mut out = Vec::with_capacity(44 + data_len as usize);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data_len).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes()); // PCM
        out.extend_from_slice(&self.channels.to_le_bytes());
        out.extend_from_slice(&self.sample_rate.to_le_bytes());
        out.extend_from_slice(&(self.sample_rate * u32::from(block_align)).to_le_bytes());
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

/// Decodes an Ogg Speex stream, or returns `None` if `bytes` isn't one or
/// can't be decoded in full.
pub fn decode(bytes: &[u8]) -> Option<Wav> {
    decode::decode(bytes)
}
