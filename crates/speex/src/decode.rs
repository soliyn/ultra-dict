//! Ogg Speex → PCM, following the reference player `speexdec` (Speex 1.2.1,
//! src/speexdec.c): the same header handling, frame loop and trimming, so
//! the output matches what it would write.

use std::ffi::{c_int, c_void};
use std::io::Cursor;

use ogg::reading::PacketReader;

use crate::{Wav, ffi};

/// The playback rates accepted from a header.
const RATES: std::ops::RangeInclusive<i32> = 1_000..=192_000;

/// The largest stream decoded: far beyond any pronunciation (typically
/// 2–50 KB), small enough that a hostile file can't cost much.
const MAX_INPUT_BYTES: usize = 16 * 1024 * 1024;

/// The longest audio decoded, in seconds at the header's rate.
const MAX_SECONDS: usize = 10 * 60;

/// The most frames one packet may hold (`speexenc` writes at most 10).
const MAX_FRAMES_PER_PACKET: i32 = 10;

/// The fields of the 80-byte Speex header packet this decoder uses
/// (speex_header.h; integers are little-endian), each checked to be in
/// range before any of it reaches libspeex.
struct Header {
    rate: i32,
    /// 0 narrowband, 1 wideband, 2 ultra-wideband.
    mode: i32,
    mode_bitstream_version: i32,
    /// 1 or 2.
    channels: i32,
    /// 1 to [`MAX_FRAMES_PER_PACKET`] (0 in the file means 1).
    frames_per_packet: i32,
    extra_headers: i32,
}

impl Header {
    fn parse(packet: &[u8]) -> Option<Header> {
        if packet.len() < 80 || &packet[..8] != b"Speex   " {
            return None;
        }
        let field =
            |offset: usize| i32::from_le_bytes(packet[offset..offset + 4].try_into().unwrap());
        let version_id = field(28);
        let frames_per_packet = field(64);
        let header = Header {
            rate: field(36),
            mode: field(40),
            mode_bitstream_version: field(44),
            channels: field(48),
            frames_per_packet: frames_per_packet.max(1),
            extra_headers: field(68),
        };
        let valid = version_id <= 1
            && RATES.contains(&header.rate)
            && (0..ffi::SPEEX_NB_MODES).contains(&header.mode)
            && (header.channels == 1 || header.channels == 2)
            && (0..=MAX_FRAMES_PER_PACKET).contains(&frames_per_packet)
            && header.extra_headers >= 0;
        valid.then_some(header)
    }
}

/// A libspeex decoder state with its bit buffer and, for stereo, its stereo
/// state, freed on drop.
struct Decoder {
    state: *mut c_void,
    bits: Box<ffi::SpeexBits>,
    /// Null for mono.
    stereo: *mut ffi::SpeexStereoState,
    frame_size: usize,
    lookahead: i64,
}

impl Decoder {
    fn new(header: &Header) -> Option<Decoder> {
        // SAFETY: `Header::parse` checked the mode id is one libspeex has.
        // The state and bits are initialised here and freed once, in `drop`.
        let mut decoder = unsafe {
            let mode = ffi::speex_lib_get_mode(header.mode);
            // As speexdec: the stream must use this library's bitstream.
            if mode.is_null() || (*mode).bitstream_version != header.mode_bitstream_version {
                return None;
            }
            let state = ffi::speex_decoder_init(mode);
            if state.is_null() {
                return None;
            }
            let mut bits = Box::new(ffi::SpeexBits::zeroed());
            ffi::speex_bits_init(&raw mut *bits);
            let mut decoder = Decoder {
                state,
                bits,
                stereo: std::ptr::null_mut(),
                frame_size: 0,
                lookahead: 0,
            };
            if header.channels != 1 {
                // As speexdec: anything but mono decodes as stereo, through
                // the standard in-band stereo handler.
                decoder.stereo = ffi::speex_stereo_state_init();
                if decoder.stereo.is_null() {
                    return None;
                }
                let mut callback = ffi::SpeexCallback {
                    callback_id: ffi::SPEEX_INBAND_STEREO,
                    func: ffi::speex_std_stereo_request_handler,
                    data: decoder.stereo.cast(),
                    reserved1: std::ptr::null_mut(),
                    reserved2: 0,
                };
                // libspeex copies the callback.
                ffi::speex_decoder_ctl(state, ffi::SPEEX_SET_HANDLER, (&raw mut callback).cast());
            }
            decoder
        };
        decoder.ctl(ffi::SPEEX_SET_ENH, 1);
        let frame_size = decoder.ctl(ffi::SPEEX_GET_FRAME_SIZE, 0);
        decoder.ctl(ffi::SPEEX_SET_SAMPLING_RATE, header.rate);
        let lookahead = decoder.ctl(ffi::SPEEX_GET_LOOKAHEAD, 0);
        decoder.frame_size = usize::try_from(frame_size).ok()?;
        decoder.lookahead = i64::from(lookahead);
        Some(decoder)
    }

    /// A decoder request whose argument is one `int`, set to `value` before
    /// the call; returns the `int` after it.
    fn ctl(&mut self, request: c_int, value: c_int) -> c_int {
        let mut value = value;
        // SAFETY: every request used here reads or writes a single int.
        unsafe { ffi::speex_decoder_ctl(self.state, request, (&raw mut value).cast()) };
        value
    }

    /// Loads one Ogg packet into the bit buffer.
    fn read_packet(&mut self, packet: &[u8]) -> Option<()> {
        let len = c_int::try_from(packet.len()).ok()?;
        // SAFETY: libspeex copies `len` bytes from `packet`.
        unsafe { ffi::speex_bits_read_from(&raw mut *self.bits, packet.as_ptr().cast(), len) };
        Some(())
    }

    /// 1, or 2 for stereo.
    fn channels(&self) -> usize {
        if self.stereo.is_null() { 1 } else { 2 }
    }

    /// Decodes the next frame from the bit buffer into `out` (interleaved if
    /// stereo): `Ok(true)` for a frame, `Ok(false)` at the packet's
    /// end-of-stream marker, `Err` for a corrupt stream.
    fn decode_frame(&mut self, out: &mut [i16]) -> Result<bool, ()> {
        assert!(out.len() >= self.frame_size * self.channels());
        // SAFETY: `out` holds a frame of every channel: libspeex writes one
        // mono frame, and the stereo step spreads it over both channels.
        unsafe {
            match ffi::speex_decode_int(self.state, &raw mut *self.bits, out.as_mut_ptr()) {
                -1 => return Ok(false),
                -2 => return Err(()),
                _ => {}
            }
            if ffi::speex_bits_remaining(&raw mut *self.bits) < 0 {
                return Err(());
            }
            if !self.stereo.is_null() {
                ffi::speex_decode_stereo_int(
                    out.as_mut_ptr(),
                    self.frame_size as c_int,
                    self.stereo,
                );
            }
        }
        Ok(true)
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        // SAFETY: all were initialised in `new` and are freed only here.
        unsafe {
            ffi::speex_bits_destroy(&raw mut *self.bits);
            ffi::speex_decoder_destroy(self.state);
            if !self.stereo.is_null() {
                ffi::speex_stereo_state_destroy(self.stereo);
            }
        }
    }
}

/// Decodes a whole stream; see [`crate::decode`].
pub(crate) fn decode(bytes: &[u8]) -> Option<Wav> {
    if bytes.len() > MAX_INPUT_BYTES || !bytes.starts_with(b"OggS") {
        return None;
    }
    let mut reader = PacketReader::new(Cursor::new(bytes));

    // speexdec's state, under its names.
    let mut serial = None;
    let mut decoder: Option<Decoder> = None;
    let mut header: Option<Header> = None;
    let mut nframes = 1usize;
    let mut packet_count = 0i64;
    let mut last_granule = 0i64;
    let mut samples = Vec::new();
    // Interleaved samples in MAX_SECONDS, once the header is read.
    let mut max_samples = 0;
    let mut page = Vec::new();
    // Only a stream that reaches its end-of-stream packet is decoded: one
    // that stops short, even at a page boundary, is refused.
    let mut eos = false;

    while !eos {
        // Gather the packets of the Speex stream that end on one page.
        page.clear();
        loop {
            let packet = match reader.read_packet() {
                Ok(Some(packet)) => packet,
                Ok(None) | Err(_) => return None,
            };
            if serial.is_none() && packet.data.starts_with(b"Speex") {
                serial = Some(packet.stream_serial());
            }
            if serial != Some(packet.stream_serial()) {
                continue;
            }
            let last_in_page = packet.last_in_page();
            page.push(packet);
            if last_in_page {
                break;
            }
        }
        let last = page.last().expect("a page ends with its last packet");

        let page_granule = last.absgp_page() as i64;
        let page_nb_packets = page.len() as i64;
        // Granule positions come from the file, so this arithmetic is
        // checked: a stream whose positions overflow it is refused.
        let skip_samples = match &decoder {
            Some(decoder) if page_granule > 0 => {
                let frame_size = decoder.frame_size as i64;
                let page_samples = page_nb_packets * frame_size * nframes as i64;
                let skip = page_samples.checked_sub(page_granule.checked_sub(last_granule)?)?;
                if last.last_in_stream() {
                    skip.checked_neg()?
                } else {
                    skip
                }
            }
            _ => 0,
        };
        last_granule = page_granule;

        let mut packet_no = 0i64;
        for packet in &page {
            if packet_count == 0 {
                let parsed = Header::parse(&packet.data)?;
                decoder = Some(Decoder::new(&parsed)?);
                nframes = parsed.frames_per_packet as usize;
                max_samples = parsed.rate as usize * parsed.channels as usize * MAX_SECONDS;
                header = Some(parsed);
            } else if packet_count <= 1 + i64::from(header.as_ref()?.extra_headers) {
                // The comment packet and any extra headers.
            } else {
                packet_no += 1;
                let decoder = decoder.as_mut()?;
                let frame_size = decoder.frame_size;
                let lookahead = decoder.lookahead;
                let channels = decoder.channels();
                let mut frame = vec![0i16; frame_size * channels];
                decoder.read_packet(&packet.data)?;
                for j in 0..nframes {
                    match decoder.decode_frame(&mut frame) {
                        Ok(true) => {}
                        Ok(false) => break,
                        Err(()) => return None,
                    }
                    let mut frame_offset = 0i64;
                    let mut new_frame_size = frame_size as i64;
                    if packet_no == 1 && j == 0 && skip_samples > 0 {
                        frame_offset = skip_samples.checked_add(lookahead)?;
                        new_frame_size -= frame_offset;
                    }
                    if packet_no == page_nb_packets && skip_samples < 0 {
                        // `skip_samples` is negative here, so the sum can't
                        // overflow; the difference saturates.
                        let packet_length =
                            (nframes * frame_size) as i64 + skip_samples + lookahead;
                        new_frame_size = packet_length
                            .saturating_sub((j * frame_size) as i64)
                            .clamp(0, frame_size as i64);
                    }
                    if new_frame_size > 0 {
                        let start = usize::try_from(frame_offset).ok()?.checked_mul(channels)?;
                        let end = start.checked_add(new_frame_size as usize * channels)?;
                        samples.extend_from_slice(frame.get(start..end)?);
                        if samples.len() > max_samples {
                            return None;
                        }
                    }
                }
            }
            packet_count += 1;
            if packet.last_in_stream() {
                eos = true;
            }
        }
    }

    let header = header?;
    Some(Wav {
        sample_rate: u32::try_from(header.rate).ok()?,
        channels: decoder?.channels() as u16,
        samples,
    })
}
