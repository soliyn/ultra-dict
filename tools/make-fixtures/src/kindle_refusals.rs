//! The Kindle fixtures for what isn't read as an ordinary MOBI 6
//! dictionary: a DRM-flagged dictionary, a KF8-only file, a combined
//! MOBI 6 + KF8 file and an e-book without an orthographic index. Each is
//! one of `kindle.rs`'s books with record 0 changed or records added, as
//! `docs/research/mobi-format.md` section 9 describes.

use std::collections::BTreeMap;
use std::path::Path;

use crate::kindle;

/// Offsets in record 0 (the PalmDOC header, then the MOBI header at 0x10).
const ENCRYPTION: usize = 12;
const HEADER_LENGTH: usize = 0x14;
const FILE_VERSION: usize = 0x24;
const ORTH_INDEX: usize = 0x28;
const FULL_NAME_OFFSET: usize = 0x54;
const EXTH_FLAGS: usize = 0x80;

/// EXTH 121: the KF8 part's record 0.
const EXTH_KF8_BOUNDARY: u32 = 121;

/// `drm.mobi`: `basic.mobi` with encryption 2 (Mobipocket DRM). Only the
/// flag is set; the text is left as it was.
fn drm() -> Vec<u8> {
    let mut records = records_of(&kindle::basic().write());
    put_u16(&mut records[0], ENCRYPTION, 2);
    kindle::pdb("drm_test", &records)
}

/// `kf8-only.mobi`: `plain-keys.mobi` with file version 8 and, since no
/// KF8 dictionary was available to show what it declares there, no orth
/// index, so that a folder scan must keep it by its version alone.
fn kf8_only() -> Vec<u8> {
    let mut records = records_of(&kindle::plain_keys().write());
    put_u32(&mut records[0], FILE_VERSION, 8);
    put_u32(&mut records[0], ORTH_INDEX, u32::MAX);
    kindle::pdb("kf8_only_test", &records)
}

/// `combined.mobi`: `plain-keys.mobi` as the MOBI 6 part, followed by the
/// `BOUNDARY` record and a KF8 part of only its record 0 (version 8, no
/// orth index), which EXTH 121 in the MOBI 6 record 0 names.
fn combined() -> Vec<u8> {
    let mut records = records_of(&kindle::plain_keys().write());
    let mut kf8 = records[0].clone();
    put_u32(&mut kf8, FILE_VERSION, 8);
    put_u32(&mut kf8, ORTH_INDEX, u32::MAX);
    let boundary = records.len();
    let kf8_record0 = boundary as u32 + 1;
    with_exth(&mut records[0], &kindle::exth(&[(EXTH_KF8_BOUNDARY, &kf8_record0.to_be_bytes())]));
    records.push(b"BOUNDARY".to_vec());
    records.push(kf8);
    kindle::pdb("combined_test", &records)
}

/// `ebook.mobi`: a MOBI 6 book of plain text with no orth index.
fn ebook() -> Vec<u8> {
    let book = kindle::Book {
        pdb_name: "ebook_test",
        full_name: "A Kindle E-book",
        title: None,
        keys: kindle::Keys::Utf8,
        front: "<html><body><h1>Chapter 1</h1><p>It was a dark and stormy night.</p>".to_owned(),
        articles: Vec::new(),
        back: "</body></html>",
    };
    let mut records = records_of(&book.write());
    // Without articles the book still has its (empty) orth index's two
    // records last: drop them, and the header's pointer to them.
    records.truncate(records.len() - 2);
    put_u32(&mut records[0], ORTH_INDEX, u32::MAX);
    kindle::pdb("ebook_test", &records)
}

/// Gives record 0, which has no EXTH block, the block `exth`: inserted
/// after the MOBI header, flagged, and the full name's offset moved past it.
fn with_exth(record0: &mut Vec<u8>, exth: &[u8]) {
    assert_eq!(u32_at(record0, EXTH_FLAGS) & 0x40, 0, "record 0 has no EXTH block yet");
    let at = 0x10 + u32_at(record0, HEADER_LENGTH) as usize;
    record0.splice(at..at, exth.iter().copied());
    let flags = u32_at(record0, EXTH_FLAGS) | 0x40;
    put_u32(record0, EXTH_FLAGS, flags);
    let name = u32_at(record0, FULL_NAME_OFFSET) + exth.len() as u32;
    put_u32(record0, FULL_NAME_OFFSET, name);
}

/// The records of the Palm database `bytes`.
pub(crate) fn records_of(bytes: &[u8]) -> Vec<Vec<u8>> {
    let count = usize::from(u16::from_be_bytes([bytes[76], bytes[77]]));
    let starts: Vec<usize> = (0..count).map(|i| u32_at(bytes, 78 + 8 * i) as usize).collect();
    (0..count)
        .map(|i| bytes[starts[i]..starts.get(i + 1).copied().unwrap_or(bytes.len())].to_vec())
        .collect()
}

pub(crate) fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap())
}

fn put_u16(bytes: &mut [u8], at: usize, value: u16) {
    bytes[at..at + 2].copy_from_slice(&value.to_be_bytes());
}

pub(crate) fn put_u32(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_be_bytes());
}

/// The fixtures, by file name, for the `mobi` crate's tests.
pub fn files() -> BTreeMap<&'static str, Vec<u8>> {
    BTreeMap::from([
        ("drm.mobi", drm()),
        ("kf8-only.mobi", kf8_only()),
        ("combined.mobi", combined()),
        ("ebook.mobi", ebook()),
    ])
}

/// The same fixtures in `mobi/`, for the app's tests.
pub fn dictionary_files() -> BTreeMap<&'static str, Vec<u8>> {
    BTreeMap::from([
        ("mobi/drm.mobi", drm()),
        ("mobi/kf8-only.mobi", kf8_only()),
        ("mobi/combined.mobi", combined()),
        ("mobi/ebook.mobi", ebook()),
    ])
}

/// Reads the fixtures in `dir` back through the `mobi` crate: each refusal
/// is refused for its reason, and the combined file reads as
/// `plain-keys.mobi` does.
pub fn verify(dir: &Path) {
    let open = |name: &str| mobi::Book::open(&dir.join(name));
    assert!(matches!(open("drm.mobi"), Err(mobi::Error::Drm)), "drm.mobi");
    assert!(matches!(open("kf8-only.mobi"), Err(mobi::Error::Kf8Only)), "kf8-only.mobi");
    assert!(matches!(open("ebook.mobi"), Err(mobi::Error::NotADictionary)), "ebook.mobi");
    let combined = open("combined.mobi").unwrap_or_else(|e| panic!("combined.mobi: {e}"));
    let plain = open("plain-keys.mobi").unwrap_or_else(|e| panic!("plain-keys.mobi: {e}"));
    assert_eq!(combined.orth_entries(), plain.orth_entries(), "combined.mobi");
    for name in ["drm.mobi", "kf8-only.mobi", "combined.mobi"] {
        assert!(mobi::declares_dictionary(&dir.join(name)).unwrap(), "{name} is a dictionary to a folder scan");
    }
    assert!(!mobi::declares_dictionary(&dir.join("ebook.mobi")).unwrap(), "ebook.mobi is skipped by a folder scan");
}
