//! StarDict dictionaries compressed or with 64-bit offsets, and one of a
//! version we don't read (`docs/spec-v2.md`, "StarDict dictionaries",
//! "Files"), each `stardict::plain`'s words and articles under its own
//! title:
//!
//! - `compressed`: the `.idx` as plain gzip (`.idx.gz`), the `.dict` as
//!   dictzip (`.dict.dz`) with chunks of only `DICTZIP_CHUNK` bytes, so
//!   articles cross chunk boundaries;
//! - `offsets64`: version 3.0.0 with `idxoffsetbits=64`, its `.idx` offsets
//!   64-bit;
//! - `unknown-version`: version 2.5.0, otherwise a plain dictionary.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use crate::stardict::{Dict, Written, plain, verify_one};

/// Uncompressed bytes per dictzip chunk in `compressed.dict.dz`.
const DICTZIP_CHUNK: usize = 16;

fn compressed() -> Dict {
    Dict { bookname: Some("Compressed StarDict Test Dictionary"), ..plain() }
}

fn offsets64() -> Dict {
    Dict { bookname: Some("64-bit StarDict Test Dictionary"), ..plain() }
}

fn unknown_version() -> Dict {
    Dict { bookname: Some("Unknown Version StarDict Test Dictionary"), ..plain() }
}

/// `written` with its `.ifo` declaring `version` (and any `extra` lines
/// after it) instead of 2.4.2, and `idxfilesize` the length of `idx`.
fn redeclared(written: &Written, version: &str, extra: &str, idx: &[u8]) -> Vec<u8> {
    let ifo = String::from_utf8(written.ifo.clone()).unwrap();
    let ifo = ifo.replacen("version=2.4.2\n", &format!("version={version}\n{extra}"), 1);
    let ifo = ifo.replacen(&format!("idxfilesize={}\n", written.idx.len()), &format!("idxfilesize={}\n", idx.len()), 1);
    ifo.into_bytes()
}

/// A `.idx` with 32-bit offsets rewritten with 64-bit ones.
fn widened(idx: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut rest = idx;
    while let Some(nul) = rest.iter().position(|&b| b == 0) {
        out.extend(&rest[..=nul]);
        let offset = u32::from_be_bytes(rest[nul + 1..nul + 5].try_into().unwrap());
        out.extend(u64::from(offset).to_be_bytes());
        out.extend(&rest[nul + 5..nul + 9]);
        rest = &rest[nul + 9..];
    }
    out
}

/// The three dictionaries' files under `names` (each `.ifo`, `.idx` and
/// `.dict`, by whatever extension it has).
fn insert_all(files: &mut BTreeMap<&'static str, Vec<u8>>, names: [[&'static str; 3]; 3]) {
    let [compressed_names, offsets64_names, unknown_names] = names;

    let written = compressed().write();
    let idx = crate::gzip(&written.idx, &[]);
    let dict = crate::dictzip(&written.dict, DICTZIP_CHUNK);
    for (name, bytes) in compressed_names.into_iter().zip([written.ifo, idx, dict]) {
        files.insert(name, bytes);
    }

    let written = offsets64().write();
    let idx = widened(&written.idx);
    let ifo = redeclared(&written, "3.0.0", "idxoffsetbits=64\n", &idx);
    for (name, bytes) in offsets64_names.into_iter().zip([ifo, idx, written.dict]) {
        files.insert(name, bytes);
    }

    let written = unknown_version().write();
    let ifo = redeclared(&written, "2.5.0", "", &written.idx);
    for (name, bytes) in unknown_names.into_iter().zip([ifo, written.idx, written.dict]) {
        files.insert(name, bytes);
    }
}

/// The fixtures, by file name, for the `stardict` crate's tests.
pub fn files() -> BTreeMap<&'static str, Vec<u8>> {
    let mut files = BTreeMap::new();
    insert_all(
        &mut files,
        [
            ["compressed.ifo", "compressed.idx.gz", "compressed.dict.dz"],
            ["offsets64.ifo", "offsets64.idx", "offsets64.dict"],
            ["unknown-version.ifo", "unknown-version.idx", "unknown-version.dict"],
        ],
    );
    files
}

/// The fixtures under `stardict/`, for the app's tests.
pub fn dictionary_files() -> BTreeMap<&'static str, Vec<u8>> {
    let mut files = BTreeMap::new();
    insert_all(
        &mut files,
        [
            ["stardict/compressed/compressed.ifo", "stardict/compressed/compressed.idx.gz", "stardict/compressed/compressed.dict.dz"],
            ["stardict/offsets64/offsets64.ifo", "stardict/offsets64/offsets64.idx", "stardict/offsets64/offsets64.dict"],
            [
                "stardict/unknown-version/unknown-version.ifo",
                "stardict/unknown-version/unknown-version.idx",
                "stardict/unknown-version/unknown-version.dict",
            ],
        ],
    );
    files
}

/// Reads the three dictionaries back through the `stardict` crate, each
/// at the `.ifo` `path` gives for its name: the compressed and 64-bit ones
/// whole, the dictzip chunk table spanning several chunks, and the unknown
/// version refused.
fn verify_all(path: impl Fn(&str) -> std::path::PathBuf) {
    verify_one(&path("compressed"), &compressed());
    verify_one(&path("offsets64"), &offsets64());
    let dz = fs::read(path("compressed").with_extension("dict.dz")).unwrap();
    assert_eq!(dz[3] & 4, 4, "compressed.dict.dz has an extra field");
    assert_eq!(&dz[12..14], b"RA", "compressed.dict.dz has a chunk table");
    assert!(u16::from_le_bytes([dz[20], dz[21]]) > 1, "compressed.dict.dz spans several chunks");
    match stardict::Dictionary::open(&path("unknown-version")) {
        Err(stardict::Error::UnsupportedVersion(version)) => assert_eq!(version, "2.5.0"),
        other => panic!("unknown-version.ifo: {other:?}"),
    }
}

/// Reads the app's fixtures in `dir` (`src-tauri/tests/fixtures`) back.
pub fn verify_dictionaries(dir: &Path) {
    verify_all(|name| dir.join("stardict").join(name).join(format!("{name}.ifo")));
}

/// Reads the crate's fixtures in `dir` back.
pub fn verify(dir: &Path) {
    verify_all(|name| dir.join(format!("{name}.ifo")));
}
