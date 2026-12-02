//! Which text encoding a DSL file (or its annotation) is in.

use encoding_rs::{Encoding, UTF_8, UTF_16BE, UTF_16LE, WINDOWS_1251};

/// A text encoding, and how lines end in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TextEncoding(&'static Encoding);

impl TextEncoding {
    /// Its name, e.g. `"UTF-16LE"` or `"windows-1251"`.
    pub fn name(self) -> &'static str {
        self.0.name()
    }

    /// Bytes per code unit: 2 for UTF-16, 1 otherwise. Lines start at a
    /// multiple of it.
    pub fn unit(self) -> usize {
        if self.is_utf16() { 2 } else { 1 }
    }

    /// The bytes of a line feed.
    pub fn line_feed(self) -> &'static [u8] {
        match self.0 {
            e if e == UTF_16LE => &[0x0A, 0x00],
            e if e == UTF_16BE => &[0x00, 0x0A],
            _ => b"\n",
        }
    }

    fn is_utf16(self) -> bool {
        self.0 == UTF_16LE || self.0 == UTF_16BE
    }

    /// `bytes` (without a byte-order mark) as text. Undecodable bytes
    /// become U+FFFD.
    pub fn decode(self, bytes: &[u8]) -> String {
        self.0.decode_without_bom_handling(bytes).0.into_owned()
    }
}

/// The encoding of a file that starts with `sample`, and the length of its
/// byte-order mark (0 if none).
///
/// In order: the byte-order mark; a `#SOURCE_CODE…` or `#CODEPAGE` header
/// line; UTF-16 if zero bytes show it; UTF-8 if the sample decodes as it;
/// and Windows-1251, the usual legacy encoding of DSL files, as the last
/// resort.
pub(crate) fn detect(sample: &[u8]) -> (TextEncoding, u64) {
    if let Some((encoding, bom)) = Encoding::for_bom(sample) {
        return (TextEncoding(encoding), bom as u64);
    }
    if let Some(encoding) = declared(sample) {
        return (TextEncoding(encoding), 0);
    }
    if let Some(encoding) = utf16_by_zeros(sample) {
        return (TextEncoding(encoding), 0);
    }
    match std::str::from_utf8(sample) {
        // A sample may end inside a character.
        Ok(_) => (TextEncoding(UTF_8), 0),
        Err(e) if e.error_len().is_none() => (TextEncoding(UTF_8), 0),
        Err(_) => (TextEncoding(WINDOWS_1251), 0),
    }
}

/// The single-byte or UTF-8 encoding an 8-bit file's header declares.
fn declared(sample: &[u8]) -> Option<&'static Encoding> {
    for line in sample.split(|&b| b == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        let Some(directive) = line.strip_prefix(b"#") else {
            // The header is over at the first line that isn't one.
            if line.iter().all(u8::is_ascii_whitespace) {
                continue;
            }
            return None;
        };
        let directive = String::from_utf8_lossy(directive);
        let (key, value) = directive.split_once(char::is_whitespace).unwrap_or((&directive, ""));
        let key = key.to_ascii_uppercase();
        if key.starts_with("SOURCE_CODE") || key == "CODEPAGE" {
            return encoding_named(value.trim().trim_matches('"'));
        }
    }
    None
}

/// The encoding for a codepage name as DSL headers write it: Lingvo's names
/// (`Latin`, `Cyrillic`, …), a Windows codepage number, or a standard label.
/// UTF-16 is never declared this way: a header readable byte by byte isn't
/// UTF-16.
fn encoding_named(name: &str) -> Option<&'static Encoding> {
    let label = match name.to_ascii_lowercase().replace([' ', '_', '-'], "").as_str() {
        "latin" | "westerneuropean" => "windows-1252".to_owned(),
        "cyrillic" => "windows-1251".to_owned(),
        "easterneuropean" | "centraleuropean" => "windows-1250".to_owned(),
        "greek" => "windows-1253".to_owned(),
        "turkish" => "windows-1254".to_owned(),
        "hebrew" => "windows-1255".to_owned(),
        "arabic" => "windows-1256".to_owned(),
        "baltic" => "windows-1257".to_owned(),
        "vietnamese" => "windows-1258".to_owned(),
        number if number.parse::<u16>().is_ok() => format!("windows-{number}"),
        _ => name.to_owned(),
    };
    Encoding::for_label(label.as_bytes()).filter(|&e| e != UTF_16LE && e != UTF_16BE)
}

/// UTF-16LE or BE without a byte-order mark, told by where its zero bytes
/// fall: the high byte of every ASCII character (tags, indentation, line
/// ends) is zero. 8-bit text has no zero bytes.
fn utf16_by_zeros(sample: &[u8]) -> Option<&'static Encoding> {
    let zeros_at = |parity: usize| sample.iter().skip(parity).step_by(2).filter(|&&b| b == 0).count();
    let (even, odd) = (zeros_at(0), zeros_at(1));
    let units = sample.len() / 2;
    if units == 0 || (even + odd) * 20 < units {
        return None;
    }
    Some(if odd >= even { UTF_16LE } else { UTF_16BE })
}
