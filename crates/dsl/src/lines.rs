//! Lines of a DSL file with the byte offset each starts at.

use std::io::{self, BufRead};

/// One line: where it starts in the file, and its text without the line
/// ending.
#[derive(Debug)]
pub(crate) struct Line {
    pub offset: u64,
    pub text: String,
}

/// Reads UTF-16LE lines from `reader`, which is positioned at byte
/// `offset` of the file (the start of a line).
pub(crate) struct Lines<R> {
    reader: R,
    offset: u64,
    bytes: Vec<u8>,
}

impl<R: BufRead> Lines<R> {
    pub fn new(reader: R, offset: u64) -> Self {
        Self { reader, offset, bytes: Vec::new() }
    }

    /// The next line, or `None` at the end of the file.
    pub fn next_line(&mut self) -> io::Result<Option<Line>> {
        self.bytes.clear();
        let offset = self.offset;
        loop {
            if self.reader.read_until(0x0A, &mut self.bytes)? == 0 {
                break;
            }
            // A 0x0A is a line feed only as the low byte of a code unit
            // (at an even position) whose high byte is 0x00.
            if self.bytes.len() % 2 == 1 {
                let mut high = [0u8; 1];
                if self.reader.read(&mut high)? == 0 {
                    break;
                }
                self.bytes.push(high[0]);
                if high[0] == 0 {
                    break;
                }
            }
        }
        if self.bytes.is_empty() {
            return Ok(None);
        }
        self.offset += self.bytes.len() as u64;
        let units: Vec<u16> = self
            .bytes
            .chunks(2)
            .map(|pair| u16::from_le_bytes([pair[0], *pair.get(1).unwrap_or(&0)]))
            .collect();
        let mut text = String::from_utf16_lossy(&units);
        while text.ends_with(['\n', '\r']) {
            text.pop();
        }
        Ok(Some(Line { offset, text }))
    }
}

