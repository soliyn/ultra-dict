//! What a dictionary's `#` header lines declare.
//!
//! The fixtures are the app's (`src-tauri/tests/fixtures`, written by
//! `tools/make-fixtures`).

use std::path::{Path, PathBuf};

use dsl::Dictionary;

fn fixture(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../src-tauri/tests/fixtures").join(rel)
}

#[test]
fn the_sound_dictionary_header_names_the_sound_archive() {
    let named = Dictionary::open(&fixture("dsl-sounds/named.dsl")).unwrap();
    assert_eq!(named.header().sound_dictionary.as_deref(), Some("Other"), "without its quotes");
    let unnamed = Dictionary::open(&fixture("dsl-sounds/sounds.dsl")).unwrap();
    assert_eq!(unnamed.header().sound_dictionary, None);
}
