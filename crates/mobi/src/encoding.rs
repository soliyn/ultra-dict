//! The text encodings a Kindle book declares: UTF-8 (65001) and
//! Windows-1252 (1252).

/// Text encoding 65001.
pub(crate) const UTF8: u32 = 65001;
/// Text encoding 1252.
pub(crate) const CP1252: u32 = 1252;

/// `bytes` decoded as `encoding` (UTF-8 unless it is 1252), invalid bytes
/// replaced.
pub(crate) fn decode(encoding: u32, bytes: &[u8]) -> String {
    if encoding == CP1252 {
        bytes.iter().map(|&b| cp1252(b)).collect()
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    }
}

/// Windows-1252 byte `b` as a character, as the WHATWG Encoding Standard
/// maps it: 0x80 to 0x9F through its table (the five bytes it leaves
/// unassigned as the C1 controls), every other byte as Latin-1.
fn cp1252(b: u8) -> char {
    const HIGH: [char; 32] = [
        '\u{20AC}', '\u{81}', '\u{201A}', '\u{192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}', '\u{2C6}',
        '\u{2030}', '\u{160}', '\u{2039}', '\u{152}', '\u{8D}', '\u{17D}', '\u{8F}', '\u{90}', '\u{2018}', '\u{2019}',
        '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}', '\u{2DC}', '\u{2122}', '\u{161}', '\u{203A}',
        '\u{153}', '\u{9D}', '\u{17E}', '\u{178}',
    ];
    match b {
        0x80..=0x9F => HIGH[usize::from(b - 0x80)],
        _ => char::from(b),
    }
}
