//! Hand-written declarations for the parts of the vendored libspeex this
//! crate calls (vendor/include/speex/*.h). Struct layouts mirror the C
//! headers; `SpeexMode` is declared only up to the fields read here.

use std::ffi::{c_char, c_int, c_void};

pub const SPEEX_SET_ENH: c_int = 0;
pub const SPEEX_GET_FRAME_SIZE: c_int = 3;
pub const SPEEX_SET_HANDLER: c_int = 20;
pub const SPEEX_SET_SAMPLING_RATE: c_int = 24;
pub const SPEEX_GET_LOOKAHEAD: c_int = 39;
pub const SPEEX_INBAND_STEREO: c_int = 9;
#[cfg(feature = "encode")]
pub const SPEEX_SET_QUALITY: c_int = 4;
#[cfg(feature = "encode")]
pub const SPEEX_SET_VBR: c_int = 12;

/// The number of modes: narrowband, wideband, ultra-wideband.
pub const SPEEX_NB_MODES: c_int = 3;

#[repr(C)]
pub struct SpeexMode {
    pub mode: *const c_void,
    pub query: *const c_void,
    pub mode_name: *const c_char,
    pub mode_id: c_int,
    pub bitstream_version: c_int,
    // The function pointers that follow are not read.
}

#[repr(C)]
pub struct SpeexBits {
    chars: *mut c_char,
    nb_bits: c_int,
    char_ptr: c_int,
    bit_ptr: c_int,
    owner: c_int,
    overflow: c_int,
    buf_size: c_int,
    reserved1: c_int,
    reserved2: *mut c_void,
}

impl SpeexBits {
    pub const fn zeroed() -> Self {
        Self {
            chars: std::ptr::null_mut(),
            nb_bits: 0,
            char_ptr: 0,
            bit_ptr: 0,
            owner: 0,
            overflow: 0,
            buf_size: 0,
            reserved1: 0,
            reserved2: std::ptr::null_mut(),
        }
    }
}

pub type SpeexCallbackFunc =
    unsafe extern "C" fn(bits: *mut SpeexBits, state: *mut c_void, data: *mut c_void) -> c_int;

#[repr(C)]
pub struct SpeexCallback {
    pub callback_id: c_int,
    pub func: SpeexCallbackFunc,
    pub data: *mut c_void,
    pub reserved1: *mut c_void,
    pub reserved2: c_int,
}

/// Opaque: created and freed by libspeex.
#[repr(C)]
pub struct SpeexStereoState {
    _private: [u8; 0],
}

#[cfg(feature = "encode")]
#[repr(C)]
pub struct SpeexHeader {
    pub speex_string: [c_char; 8],
    pub speex_version: [c_char; 20],
    pub speex_version_id: i32,
    pub header_size: i32,
    pub rate: i32,
    pub mode: i32,
    pub mode_bitstream_version: i32,
    pub nb_channels: i32,
    pub bitrate: i32,
    pub frame_size: i32,
    pub vbr: i32,
    pub frames_per_packet: i32,
    pub extra_headers: i32,
    pub reserved1: i32,
    pub reserved2: i32,
}

unsafe extern "C" {
    pub fn speex_lib_get_mode(mode: c_int) -> *const SpeexMode;

    pub fn speex_decoder_init(mode: *const SpeexMode) -> *mut c_void;
    pub fn speex_decoder_destroy(state: *mut c_void);
    pub fn speex_decoder_ctl(state: *mut c_void, request: c_int, ptr: *mut c_void) -> c_int;
    pub fn speex_decode_int(state: *mut c_void, bits: *mut SpeexBits, out: *mut i16) -> c_int;

    pub fn speex_bits_init(bits: *mut SpeexBits);
    pub fn speex_bits_destroy(bits: *mut SpeexBits);
    pub fn speex_bits_read_from(bits: *mut SpeexBits, bytes: *const c_char, len: c_int);
    pub fn speex_bits_remaining(bits: *mut SpeexBits) -> c_int;

    pub fn speex_stereo_state_init() -> *mut SpeexStereoState;
    pub fn speex_stereo_state_destroy(stereo: *mut SpeexStereoState);
    pub fn speex_decode_stereo_int(
        data: *mut i16,
        frame_size: c_int,
        stereo: *mut SpeexStereoState,
    );
    pub fn speex_std_stereo_request_handler(
        bits: *mut SpeexBits,
        state: *mut c_void,
        data: *mut c_void,
    ) -> c_int;
}

#[cfg(feature = "encode")]
unsafe extern "C" {
    pub fn speex_encoder_init(mode: *const SpeexMode) -> *mut c_void;
    pub fn speex_encoder_destroy(state: *mut c_void);
    pub fn speex_encoder_ctl(state: *mut c_void, request: c_int, ptr: *mut c_void) -> c_int;
    pub fn speex_encode_int(state: *mut c_void, input: *mut i16, bits: *mut SpeexBits) -> c_int;
    pub fn speex_encode_stereo_int(data: *mut i16, frame_size: c_int, bits: *mut SpeexBits);

    pub fn speex_bits_reset(bits: *mut SpeexBits);
    pub fn speex_bits_insert_terminator(bits: *mut SpeexBits);
    pub fn speex_bits_write(bits: *mut SpeexBits, bytes: *mut c_char, max_len: c_int) -> c_int;

    pub fn speex_init_header(
        header: *mut SpeexHeader,
        rate: c_int,
        nb_channels: c_int,
        mode: *const SpeexMode,
    );
    pub fn speex_header_to_packet(header: *mut SpeexHeader, size: *mut c_int) -> *mut c_char;
    pub fn speex_header_free(ptr: *mut c_void);
}
