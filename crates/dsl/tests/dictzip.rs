//! Reading `.dsl.dz` files: dictzip with a chunk table, and plain gzip.
//!
//! The fixtures are the app's (`src-tauri/tests/fixtures`, written by
//! `tools/make-fixtures`): `dsl-dz/basic.dsl.dz` has 64-byte chunks, so most
//! cards cross a chunk boundary.

use std::path::{Path, PathBuf};

use dsl::Dictionary;

fn fixture(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../src-tauri/tests/fixtures").join(rel)
}

/// Every card's HTML, by headword, in file order.
fn cards(dict: &Dictionary) -> Vec<(String, String)> {
    dict.headwords()
        .unwrap()
        .map(|h| {
            let h = h.unwrap();
            (h.text, dict.card_html(h.card_offset).unwrap())
        })
        .collect()
}

#[test]
fn cards_across_chunk_boundaries_read_as_in_the_plain_file() {
    let plain = Dictionary::open(&fixture("dsl/basic.dsl")).unwrap();
    let expected = cards(&plain);
    assert_eq!(expected.len(), 6);
    for file in ["dsl-dz/basic.dsl.dz", "dsl-dz/no-index.dsl.dz"] {
        let dict = Dictionary::open(&fixture(file)).unwrap();
        assert!(dict.is_compressed(), "{file}");
        assert_eq!(dict.header(), plain.header(), "{file}");
        assert_eq!(cards(&dict), expected, "{file}");
    }
}

#[test]
fn cards_read_in_any_order() {
    let plain = Dictionary::open(&fixture("dsl/basic.dsl")).unwrap();
    let dict = Dictionary::open(&fixture("dsl-dz/basic.dsl.dz")).unwrap();
    let offsets: Vec<u64> = plain.headwords().unwrap().map(|h| h.unwrap().card_offset).collect();
    for &offset in offsets.iter().rev().chain(&offsets) {
        assert_eq!(dict.card_html(offset).unwrap(), plain.card_html(offset).unwrap(), "{offset}");
    }
}

#[test]
fn an_offset_past_the_end_is_no_card() {
    let dict = Dictionary::open(&fixture("dsl-dz/basic.dsl.dz")).unwrap();
    assert!(matches!(dict.card_html(1 << 40), Err(dsl::Error::NoSuchCard(_))));
}
