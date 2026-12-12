//! Reading a `.idx` file: a NUL-terminated word, then its article's offset
//! and size in the `.dict` file, big-endian.

use stardict::{Index, IndexEntry};

fn record(word: &[u8], offset: u32, size: u32) -> Vec<u8> {
    let mut out = word.to_vec();
    out.push(0);
    out.extend(offset.to_be_bytes());
    out.extend(size.to_be_bytes());
    out
}

fn entry(word: &str, offset: u64, size: u32) -> IndexEntry {
    IndexEntry { word: word.to_owned(), offset, size }
}

#[test]
fn records_are_read_in_file_order() {
    let bytes = [record(b"apple", 0, 12), record("кот".as_bytes(), 12, 0x0102_0304), record(b"pome", 0, 12)].concat();
    let index = Index::new(bytes);
    assert_eq!(
        index.entries().collect::<Vec<_>>(),
        [entry("apple", 0, 12), entry("кот", 12, 0x0102_0304), entry("pome", 0, 12)]
    );
}

#[test]
fn an_empty_index_has_no_records() {
    assert_eq!(Index::new(Vec::new()).entries().count(), 0);
}

#[test]
fn invalid_utf_8_in_a_word_becomes_a_replacement_character() {
    let index = Index::new(record(b"caf\xE9", 1, 2));
    assert_eq!(index.entries().collect::<Vec<_>>(), [entry("caf\u{FFFD}", 1, 2)]);
}

// --- 64-bit offsets (version 3.0.0, idxoffsetbits=64) ---------------------

fn record_64(word: &[u8], offset: u64, size: u32) -> Vec<u8> {
    let mut out = word.to_vec();
    out.push(0);
    out.extend(offset.to_be_bytes());
    out.extend(size.to_be_bytes());
    out
}

#[test]
fn an_index_with_64_bit_offsets_reads_them_whole() {
    let bytes = [record_64(b"far", 0x0000_0012_3456_789A, 7), record_64(b"near", 3, 9)].concat();
    let index = Index::with_64_bit_offsets(bytes);
    assert_eq!(index.entries().collect::<Vec<_>>(), [entry("far", 0x0000_0012_3456_789A, 7), entry("near", 3, 9)]);
}

#[test]
fn a_64_bit_record_cut_short_ends_the_list() {
    let mut bytes = [record_64(b"one", 1, 2), record_64(b"two", 3, 4)].concat();
    bytes.truncate(bytes.len() - 2);
    assert_eq!(Index::with_64_bit_offsets(bytes).entries().collect::<Vec<_>>(), [entry("one", 1, 2)]);
}

#[test]
fn a_record_cut_short_ends_the_records_and_is_reported() {
    let whole = [record(b"apple", 0, 12), record(b"pome", 0, 12)].concat();
    let mut entries = Index::new(whole[..whole.len() - 3].to_vec()).into_entries();
    assert_eq!(entries.by_ref().collect::<Vec<_>>(), [entry("apple", 0, 12)]);
    assert!(entries.cut_short());
}

#[test]
fn a_whole_index_is_not_cut_short() {
    let mut entries = Index::new(record(b"apple", 0, 12)).into_entries();
    assert_eq!(entries.by_ref().count(), 1);
    assert!(!entries.cut_short());
}
