//! The `.syn` file: one record per synonym, each a NUL-terminated word,
//! then the number of the `.idx` record it stands for (counted from 0 in
//! file order), big-endian.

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
    /// file ends them. The iterator doesn't borrow `index`.
    pub fn into_entries(self, index: &Index) -> impl Iterator<Item = IndexEntry> + use<> {
        let places: Vec<(u64, u32)> = index.entries().map(|entry| (entry.offset, entry.size)).collect();
        let mut at = 0;
        std::iter::from_fn(move || record(&self.bytes, &mut at)).filter_map(move |(word, number)| {
            let &(offset, size) = places.get(usize::try_from(number).ok()?)?;
            Some(IndexEntry { word, offset, size })
        })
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
