//! The `.syn` file: one record per synonym, each a NUL-terminated word,
//! then the number of the `.idx` record it stands for (counted from 0 in
//! file order), big-endian.

use crate::media::Place;
use crate::{Index, IndexEntry};

/// A whole `.syn` file, read into memory.
#[derive(Debug, Clone)]
pub struct Synonyms {
    bytes: Vec<u8>,
}

impl Synonyms {
    /// The synonyms in `bytes`, a `.syn` file.
    pub fn new(bytes: Vec<u8>) -> Self {
        Self { bytes }
    }

    /// Every synonym in file order, as an entry with its own word and the
    /// article of the `index` record it names. A synonym naming a record
    /// outside `index` is dropped, and a record cut short by the end of the
    /// file ends them ([`SynEntries::cut_short`]). The iterator doesn't
    /// borrow `index`.
    pub fn into_entries(self, index: &Index) -> SynEntries {
        let places = index.entries().map(|entry| Place { offset: entry.offset, size: entry.size }).collect();
        SynEntries { bytes: self.bytes, at: 0, places }
    }
}

/// The synonyms of a [`Synonyms`], in file order.
#[derive(Debug, Clone)]
pub struct SynEntries {
    bytes: Vec<u8>,
    /// Where the next record starts.
    at: usize,
    /// Where each `.idx` record's article is, by record number.
    places: Vec<Place>,
}

impl SynEntries {
    /// Whether the records ended at a record cut short by the end of the
    /// file, rather than at the end of the file. Meaningful once
    /// [`Iterator::next`] has returned `None`.
    pub fn cut_short(&self) -> bool {
        self.at < self.bytes.len()
    }
}

impl Iterator for SynEntries {
    type Item = IndexEntry;

    fn next(&mut self) -> Option<IndexEntry> {
        loop {
            let (word, number) = record(&self.bytes, &mut self.at)?;
            if let Some(place) = usize::try_from(number).ok().and_then(|number| self.places.get(number)) {
                return Some(IndexEntry { word, offset: place.offset, size: place.size });
            }
        }
    }
}

/// The word and record number at `*at` in `bytes`, moving `*at` past them,
/// if the record is whole.
fn record(bytes: &[u8], at: &mut usize) -> Option<(String, u32)> {
    let rest = &bytes[*at..];
    let nul = rest.iter().position(|&b| b == 0)?;
    let number = rest.get(nul + 1..nul + 5)?;
    *at += nul + 5;
    Some((String::from_utf8_lossy(&rest[..nul]).into_owned(), u32::from_be_bytes(number.try_into().unwrap())))
}
