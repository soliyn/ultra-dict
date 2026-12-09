//! HUFF/CDIC text, Windows-1252 text and keys, the text length, the limits
//! and damaged articles, over the fixtures `tools/make-fixtures` writes in
//! `tests/fixtures` (see `src-tauri/tests/fixtures/README.md`).

use std::path::{Path, PathBuf};

use mobi::{Article, Book, Error, Locator, OrthEntry, Unlocated};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

fn open(name: &str) -> Book {
    Book::open(&fixture(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn keys(book: &Book) -> Vec<&str> {
    book.orth_entries().iter().map(|e| e.key.as_str()).collect()
}

fn entry<'a>(book: &'a Book, key: &str) -> &'a OrthEntry {
    book.orth_entries().iter().find(|e| e.key == key).unwrap_or_else(|| panic!("no {key}"))
}

/// The article of `key` (its first, for homographs), read through its
/// locator.
fn read(book: &Book, key: &str) -> Result<String, Error> {
    let map = book.text_map().expect("text map");
    let locator = map.locate(entry(book, key).article.expect("an article")).expect("located");
    book.read(locator)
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

fn u32_at(bytes: &[u8], at: usize) -> usize {
    u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize
}

/// Where record `n` of the Palm database `bytes` starts.
fn record_offset(bytes: &[u8], n: usize) -> usize {
    u32_at(bytes, 78 + 8 * n)
}

/// Where the HUFF record of `bytes` starts (record 0 names it at 0x70).
fn huff_offset(bytes: &[u8]) -> usize {
    let record0 = record_offset(bytes, 0);
    record_offset(bytes, u32_at(bytes, record0 + 0x70))
}

fn is_corrupt<T>(result: &Result<T, Error>) -> bool {
    matches!(result, Err(Error::Corrupt(_)))
}

// --- HUFF/CDIC ---------------------------------------------------------------

#[test]
fn a_huff_cdic_book_lists_its_orth_entries() {
    let book = open("huff.mobi");
    assert_eq!(keys(&book), ["apple", "bank", "bank", "long", "tea", "wolf", "zebra", "кот"]);
}

#[test]
fn huff_cdic_articles_read_as_stored() {
    let book = open("huff.mobi");
    assert_eq!(read(&book, "apple").unwrap(), "<div><b>apple</b> <i>n.</i> a round fruit; яблоко.</div>");
    assert_eq!(read(&book, "кот").unwrap(), "<div><b>кот</b> a tomcat.</div>");
    assert_eq!(read(&book, "zebra").unwrap(), "<div><b>zebra</b> a striped animal; зебра.</div>");
    let bank: Vec<String> = book
        .orth_entries()
        .iter()
        .filter(|e| e.key == "bank")
        .map(|e| book.read(book.text_map().unwrap().locate(e.article.unwrap()).unwrap()).unwrap())
        .collect();
    assert_eq!(
        bank,
        [
            "<div><b>bank</b> <sup>1</sup> the land beside a river.</div>",
            "<div><b>bank</b> <sup>2</sup> a place that keeps money.</div>",
        ]
    );
}

#[test]
fn a_huff_cdic_article_reads_whole_across_a_character_split_between_records() {
    let book = open("huff.mobi");
    assert_eq!(read(&book, "long").unwrap(), format!("<div><b>long</b> {}</div>", "ж".repeat(2000)));
    assert_eq!(read(&book, "tea").unwrap(), format!("<div><b>tea</b> {}</div>", "a cup of tea; ".repeat(300)));
}

#[test]
fn locators_follow_huff_cdic_records_that_decompress_to_under_4096_bytes() {
    // The fixture's first two records decompress to 4090 and 4065 bytes.
    let book = open("huff.mobi");
    let map = book.text_map().unwrap();
    let wolf = entry(&book, "wolf").article.unwrap();
    assert!(wolf.start > 4096, "past where a 4096-byte first record would end");
    assert_eq!(
        map.locate(wolf).unwrap(),
        Locator { record: 2, offset: (wolf.start - 4090) as u16, length: wolf.length }
    );
    let zebra = entry(&book, "zebra").article.unwrap();
    assert_eq!(
        map.locate(zebra).unwrap(),
        Locator { record: 3, offset: (zebra.start - 4090 - 4065) as u16, length: zebra.length }
    );
}

#[test]
fn a_huff_code_length_of_zero_is_refused_when_opening() {
    let file = edited("huff.mobi", |bytes| {
        let huff = huff_offset(bytes);
        let table = huff + u32_at(bytes, huff + 8);
        bytes[table + 3] &= !0x1F; // the first entry's code length
    });
    assert!(is_corrupt(&Book::open(&file.path)));
}

#[test]
fn a_huff_code_longer_than_32_bits_fails_the_records_that_use_it() {
    // Every length from 9 bits up gets a min code no code reaches, so a
    // long code's length grows past 32.
    let file = edited("huff.mobi", |bytes| {
        let huff = huff_offset(bytes);
        let ranges = huff + u32_at(bytes, huff + 12);
        for length in 9..=32 {
            let at = ranges + 8 * (length - 1);
            bytes[at..at + 4].copy_from_slice(&u32::MAX.to_be_bytes());
        }
    });
    let book = Book::open(&file.path).expect("the tables still load");
    let read = book.read(Locator { record: 1, offset: 0, length: 100 });
    assert!(is_corrupt(&read), "{read:?}");
}

// --- Windows-1252 and the text length ---------------------------------------

#[test]
fn windows_1252_keys_are_decoded() {
    let book = open("cp1252.mobi");
    assert_eq!(keys(&book), ["café", "naïve", "résumé", "zone"]);
}

#[test]
fn windows_1252_articles_are_decoded() {
    let book = open("cp1252.mobi");
    assert_eq!(
        read(&book, "café").unwrap(),
        "<div><b>café</b> a small restaurant \u{2014} \u{201C}coffee house\u{201D}.</div>"
    );
    assert_eq!(read(&book, "naïve").unwrap(), "<div><b>naïve</b> innocent; costs \u{20AC}0.</div>");
    assert_eq!(read(&book, "résumé").unwrap(), "<div><b>résumé</b> a summary \u{2026}</div>");
}

#[test]
fn windows_1252_exth_strings_are_decoded() {
    let book = open("cp1252.mobi");
    assert_eq!(book.title(), Some("Windows-1252 Test \u{2014} Café"));
    assert_eq!(book.authors(), ["Jürgen Müller"]);
}

#[test]
fn text_past_the_header_s_text_length_is_ignored() {
    // The text ends with `</body></html>` after `zone`; the record runs on
    // with a script.
    let book = open("cp1252.mobi");
    let map = book.text_map().unwrap();
    let zone = entry(&book, "zone").article.unwrap();
    let to_the_end = Article { start: zone.start, length: zone.length + "</body></html>".len() as u32 };
    assert!(map.locate(to_the_end).is_ok());
    assert_eq!(map.locate(Article { length: to_the_end.length + 1, ..to_the_end }), Err(Unlocated::Outside));
}

// --- Limits -------------------------------------------------------------------

#[test]
fn a_book_within_the_limits_reads() {
    let book = open("limits.mobi");
    assert_eq!(keys(&book), ["fine", "huge", "loop", "over"]);
    assert_eq!(read(&book, "fine").unwrap(), "x".repeat(10));
}

#[test]
fn an_article_over_16_mib_is_refused() {
    let book = open("limits.mobi");
    let huge = entry(&book, "huge").article.unwrap();
    assert_eq!(huge.length, 16 * 1024 * 1024 + 1);
    let read = read(&book, "huge");
    assert!(is_corrupt(&read), "{:?}", read.map(|s| s.len()));
}

/// `limits.mobi`'s text records after its full ones: the one over the
/// record limit, then the one with a phrase nested too deep.
const OVER_RECORD: u16 = 258;
const LOOP_RECORD: u16 = 259;

/// The first ten bytes of `limits.mobi`'s text record `record`, read by a
/// locator made here: the map can't locate an article in a HUFF/CDIC
/// record that won't decompress, as both of these are refused.
fn read_record(record: u16) -> Result<String, Error> {
    let book = open("limits.mobi");
    let key = if record == OVER_RECORD { "over" } else { "loop" };
    let lost = book.text_map().unwrap().locate(entry(&book, key).article.unwrap());
    assert_eq!(lost, Err(Unlocated::Lost), "{key}");
    book.read(Locator { record, offset: 0, length: 10 })
}

#[test]
fn a_record_decompressing_past_64_kib_is_refused() {
    let read = read_record(OVER_RECORD);
    assert!(is_corrupt(&read), "{:?}", read.map(|s| s.len()));
}

#[test]
fn a_cdic_phrase_nested_too_deep_is_refused() {
    let read = read_record(LOOP_RECORD);
    assert!(is_corrupt(&read), "{read:?}");
}

#[test]
fn an_index_entry_outside_its_record_is_refused() {
    let file = edited("basic.mobi", |bytes| {
        // The orth index's data record (the last record): its IDXT's first
        // entry offset.
        let count = u16::from_be_bytes(bytes[76..78].try_into().unwrap()) as usize;
        let data = record_offset(bytes, count - 1);
        let idxt = data + u32_at(bytes, data + 20);
        bytes[idxt + 4..idxt + 6].copy_from_slice(&0xFFF0u16.to_be_bytes());
    });
    assert!(is_corrupt(&Book::open(&file.path)));
}

#[test]
fn an_ordt_table_outside_its_record_is_refused() {
    let file = edited("basic.mobi", |bytes| {
        let count = u16::from_be_bytes(bytes[76..78].try_into().unwrap()) as usize;
        let meta = record_offset(bytes, count - 2);
        bytes[meta + 0xA8..meta + 0xAC].copy_from_slice(&0x7FFFu32.to_be_bytes()); // entries
    });
    assert!(is_corrupt(&Book::open(&file.path)));
}

// --- Damaged articles -----------------------------------------------------------

#[test]
fn an_article_whose_record_wont_decompress_fails_alone() {
    let book = open("damaged-article.mobi");
    assert!(book.text_map().is_ok(), "the other records still map the text");
    assert!(is_corrupt(&read(&book, "broken")));
    assert_eq!(read(&book, "apple").unwrap(), "<div><b>apple</b> a fruit.</div>");
    assert_eq!(read(&book, "zebra").unwrap(), "<div><b>zebra</b> a striped animal.</div>");
}

#[test]
fn articles_from_a_damaged_huff_record_on_are_lost_never_misplaced() {
    // Record 2 won't decompress, so where record 3 starts is unknown: an
    // article starting in record 2 or after it can't be located, rather
    // than be read from the wrong place.
    let book = open("damaged-huff.mobi");
    let map = book.text_map().expect("the records before the damaged one map");
    assert_eq!(read(&book, "apple").unwrap(), "<div><b>apple</b> a fruit.</div>");
    assert!(is_corrupt(&read(&book, "broken")), "it runs into the damaged record");
    for key in ["inside", "zebra"] {
        assert_eq!(map.locate(entry(&book, key).article.unwrap()), Err(Unlocated::Lost), "{key}");
    }
}
