//! The libspeex encoder, wrapped to write a whole Ogg Speex stream the way
//! `speexenc` does. Only for generating test fixtures (the `encode`
//! feature); the app never encodes.

use std::ffi::{c_int, c_void};
use std::io::Cursor;

use ogg::writing::{PacketWriteEndInfo, PacketWriter};

use crate::ffi;

/// The Speex coding mode, which fixes the codec's internal sample rate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// 8 kHz, 160-sample frames.
    Narrowband,
    /// 16 kHz, 320-sample frames.
    Wideband,
    /// 32 kHz, 640-sample frames.
    UltraWideband,
}

impl Mode {
    fn id(self) -> c_int {
        match self {
            Mode::Narrowband => 0,
            Mode::Wideband => 1,
            Mode::UltraWideband => 2,
        }
    }
}

/// What to encode with.
#[derive(Clone, Copy, Debug)]
pub struct EncodeOptions {
    pub mode: Mode,
    /// The rate written into the stream header. Like `speexenc`, the mode
    /// need not match it (e.g. 44,100 Hz in ultra-wideband).
    pub rate: u32,
    /// 1, or 2 for in-band stereo.
    pub channels: u16,
    /// 0–10.
    pub quality: i32,
    pub vbr: bool,
    /// Audio packets per Ogg page (the last page may hold fewer).
    pub packets_per_page: usize,
    pub serial: u32,
}

/// Encodes `samples` (interleaved if stereo) into an Ogg Speex stream:
/// header packet, comment packet, then one frame per packet, each packet's
/// granule position the samples it completes minus the encoder lookahead,
/// as in `speexenc`.
pub fn encode(samples: &[i16], options: &EncodeOptions) -> Vec<u8> {
    let channels = usize::from(options.channels);
    assert!(channels == 1 || channels == 2, "1 or 2 channels");
    assert!(
        samples.len().is_multiple_of(channels),
        "whole sample frames"
    );
    let total = (samples.len() / channels) as i64;

    // SAFETY: each pointer passed below is to a live local of the declared
    // C type, and the encoder state is destroyed once, at the end.
    unsafe {
        let mode = ffi::speex_lib_get_mode(options.mode.id());
        let state = ffi::speex_encoder_init(mode);
        let mut quality: c_int = options.quality;
        ffi::speex_encoder_ctl(state, ffi::SPEEX_SET_QUALITY, (&raw mut quality).cast());
        let mut vbr: c_int = options.vbr.into();
        ffi::speex_encoder_ctl(state, ffi::SPEEX_SET_VBR, (&raw mut vbr).cast());
        let mut rate = options.rate as i32;
        ffi::speex_encoder_ctl(state, ffi::SPEEX_SET_SAMPLING_RATE, (&raw mut rate).cast());
        let mut frame_size: i32 = 0;
        ffi::speex_encoder_ctl(
            state,
            ffi::SPEEX_GET_FRAME_SIZE,
            (&raw mut frame_size).cast(),
        );
        let mut lookahead: i32 = 0;
        ffi::speex_encoder_ctl(state, ffi::SPEEX_GET_LOOKAHEAD, (&raw mut lookahead).cast());

        let mut header: ffi::SpeexHeader = std::mem::zeroed();
        ffi::speex_init_header(
            &raw mut header,
            options.rate as c_int,
            channels as c_int,
            mode,
        );
        header.frames_per_packet = 1;
        header.vbr = options.vbr.into();
        let mut header_len: c_int = 0;
        let header_ptr = ffi::speex_header_to_packet(&raw mut header, &raw mut header_len);
        let header_packet =
            std::slice::from_raw_parts(header_ptr.cast::<u8>(), header_len as usize).to_vec();
        ffi::speex_header_free(header_ptr.cast::<c_void>());

        let mut out = Vec::new();
        let mut writer = PacketWriter::new(Cursor::new(&mut out));
        let serial = options.serial;
        writer
            .write_packet(header_packet, serial, PacketWriteEndInfo::EndPage, 0)
            .unwrap();
        writer
            .write_packet(comment_packet(), serial, PacketWriteEndInfo::EndPage, 0)
            .unwrap();

        let frame_size = frame_size as usize;
        let mut bits = ffi::SpeexBits::zeroed();
        ffi::speex_bits_init(&raw mut bits);
        let mut frame = vec![0i16; frame_size * channels];
        let mut buffer = vec![0u8; 2000];
        let mut id: i64 = 0;
        loop {
            let start = id as usize * frame_size * channels;
            frame.fill(0);
            if start < samples.len() {
                let end = (start + frame_size * channels).min(samples.len());
                frame[..end - start].copy_from_slice(&samples[start..end]);
            }
            if channels == 2 {
                ffi::speex_encode_stereo_int(
                    frame.as_mut_ptr(),
                    frame_size as c_int,
                    &raw mut bits,
                );
            }
            ffi::speex_encode_int(state, frame.as_mut_ptr(), &raw mut bits);
            ffi::speex_bits_insert_terminator(&raw mut bits);
            let len = ffi::speex_bits_write(
                &raw mut bits,
                buffer.as_mut_ptr().cast(),
                buffer.len() as c_int,
            );
            ffi::speex_bits_reset(&raw mut bits);

            let encoded = (id + 1) * frame_size as i64 - i64::from(lookahead);
            let last = encoded >= total;
            let granule = encoded.min(total).max(0) as u64;
            let end_info = if last {
                PacketWriteEndInfo::EndStream
            } else if (id as usize + 1).is_multiple_of(options.packets_per_page) {
                PacketWriteEndInfo::EndPage
            } else {
                PacketWriteEndInfo::NormalPacket
            };
            writer
                .write_packet(buffer[..len as usize].to_vec(), serial, end_info, granule)
                .unwrap();
            if last {
                break;
            }
            id += 1;
        }
        ffi::speex_bits_destroy(&raw mut bits);
        ffi::speex_encoder_destroy(state);
        drop(writer);
        out
    }
}

/// A Vorbis-style comment packet with a vendor string and no comments.
fn comment_packet() -> Vec<u8> {
    let vendor = b"ultra-dict test fixture";
    let mut packet = Vec::new();
    packet.extend_from_slice(&(vendor.len() as u32).to_le_bytes());
    packet.extend_from_slice(vendor);
    packet.extend_from_slice(&0u32.to_le_bytes());
    packet
}
