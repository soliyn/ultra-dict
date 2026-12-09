//! Opening Kindle dictionaries and reading their articles, over the
//! fixtures `tools/make-fixtures` writes in `tests/fixtures` (see the README
//! there).

use std::path::{Path, PathBuf};

use mobi::{Article, Book, Error, ImageKind};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

fn open(name: &str) -> Book {
    Book::open(&fixture(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn keys(book: &Book) -> Vec<&str> {
    book.orth_entries().iter().map(|e| e.key.as_str()).collect()
}

/// Every article of `book`, in index order, read through its locator.
fn articles(book: &Book) -> Vec<(String, String)> {
    let map = book.text_map().expect("text map");
    book.orth_entries()
        .iter()
        .map(|entry| {
            let article = entry.article.expect("an article");
            let locator = map.locate(article).expect("located");
            (entry.key.clone(), book.read(locator).expect("read"))
        })
        .collect()
}

/// A copy of fixture `name` with `edit` applied, in a temporary folder.
struct Edited {
    _dir: tempfile::TempDir,
    path: PathBuf,
}

fn edited(name: &str, edit: impl FnOnce(&mut Vec<u8>)) -> Edited {
    let mut bytes = std::fs::read(fixture(name)).unwrap();
    edit(&mut bytes);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    std::fs::write(&path, bytes).unwrap();
    Edited { _dir: dir, path }
}

/// Where record `n` of the Palm database `bytes` starts.
fn record_offset(bytes: &[u8], n: usize) -> usize {
    let at = 78 + 8 * n;
    u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize
}

#[test]
fn orth_entries_come_in_index_order_with_ordt_keys() {
    let book = open("basic.mobi");
    assert_eq!(keys(&book), ["apple", "bank", "bank", "long", "кот"]);
}

#[test]
fn orth_entries_come_in_index_order_with_plain_utf8_keys() {
    let book = open("plain-keys.mobi");
    assert_eq!(keys(&book), ["apple", "кот"]);
}

#[test]
fn every_orth_entry_has_its_article_s_start_and_length() {
    let book = open("plain-keys.mobi");
    let spans: Vec<Option<Article>> = book.orth_entries().iter().map(|e| e.article).collect();
    // The text is `<html><body>`, then the two articles.
    assert_eq!(
        spans,
        [Some(Article { start: 12, length: 32 }), Some(Article { start: 44, length: 31 })]
    );
}

#[test]
fn articles_read_by_locator_are_the_stored_html() {
    let book = open("basic.mobi");
    let read = articles(&book);
    assert_eq!(read[0], ("apple".to_owned(), "<div><b>apple</b> <i>n.</i> a round fruit; яблоко.</div>".to_owned()));
    assert_eq!(read[4], ("кот".to_owned(), "<div><b>кот</b> a tomcat.</div>".to_owned()));
}

#[test]
fn homographs_are_separate_entries_in_index_order() {
    let book = open("basic.mobi");
    let read = articles(&book);
    assert_eq!(read[1].1, "<div><b>bank</b> <sup>1</sup> the land beside a river.</div>");
    assert_eq!(read[2].1, "<div><b>bank</b> <sup>2</sup> a place that keeps money.</div>");
}

#[test]
fn an_article_spanning_two_records_reads_whole_across_a_split_character() {
    let book = open("basic.mobi");
    let map = book.text_map().unwrap();
    let article = book.orth_entries()[3].article.unwrap();
    let locator = map.locate(article).unwrap();
    assert_eq!(locator.record, 1, "it starts in the first text record");
    assert_eq!(locator.length, article.length);
    assert_eq!(book.read(locator).unwrap(), format!("<div><b>long</b> {}</div>", "ж".repeat(2100)));
}

#[test]
fn a_locator_s_parts_name_the_record_and_the_offset_in_it() {
    let book = open("plain-keys.mobi");
    let map = book.text_map().unwrap();
    let locator = map.locate(Article { start: 44, length: 31 }).unwrap();
    assert_eq!((locator.record, locator.offset, locator.length), (1, 44, 31));
    assert_eq!(book.read(locator).unwrap(), "<div><b>кот</b> a cat.</div>");
}

#[test]
fn an_article_past_the_text_is_not_located() {
    let book = open("plain-keys.mobi");
    let map = book.text_map().unwrap();
    assert_eq!(map.locate(Article { start: 70, length: 100 }), None);
}

#[test]
fn opening_reads_only_the_indexes_never_the_text() {
    // A back-reference before the start of record 1's output: the text
    // can't decompress, but the index still opens.
    let file = edited("basic.mobi", |bytes| {
        let at = record_offset(bytes, 1);
        bytes[at..at + 2].copy_from_slice(&[0xBF, 0xFF]);
    });
    let book = Book::open(&file.path).expect("opens");
    assert_eq!(keys(&book), ["apple", "bank", "bank", "long", "кот"]);
    assert!(matches!(book.text_map(), Err(Error::Corrupt(_))));
}

#[test]
fn a_file_that_is_no_palm_database_is_corrupt() {
    let file = edited("basic.mobi", |bytes| bytes.truncate(40));
    assert!(matches!(Book::open(&file.path), Err(Error::Corrupt(_))));
}

#[test]
fn a_missing_file_is_an_io_error() {
    assert!(matches!(Book::open(&fixture("no-such.mobi")), Err(Error::Io(_))));
}

#[test]
fn an_index_redirect_names_the_global_number_of_its_target_entry() {
    let book = open("redirects.mobi");
    let entries: Vec<(&str, bool, Option<u32>)> =
        book.orth_entries().iter().map(|e| (e.key.as_str(), e.article.is_some(), e.redirect)).collect();
    assert_eq!(
        entries,
        [
            ("24/7", false, Some(9)),
            ("3-D", true, None),
            ("3-D", false, Some(1)),
            ("A", false, Some(4)),
            ("a", true, None),
            ("home", false, Some(7)),
            ("house", true, None),
            ("house", true, None),
            ("nowhere", false, Some(999)),
            ("twenty-four-seven", true, None),
        ]
    );
}

// --- Metadata ------------------------------------------------------------

#[test]
fn a_book_gives_the_metadata_its_exth_declares() {
    let book = open("metadata.mobi");
    assert_eq!(book.title(), Some("Metadata Test"));
    assert_eq!(book.full_name(), "Metadata Test (full name)");
    assert_eq!(book.authors(), ["Jane Doe", "John Roe"]);
    assert_eq!(book.publishers(), ["Test Press"]);
    assert_eq!(book.description(), Some("A <b>test</b> dictionary."));
    assert_eq!(book.creator().as_deref(), Some("kindlegen (Windows) 2.9.0, build 0730-890adc2"));
}

#[test]
fn exth_languages_win_over_the_header_s_locale_codes() {
    let book = open("metadata.mobi");
    assert_eq!(book.input_language().as_deref(), Some("en-gb"));
    assert_eq!(book.output_language().as_deref(), Some("ru"));
}

#[test]
fn without_exth_languages_the_locale_codes_name_them() {
    let book = open("plain-keys.mobi");
    assert_eq!(book.input_language().as_deref(), Some("en"));
    assert_eq!(book.output_language().as_deref(), Some("ru"));
}

#[test]
fn a_book_without_exth_declares_nothing_else() {
    let book = open("untitled.mobi");
    assert_eq!((book.title(), book.full_name()), (None, ""));
    assert!(book.authors().is_empty() && book.publishers().is_empty());
    assert_eq!(book.description(), None);
    assert_eq!(book.creator(), None);
    assert_eq!((book.input_language(), book.output_language()), (None, None));
}

#[test]
fn an_unknown_locale_code_is_given_as_a_number() {
    // The input language of `untitled.mobi` (no EXTH) at 0x60 in record 0.
    let book = edited("untitled.mobi", |bytes| {
        let record0 = u32::from_be_bytes(bytes[78..82].try_into().unwrap()) as usize;
        bytes[record0 + 0x60..record0 + 0x64].copy_from_slice(&0x7Fu32.to_be_bytes());
    });
    let book = Book::open(&book.path).unwrap();
    assert_eq!(book.input_language().as_deref(), Some("locale 0x7f"));
}

/// The kind of image `book` has at `recindex` n, if any.
fn image_kind(book: &Book, n: u32) -> Option<ImageKind> {
    book.image(n).unwrap_or_else(|e| panic!("image {n}: {e}")).map(|i| i.kind)
}

#[test]
fn images_are_the_records_from_the_first_image_record_by_recindex() {
    let book = open("images.mobi");
    let kinds: Vec<Option<ImageKind>> = (1..=6).map(|n| image_kind(&book, n)).collect();
    assert_eq!(
        kinds,
        [
            Some(ImageKind::Gif),
            Some(ImageKind::Gif),
            Some(ImageKind::Gif),
            None, // a RESC record
            Some(ImageKind::Jpeg),
            Some(ImageKind::Png),
        ]
    );
    let gif = book.image(3).unwrap().unwrap();
    assert!(gif.bytes.starts_with(b"GIF89a") && gif.bytes.ends_with(b";"));
    assert_ne!(book.image(1).unwrap().unwrap().bytes, gif.bytes, "each recindex is its own record");
    assert!(book.image(5).unwrap().unwrap().bytes.starts_with(&[0xff, 0xd8, 0xff]));
    assert!(book.image(6).unwrap().unwrap().bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
}

#[test]
fn image_kinds_name_their_file_extension() {
    let extensions: Vec<&str> =
        [ImageKind::Gif, ImageKind::Jpeg, ImageKind::Png, ImageKind::Bmp].iter().map(|k| k.extension()).collect();
    assert_eq!(extensions, ["gif", "jpg", "png", "bmp"]);
}

#[test]
fn a_recindex_outside_the_records_is_no_image() {
    let book = open("images.mobi");
    for n in [0, 7, 99, u32::MAX] {
        assert_eq!(image_kind(&book, n), None, "recindex {n}");
    }
}

#[test]
fn a_book_without_images_has_none() {
    let book = open("basic.mobi");
    for n in [0, 1, 2, 3] {
        assert_eq!(image_kind(&book, n), None, "recindex {n}");
    }
}
