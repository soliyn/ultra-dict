//! Reading a `.ifo` file: the magic line, then `key=value` lines.

use stardict::{Error, Info};

#[test]
fn the_keys_after_the_magic_line_are_read() {
    let info = Info::parse(b"StarDict's dict ifo file\nversion=2.4.2\nwordcount=3\nbookname=My Book\nsametypesequence=m\n")
        .unwrap();
    assert_eq!(info.version(), Some("2.4.2"));
    assert_eq!(info.bookname(), Some("My Book"));
    assert_eq!(info.word_count(), Some(3));
    assert_eq!(info.same_type_sequence(), Some("m"));
    assert_eq!(info.get("author"), None);
}

#[test]
fn keys_and_values_are_trimmed_and_the_first_equals_sign_splits_them() {
    let info = Info::parse(b"StarDict's dict ifo file\r\nversion=2.4.2\r\n  bookname \t= a = b \r\n\r\nno equals sign\r\n")
        .unwrap();
    assert_eq!(info.bookname(), Some("a = b"));
}

#[test]
fn a_bom_before_the_magic_is_skipped_and_the_last_line_needs_no_newline() {
    let info = Info::parse(b"\xEF\xBB\xBFStarDict's dict ifo file\nversion=2.4.2\nbookname=Last").unwrap();
    assert_eq!(info.bookname(), Some("Last"));
}

#[test]
fn the_first_of_a_repeated_key_counts() {
    let info = Info::parse(b"StarDict's dict ifo file\nversion=2.4.2\nbookname=First\nbookname=Second\n").unwrap();
    assert_eq!(info.bookname(), Some("First"));
}

#[test]
fn invalid_utf_8_becomes_replacement_characters() {
    let info = Info::parse(b"StarDict's dict ifo file\nversion=2.4.2\nbookname=caf\xE9\n").unwrap();
    assert_eq!(info.bookname(), Some("caf\u{FFFD}"));
}

#[test]
fn a_file_without_the_magic_line_is_not_a_stardict_dictionary() {
    assert!(matches!(Info::parse(b"version=2.4.2\nbookname=x\n"), Err(Error::NotStarDict)));
    assert!(matches!(Info::parse(b"StarDict's treedict ifo file\nversion=2.4.2\n"), Err(Error::NotStarDict)));
    assert!(matches!(Info::parse(b"StarDict's dict ifo filex\nversion=2.4.2\n"), Err(Error::NotStarDict)));
}
