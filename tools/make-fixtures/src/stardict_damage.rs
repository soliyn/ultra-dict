//! The StarDict fixtures for details and damaged files: `stardict/details/`,
//! `stardict.rs`'s `plain` declaring everything the details show, and
//! `stardict/damaged/`, one folder of dictionaries (each under its own base
//! name) that are damaged one way each, or not dictionaries at all. Each is
//! `plain`'s files, changed.

use std::collections::BTreeMap;
use std::path::Path;

use crate::stardict::{self, Dict, Written};

/// The `.ifo` lines `details.ifo` adds to `plain`'s.
const DETAILS_LINES: &str = "author=Jane Doe\n\
email=jane@example.com\n\
website=https://example.com/dictionary\n\
date=2024.05.17\n\
synwordcount=2\n\
description=A <b>test</b> dictionary.<br>Second line.\n";

/// `plain` with its `.idx` records `extra` appended, each a word and its
/// article's offset and size.
fn with_records(extra: &[(&str, u32, u32)]) -> Written {
    let mut written = stardict::plain().write();
    for &(word, offset, size) in extra {
        written.idx.extend(word.as_bytes());
        written.idx.push(0);
        written.idx.extend(offset.to_be_bytes());
        written.idx.extend(size.to_be_bytes());
    }
    written
}

/// `invalid-utf8`: an article and a headword with a Latin-1 `é` (0xE9),
/// which isn't UTF-8.
fn invalid_utf8() -> Written {
    let dict = Dict {
        bookname: Some("Invalid UTF-8"),
        same_type_sequence: Some("m"),
        articles: vec![b"caf\xE9 au lait".to_vec()],
        words: vec![("cafe", 0)],
    };
    let mut written = dict.write();
    // `cafe` becomes `caf\xE9`, the same length.
    let at = written.idx.iter().position(|&b| b == b'e').unwrap();
    written.idx[at] = 0xE9;
    written
}

/// Every file, by its path under `src-tauri/tests/fixtures`.
pub fn dictionary_files() -> BTreeMap<&'static str, Vec<u8>> {
    let mut files = BTreeMap::new();

    let mut details = stardict::plain().write();
    details.ifo.extend(DETAILS_LINES.as_bytes());
    files.insert("stardict/details/details.ifo", details.ifo);
    files.insert("stardict/details/details.idx", details.idx);
    files.insert("stardict/details/details.dict", details.dict);

    let plain = stardict::plain().write();
    files.insert("stardict/damaged/empty.ifo", Vec::new());
    files.insert("stardict/damaged/wrong-magic.ifo", b"StarDict's treedict ifo file\nversion=2.4.2\nbookname=Tree\n".to_vec());
    files.insert("stardict/damaged/no-idx.ifo", plain.ifo.clone());
    files.insert("stardict/damaged/no-idx.dict", plain.dict.clone());
    files.insert("stardict/damaged/no-dict.ifo", plain.ifo.clone());
    files.insert("stardict/damaged/no-dict.idx", plain.idx.clone());

    // The last record (`кот`) loses its size.
    files.insert("stardict/damaged/truncated.ifo", plain.ifo.clone());
    files.insert("stardict/damaged/truncated.idx", plain.idx[..plain.idx.len() - 4].to_vec());
    files.insert("stardict/damaged/truncated.dict", plain.dict.clone());

    let dict_len = plain.dict.len() as u32;
    let past_end = with_records(&[("ghost", dict_len - 4, 10)]);
    files.insert("stardict/damaged/out-of-range.ifo", past_end.ifo);
    files.insert("stardict/damaged/out-of-range.idx", past_end.idx);
    files.insert("stardict/damaged/out-of-range.dict", past_end.dict);

    // 16 MiB, one byte more than a locator holds.
    let oversized = with_records(&[("huge", 0, 1 << 24)]);
    files.insert("stardict/damaged/oversized.ifo", oversized.ifo);
    files.insert("stardict/damaged/oversized.idx", oversized.idx);
    files.insert("stardict/damaged/oversized.dict", oversized.dict);

    let invalid = invalid_utf8();
    files.insert("stardict/damaged/invalid-utf8.ifo", invalid.ifo);
    files.insert("stardict/damaged/invalid-utf8.idx", invalid.idx);
    files.insert("stardict/damaged/invalid-utf8.dict", invalid.dict);
    files
}

/// Reads the fixtures in `dir` (`src-tauri/tests/fixtures`) back through
/// the `stardict` crate.
pub fn verify_dictionaries(dir: &Path) {
    let details = ::stardict::Dictionary::open(&dir.join("stardict/details/details.ifo")).unwrap();
    assert_eq!(details.info().get("author"), Some("Jane Doe"));
    assert_eq!(details.info().get("description"), Some("A <b>test</b> dictionary.<br>Second line."));

    let damaged = dir.join("stardict/damaged");
    assert_eq!(std::fs::read(damaged.join("empty.ifo")).unwrap(), b"");
    assert!(::stardict::Dictionary::open(&damaged.join("wrong-magic.ifo")).is_err());
    assert!(!damaged.join("no-idx.idx").exists() && !damaged.join("no-dict.dict").exists());

    let words = |name: &str| -> Vec<(String, u64, u32)> {
        let opened = ::stardict::Dictionary::open(&damaged.join(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
        opened.index().unwrap().entries().map(|e| (e.word, e.offset, e.size)).collect()
    };
    let names = |entries: Vec<(String, u64, u32)>| entries.into_iter().map(|(w, _, _)| w).collect::<Vec<_>>();
    assert_eq!(names(words("truncated.ifo")), ["apple", "banana", "pome"]);
    assert_eq!(words("out-of-range.ifo").last().unwrap(), &("ghost".to_owned(), 74, 10));
    assert_eq!(words("oversized.ifo").last().unwrap(), &("huge".to_owned(), 0, 1 << 24));
    assert_eq!(names(words("invalid-utf8.ifo")), ["caf\u{FFFD}"]);
}
