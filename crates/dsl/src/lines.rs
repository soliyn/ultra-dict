//! Lines of a DSL file with the byte offset each starts at.

use std::io::{self, BufRead};

use crate::encoding::TextEncoding;

/// One line: where it starts in the file, and its text without the line
/// ending.
#[derive(Debug)]
pub(crate) struct Line {
    pub offset: u64,
    pub text: String,
}

/// Reads lines in `encoding` from `reader`, which is positioned at byte
/// `offset` of the file (the start of a line).
pub(crate) struct Lines<R> {
    reader: R,
    encoding: TextEncoding,
    offset: u64,
    bytes: Vec<u8>,
}

impl<R: BufRead> Lines<R> {
    pub fn new(reader: R, encoding: TextEncoding, offset: u64) -> Self {
        Self { reader, encoding, offset, bytes: Vec::new() }
    }

    /// The next line, or `None` at the end of the file.
    pub fn next_line(&mut self) -> io::Result<Option<Line>> {
        self.bytes.clear();
        let offset = self.offset;
        let unit = self.encoding.unit();
        let line_feed = self.encoding.line_feed();
        loop {
            if self.reader.read_until(0x0A, &mut self.bytes)? == 0 {
                break;
            }
            // In UTF-16 a 0x0A byte ends the line only as part of a whole
            // line-feed code unit, not inside another character.
            while !self.bytes.len().is_multiple_of(unit) {
                let mut byte = [0u8; 1];
                if self.reader.read(&mut byte)? == 0 {
                    break;
                }
                self.bytes.push(byte[0]);
            }
            if self.bytes.ends_with(line_feed) || !self.bytes.len().is_multiple_of(unit) {
                break;
            }
        }
        if self.bytes.is_empty() {
            return Ok(None);
        }
        self.offset += self.bytes.len() as u64;
        let mut text = self.encoding.decode(&self.bytes);
        while text.ends_with(['\n', '\r']) {
            text.pop();
        }
        Ok(Some(Line { offset, text }))
    }
}
