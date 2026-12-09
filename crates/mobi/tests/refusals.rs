//! What a Kindle file must be to be read as a dictionary, over the refusal
//! fixtures `tools/make-fixtures` writes in `tests/fixtures` (see the
//! README there): DRM-protected, KF8-only and e-books are refused for their
//! reasons, a combined MOBI 6 + KF8 file is read through its MOBI 6 part,
//! and [`mobi::declares_dictionary`] tells folder scans which to add.

use std::path::{Path, PathBuf};

use mobi::{Book, Error};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

fn keys(book: &Book) -> Vec<&str> {
    book.orth_entries().iter().map(|e| e.key.as_str()).collect()
}

#[test]
fn a_drm_protected_dictionary_is_refused_as_such() {
    assert!(matches!(Book::open(&fixture("drm.mobi")), Err(Error::Drm)));
}

#[test]
fn a_kf8_only_file_is_refused_as_such() {
    assert!(matches!(Book::open(&fixture("kf8-only.mobi")), Err(Error::Kf8Only)));
}

#[test]
fn a_book_without_an_orth_index_is_not_a_dictionary() {
    assert!(matches!(Book::open(&fixture("ebook.mobi")), Err(Error::NotADictionary)));
}

#[test]
fn a_combined_file_is_read_through_its_mobi_6_part() {
    let book = Book::open(&fixture("combined.mobi")).expect("opens");
    assert_eq!(keys(&book), ["apple", "кот"]);
    let map = book.text_map().unwrap();
    let article = book.orth_entries()[1].article.unwrap();
    assert_eq!(book.read(map.locate(article).unwrap()).unwrap(), "<div><b>кот</b> a cat.</div>");
}

#[test]
fn a_folder_scan_takes_dictionaries_and_skips_e_books() {
    for name in ["basic.mobi", "plain-keys.mobi", "combined.mobi", "drm.mobi"] {
        assert!(mobi::declares_dictionary(&fixture(name)).unwrap(), "{name}");
    }
    assert!(!mobi::declares_dictionary(&fixture("ebook.mobi")).unwrap());
}

#[test]
fn a_folder_scan_takes_a_kf8_only_file_whatever_its_orth_index_field() {
    // Its record 0 declares no orth index: the file is still taken, so that
    // adding it shows why it can't be read.
    assert!(mobi::declares_dictionary(&fixture("kf8-only.mobi")).unwrap());
}

#[test]
fn a_folder_scan_skips_files_that_are_no_kindle_books() {
    let dir = tempfile::tempdir().unwrap();
    let basic = std::fs::read(fixture("basic.mobi")).unwrap();
    let mut no_mobi_header = basic.clone();
    let record0 = u32::from_be_bytes(basic[78..82].try_into().unwrap()) as usize;
    no_mobi_header[record0 + 16..record0 + 20].copy_from_slice(b"XXXX");
    let mut textread = basic.clone();
    textread[60..68].copy_from_slice(b"TEXtREAd");
    for (name, bytes) in [
        ("text.mobi", b"just some text, not a Palm database".to_vec()),
        ("tiny.mobi", basic[..40].to_vec()),
        ("textread.mobi", textread),
        ("palmdoc.mobi", no_mobi_header),
    ] {
        let path = dir.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        assert!(!mobi::declares_dictionary(&path).unwrap(), "{name}");
    }
}

#[test]
fn a_folder_scan_takes_a_damaged_kindle_file_to_show_why_it_cant_be_read() {
    let dir = tempfile::tempdir().unwrap();
    let basic = std::fs::read(fixture("basic.mobi")).unwrap();
    let record0 = u32::from_be_bytes(basic[78..82].try_into().unwrap()) as usize;
    // The record list cut short, after the database header.
    let short = basic[..90].to_vec();
    // Record 1 placed before record 0.
    let mut out_of_place = basic.clone();
    out_of_place[86..90].copy_from_slice(&0u32.to_be_bytes());
    // No records at all, so no record 0.
    let mut no_records = basic[..78].to_vec();
    no_records[76..78].copy_from_slice(&0u16.to_be_bytes());
    // Record 0 cut inside its MOBI header, before the orth index field.
    let mut cut_header = basic[..record0 + 0x20].to_vec();
    cut_header[76..78].copy_from_slice(&1u16.to_be_bytes());
    // Record 0 too short to tell whether it has a MOBI header.
    let mut tiny_record0 = basic[..record0 + 10].to_vec();
    tiny_record0[76..78].copy_from_slice(&1u16.to_be_bytes());
    for (name, bytes) in [
        ("short.mobi", short),
        ("out-of-place.mobi", out_of_place),
        ("no-records.mobi", no_records),
        ("cut-header.mobi", cut_header),
        ("tiny-record0.mobi", tiny_record0),
    ] {
        let path = dir.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        assert!(mobi::declares_dictionary(&path).unwrap(), "{name}");
        assert!(Book::open(&path).is_err(), "{name} opens");
    }
}

#[test]
fn a_folder_scan_peek_at_a_missing_file_is_an_io_error() {
    assert!(mobi::declares_dictionary(&fixture("no-such.mobi")).is_err());
}
