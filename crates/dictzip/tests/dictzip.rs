//! Reading dictzip files with a chunk table, and plain gzip.
//!
//! The fixtures are the app's (`src-tauri/tests/fixtures`, written by
//! `tools/make-fixtures`): `dsl-dz/basic.dsl.dz` is `dsl/basic.dsl` with
//! 64-byte chunks, so most reads cross a chunk boundary, and
//! `dsl-dz/no-index.dsl.dz` is the same text as plain gzip.

use std::io::Read;
use std::path::{Path, PathBuf};

use dictzip::Gzip;

fn fixture(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../src-tauri/tests/fixtures").join(rel)
}

fn plain() -> Vec<u8> {
    std::fs::read(fixture("dsl/basic.dsl")).unwrap()
}

/// Up to `len` bytes from `offset`.
fn read_at(gzip: &Gzip, offset: u64, len: u64) -> Vec<u8> {
    let mut bytes = Vec::new();
    gzip.reader_at(offset).unwrap().take(len).read_to_end(&mut bytes).unwrap();
    bytes
}

#[test]
fn reads_from_every_offset_as_in_the_plain_file() {
    let plain = plain();
    for file in ["dsl-dz/basic.dsl.dz", "dsl-dz/no-index.dsl.dz"] {
        let gzip = Gzip::open(&fixture(file)).unwrap();
        assert_eq!(gzip.len(), plain.len() as u64, "{file}");
        for offset in 0..plain.len() {
            assert_eq!(read_at(&gzip, offset as u64, u64::MAX), &plain[offset..], "{file} at {offset}");
        }
    }
}

#[test]
fn reads_in_any_order() {
    let plain = plain();
    let gzip = Gzip::open(&fixture("dsl-dz/basic.dsl.dz")).unwrap();
    let offsets: Vec<usize> = (0..plain.len()).step_by(37).collect();
    for &offset in offsets.iter().rev().chain(&offsets) {
        let end = (offset + 50).min(plain.len());
        assert_eq!(read_at(&gzip, offset as u64, 50), &plain[offset..end], "{offset}");
    }
}

#[test]
fn an_offset_past_the_end_reads_nothing() {
    let gzip = Gzip::open(&fixture("dsl-dz/basic.dsl.dz")).unwrap();
    assert!(read_at(&gzip, 1 << 40, 10).is_empty());
}

#[test]
fn a_file_that_is_not_gzip_is_refused() {
    let err = Gzip::open(&fixture("dsl/basic.dsl")).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
}
