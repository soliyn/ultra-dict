//! The `.idx` file: one record per headword, each a NUL-terminated word,
//! then its article's offset and size in the `.dict` file, big-endian.

use crate::media::Place;

/// A whole `.idx` file, read into memory.
#[derive(Debug, Clone)]
pub struct Index {
    bytes: Vec<u8>,
    /// The width of a record's offset, in bytes.
    offset_len: usize,
}

/// One `.idx` record: a headword and where its article is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexEntry {
    /// The headword, invalid UTF-8 as U+FFFD.
    pub word: String,
    /// Where the article starts in the `.dict` file.
    pub offset: u64,
    /// The article's length in bytes.
    pub size: u32,
}

impl IndexEntry {
    /// Where its article is.
    pub(crate) fn place(&self) -> Place {
        Place { offset: self.offset, size: self.size }
    }
}

impl Index {
    /// The index in `bytes`, a `.idx` file with 32-bit offsets.
    pub fn new(bytes: Vec<u8>) -> Self {
        Self { bytes, offset_len: 4 }
    }

    /// The index in `bytes`, a `.idx` file with 64-bit offsets (version
    /// 3.0.0 with `idxoffsetbits=64`).
    pub fn with_64_bit_offsets(bytes: Vec<u8>) -> Self {
        Self { bytes, offset_len: 8 }
    }

    /// Every record, in file order. A record cut short by the end of the
    /// file ends them.
    pub fn entries(&self) -> impl Iterator<Item = IndexEntry> + '_ {
        let mut at = 0;
        std::iter::from_fn(move || record(&self.bytes, &mut at, self.offset_len))
    }

    /// [`Index::entries`], owning the index.
    pub fn into_entries(self) -> IntoEntries {
        IntoEntries { index: self, at: 0 }
    }
}

/// The records of an owned [`Index`], in file order.
#[derive(Debug, Clone)]
pub struct IntoEntries {
    index: Index,
    /// Where the next record starts.
    at: usize,
}

impl IntoEntries {
    /// Whether the records ended at a record cut short by the end of the
    /// file, rather than at the end of the file. Meaningful once
    /// [`Iterator::next`] has returned `None`.
    pub fn cut_short(&self) -> bool {
        self.at < self.index.bytes.len()
    }
}

impl Iterator for IntoEntries {
    type Item = IndexEntry;

    fn next(&mut self) -> Option<IndexEntry> {
        record(&self.index.bytes, &mut self.at, self.index.offset_len)
    }
}

/// The record at `*at` in `bytes`, moving `*at` past it, if it is whole.
fn record(bytes: &[u8], at: &mut usize, offset_len: usize) -> Option<IndexEntry> {
    let rest = &bytes[*at..];
    let nul = rest.iter().position(|&b| b == 0)?;
    let numbers = rest.get(nul + 1..nul + 1 + offset_len + 4)?;
    let (offset, size) = numbers.split_at(offset_len);
    *at += nul + 1 + numbers.len();
    Some(IndexEntry {
        word: String::from_utf8_lossy(&rest[..nul]).into_owned(),
        offset: offset.iter().fold(0, |n, &b| (n << 8) | u64::from(b)),
        size: u32::from_be_bytes(size.try_into().unwrap()),
    })
}
