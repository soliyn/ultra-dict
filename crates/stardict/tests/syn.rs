//! Reading a `.syn` file: a NUL-terminated word, then the number of the
//! `.idx` record it stands for (counted from 0 in file order), big-endian.

use stardict::{Index, IndexEntry, Synonyms};

fn idx_record(word: &str, offset: u32, size: u32) -> Vec<u8> {
    let mut out = word.as_bytes().to_vec();
    out.push(0);
    out.extend(offset.to_be_bytes());
    out.extend(size.to_be_bytes());
    out
}

fn syn_record(word: &[u8], index: u32) -> Vec<u8> {
    let mut out = word.to_vec();
    out.push(0);
    out.extend(index.to_be_bytes());
    out
}

fn index() -> Index {
    Index::new([idx_record("apple", 0, 12), idx_record("cat", 12, 5)].concat())
}

fn entry(word: &str, offset: u64, size: u32) -> IndexEntry {
    IndexEntry { word: word.to_owned(), offset, size }
}

#[test]
fn each_synonym_takes_the_place_of_the_record_it_names() {
    let synonyms = Synonyms::new([syn_record(b"apples", 0), syn_record("кіт".as_bytes(), 1), syn_record(b"pomme", 0)].concat());
    assert_eq!(
        synonyms.into_entries(&index()).collect::<Vec<_>>(),
        [entry("apples", 0, 12), entry("кіт", 12, 5), entry("pomme", 0, 12)]
    );
}

#[test]
fn a_synonym_naming_a_record_outside_the_index_is_dropped() {
    let synonyms = Synonyms::new([syn_record(b"ghost", 2), syn_record(b"cats", 1), syn_record(b"far", u32::MAX)].concat());
    assert_eq!(synonyms.into_entries(&index()).collect::<Vec<_>>(), [entry("cats", 12, 5)]);
}

#[test]
fn a_truncated_file_keeps_the_records_before_the_cut() {
    let mut bytes = [syn_record(b"apples", 0), syn_record(b"cats", 1)].concat();
    bytes.truncate(bytes.len() - 2);
    assert_eq!(Synonyms::new(bytes).into_entries(&index()).collect::<Vec<_>>(), [entry("apples", 0, 12)]);
    let unterminated = [syn_record(b"apples", 0), b"cats".to_vec()].concat();
    assert_eq!(Synonyms::new(unterminated).into_entries(&index()).collect::<Vec<_>>(), [entry("apples", 0, 12)]);
}

#[test]
fn invalid_utf_8_in_a_synonym_becomes_a_replacement_character() {
    let synonyms = Synonyms::new(syn_record(b"caf\xE9", 1));
    assert_eq!(synonyms.into_entries(&index()).collect::<Vec<_>>(), [entry("caf\u{FFFD}", 12, 5)]);
}

#[test]
fn an_empty_file_has_no_synonyms() {
    assert_eq!(Synonyms::new(Vec::new()).into_entries(&index()).count(), 0);
}

#[test]
fn a_record_cut_short_is_reported_once_the_synonyms_end() {
    let mut bytes = [syn_record(b"apples", 0), syn_record(b"cats", 1)].concat();
    bytes.truncate(bytes.len() - 2);
    let mut entries = Synonyms::new(bytes).into_entries(&index());
    assert_eq!(entries.by_ref().count(), 1);
    assert!(entries.cut_short());
}

#[test]
fn whole_synonyms_are_not_cut_short_even_when_some_are_dropped() {
    let mut entries = Synonyms::new([syn_record(b"ghost", 2), syn_record(b"cats", 1)].concat()).into_entries(&index());
    assert_eq!(entries.by_ref().count(), 1);
    assert!(!entries.cut_short());
}
