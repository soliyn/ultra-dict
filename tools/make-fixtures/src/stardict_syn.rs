//! The StarDict dictionary with synonyms (`docs/spec-v2.md`, "StarDict
//! dictionaries", "Synonyms"): `plain` with a `.syn` file of NUL-terminated
//! words, each followed by the number of the `.idx` record it stands for
//! (counted from 0, big-endian), and its `synwordcount` in the `.ifo`.
//!
//! Its `.syn` ends with a record naming no `.idx` record and a record cut
//! short, which readers drop.

use std::collections::BTreeMap;
use std::path::Path;

use crate::stardict::{Written, plain};

/// The whole `.syn` records, in file order: a word and an `.idx` record's
/// number. `plain`'s `.idx` holds `apple`, `banana`, `pome` and `кот`.
const SYNONYMS: [(&str, u32); 4] = [("apples", 0), ("bananas", 1), ("котик", 3), ("pomes", 2)];
/// A record naming `.idx` record 4, which doesn't exist.
const OUT_OF_RANGE: (&str, u32) = ("ghost", 4);
/// The start of a record the file ends in: its word and two of its four
/// number bytes.
const CUT_SHORT: &[u8] = b"cut\0\0\0";

fn record(word: &str, number: u32) -> Vec<u8> {
    let mut out = word.as_bytes().to_vec();
    out.push(0);
    out.extend(number.to_be_bytes());
    out
}

/// `synonyms.ifo`, `.idx`, `.dict` and `.syn`, in that order.
fn written() -> [Vec<u8>; 4] {
    let Written { mut ifo, idx, dict } = plain().write();
    let mut syn: Vec<u8> = SYNONYMS.iter().chain([&OUT_OF_RANGE]).flat_map(|&(word, number)| record(word, number)).collect();
    syn.extend(CUT_SHORT);
    ifo.extend(format!("synwordcount={}\n", SYNONYMS.len() + 2).as_bytes());
    [ifo, idx, dict, syn]
}

fn insert(files: &mut BTreeMap<&'static str, Vec<u8>>, names: [&'static str; 4]) {
    files.extend(names.into_iter().zip(written()));
}

/// The fixtures, by file name, for the `stardict` crate's tests.
pub fn files() -> BTreeMap<&'static str, Vec<u8>> {
    let mut files = BTreeMap::new();
    insert(&mut files, ["synonyms.ifo", "synonyms.idx", "synonyms.dict", "synonyms.syn"]);
    files
}

/// The fixtures under `stardict/`, for the app's tests.
pub fn dictionary_files() -> BTreeMap<&'static str, Vec<u8>> {
    let mut files = BTreeMap::new();
    insert(
        &mut files,
        [
            "stardict/synonyms/synonyms.ifo",
            "stardict/synonyms/synonyms.idx",
            "stardict/synonyms/synonyms.dict",
            "stardict/synonyms/synonyms.syn",
        ],
    );
    files
}

/// Reads `ifo`'s synonyms back through the `stardict` crate: each whole
/// one with its target's article, the others dropped.
fn verify_one(ifo: &Path) {
    let name = ifo.display();
    let opened = stardict::Dictionary::open(ifo).unwrap_or_else(|e| panic!("{name}: {e}"));
    let index = opened.index().unwrap_or_else(|e| panic!("{name}: {e}"));
    let targets: Vec<(u64, u32)> = index.entries().map(|e| (e.offset, e.size)).collect();
    let synonyms = opened.synonyms().unwrap_or_else(|e| panic!("{name}: {e}")).unwrap_or_else(|| panic!("{name}: no .syn"));
    let read: Vec<(String, u64, u32)> = synonyms.into_entries(&index).map(|e| (e.word, e.offset, e.size)).collect();
    let expected: Vec<(String, u64, u32)> = SYNONYMS
        .iter()
        .map(|&(word, number)| {
            let (offset, size) = targets[number as usize];
            (word.to_owned(), offset, size)
        })
        .collect();
    assert_eq!(read, expected, "{name}");
}

/// Reads the app's fixture in `dir` (`src-tauri/tests/fixtures`) back.
pub fn verify_dictionaries(dir: &Path) {
    verify_one(&dir.join("stardict/synonyms/synonyms.ifo"));
}

/// Reads the crate's fixture in `dir` back.
pub fn verify(dir: &Path) {
    verify_one(&dir.join("synonyms.ifo"));
}
