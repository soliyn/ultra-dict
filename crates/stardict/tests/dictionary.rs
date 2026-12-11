//! Opening a dictionary and reading its articles, over the fixtures
//! `tools/make-fixtures` writes in `tests/fixtures` (see the README there).

use std::path::{Path, PathBuf};

use stardict::{Dictionary, IndexEntry};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

fn open(name: &str) -> Dictionary {
    Dictionary::open(&fixture(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

#[test]
fn opening_reads_the_ifo() {
    let dictionary = open("plain.ifo");
    assert_eq!(dictionary.info().bookname(), Some("Plain StarDict Test Dictionary"));
    assert_eq!(dictionary.info().word_count(), Some(4));
}

#[test]
fn the_index_lists_every_record_and_shared_articles_share_their_place() {
    let words: Vec<(String, u64, u32)> = open("plain.ifo")
        .index()
        .unwrap()
        .entries()
        .map(|IndexEntry { word, offset, size }| (word, offset, size))
        .collect();
    assert_eq!(
        words,
        [
            ("apple".to_owned(), 0, 43),
            ("banana".to_owned(), 43, 19),
            ("pome".to_owned(), 0, 43),
            ("кот".to_owned(), 62, 16),
        ]
    );
}

#[test]
fn a_plain_text_article_is_escaped_with_its_line_breaks_kept() {
    let dictionary = open("plain.ifo");
    assert_eq!(
        dictionary.article(0, 43).unwrap(),
        "<div class=\"stardict-text\">a round fruit<br>of the rose family &amp; &lt;Malus&gt;</div>"
    );
    assert_eq!(dictionary.article(62, 16).unwrap(), "<div class=\"stardict-text\">кот: a tomcat</div>");
}

// --- Synonyms (.syn) ---------------------------------------------------------

#[test]
fn a_dictionary_without_a_syn_file_has_no_synonyms() {
    assert!(open("plain.ifo").synonyms().unwrap().is_none());
}

#[test]
fn the_syn_file_gives_each_whole_synonym_its_target_s_article() {
    let dictionary = open("synonyms.ifo");
    let index = dictionary.index().unwrap();
    let synonyms: Vec<(String, u64, u32)> = dictionary
        .synonyms()
        .unwrap()
        .expect("a .syn file")
        .into_entries(&index)
        .map(|IndexEntry { word, offset, size }| (word, offset, size))
        .collect();
    assert_eq!(
        synonyms,
        [
            ("apples".to_owned(), 0, 43),
            ("bananas".to_owned(), 43, 19),
            ("котик".to_owned(), 62, 16),
            ("pomes".to_owned(), 0, 43),
        ],
        "the record naming .idx record 4 and the one cut short are dropped"
    );
}

// --- Content types (`types.ifo`: no sametypesequence) -----------------------

/// The article of `word` in `types.ifo`, whose fields each name their type.
fn typed_article(word: &str) -> String {
    let dictionary = open("types.ifo");
    let entry = dictionary.index().unwrap().entries().find(|e| e.word == word).unwrap_or_else(|| panic!("{word}"));
    dictionary.article(entry.offset, entry.size).unwrap()
}

#[test]
fn an_html_field_is_passed_through() {
    assert_eq!(typed_article("html"), "<p>An <b>HTML</b> article <script>document.title = 'x'</script></p>");
}

#[test]
fn a_pango_field_is_mapped_to_html() {
    assert_eq!(
        typed_article("pango"),
        "<div class=\"stardict-pango\"><b>bold</b> &amp; <span style=\"color:red\">red</span><br>next</div>"
    );
}

#[test]
fn an_entry_of_several_typed_fields_shows_each_in_order() {
    assert_eq!(
        typed_article("apple"),
        "<div class=\"stardict-text\">&#39;æpl</div><div class=\"stardict-text\">apple, a fruit</div>"
    );
    assert_eq!(
        typed_article("neko"),
        "<div class=\"stardict-text\">ねこ</div><div class=\"stardict-text\">old &amp; text</div>"
    );
}

#[test]
fn unsupported_content_types_show_a_note_each() {
    assert_eq!(
        typed_article("unsupported"),
        "<div class=\"stardict-unsupported\">Unsupported content type: KingSoft PowerWord (k)</div>\
         <div class=\"stardict-unsupported\">Unsupported content type: MediaWiki (w)</div>\
         <div class=\"stardict-unsupported\">Unsupported content type (X)</div>\
         <div class=\"stardict-unsupported\">Unsupported content type (q)</div>"
    );
}
