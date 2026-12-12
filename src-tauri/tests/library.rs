//! Library tests against the fixtures in `tests/fixtures`, each on a fresh
//! database in a temporary directory.
//!
//! They drive only `ultra_dict_lib::library`'s public interface, so they
//! also hold for any replacement of the format readers or storage behind it.

use std::fs;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use tempfile::TempDir;
use ultra_dict_lib::library::{
    Article, ArticleSection, CompanionFile, DictionaryId, DictionaryInfo, FolderId, FolderScan, IndexEvent, Library, MAX_HISTORY,
    Progress, Resource, Status,
};

fn fixture(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(rel)
}

/// A library on a new database. Keep the `TempDir` alive for the test.
fn new_library() -> (TempDir, Library) {
    let dir = tempfile::tempdir().expect("temp dir");
    let library = Library::open(&dir.path().join("library.sqlite3")).expect("open library");
    (dir, library)
}

/// Indexes every dictionary waiting, as the background indexer would.
fn index_all(library: &Library) {
    let mut indexer = library.indexer().expect("indexer");
    while indexer.index_next(|_, _| ControlFlow::Continue(())).expect("index").is_some() {}
}

/// Dictionary `id` as the library lists it now.
fn current(library: &Library, id: DictionaryId) -> DictionaryInfo {
    let listed = library.dictionaries().unwrap();
    listed.into_iter().find(|d| d.id == id).expect("in the library")
}

/// Adds the dictionary file at `path` and indexes it.
fn add_path(library: &mut Library, path: &Path) -> DictionaryInfo {
    let added = library
        .add_file(path)
        .unwrap_or_else(|e| panic!("add {}: {e}", path.display()));
    index_all(library);
    current(library, added.id)
}

/// Adds fixture `rel` and indexes it.
fn add(library: &mut Library, rel: &str) -> DictionaryInfo {
    add_path(library, &fixture(rel))
}

/// Adds the folder at `path` and indexes what it found; `added` is listed
/// as indexed.
fn add_folder(library: &mut Library, path: &Path) -> FolderScan {
    let scan = library
        .add_folder(path)
        .unwrap_or_else(|e| panic!("add folder {}: {e}", path.display()));
    indexed(library, scan)
}

/// Rescans folder `id` and indexes what it found.
fn rescan(library: &mut Library, id: FolderId) -> FolderScan {
    let scan = library.rescan_folder(id).expect("rescan");
    indexed(library, scan)
}

fn indexed(library: &Library, scan: FolderScan) -> FolderScan {
    assert!(scan.added.iter().all(|d| d.status == Status::Indexing), "{:?}", scan.added);
    index_all(library);
    let added = scan.added.iter().map(|d| current(library, d.id)).collect();
    FolderScan { added, ..scan }
}

#[test]
fn new_library_is_empty() {
    let (_dir, library) = new_library();
    assert_eq!(library.dictionaries().unwrap(), []);
}

#[test]
fn open_creates_missing_parent_directories() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app-data/nested/library.sqlite3");
    Library::open(&path).expect("open");
    assert!(path.is_file());
}

#[test]
fn add_file_indexes_a_dictionary() {
    let (_dir, mut library) = new_library();
    let path = fixture("basic/basic.mdx");
    let info = add(&mut library, "basic/basic.mdx");

    assert_eq!(info.status, Status::Ready);
    assert_eq!(info.path, path);
    assert_eq!(info.title, "Basic Test Dictionary");
    assert_eq!(info.position, 0);
    assert!(info.enabled);
    assert_eq!(info.headword_count, 19, "every entry, duplicates included");

    let meta = fs::metadata(&path).unwrap();
    let file = info.file.expect("size and mtime recorded");
    assert_eq!(file.size, meta.len());
    assert_eq!(file.modified, meta.modified().unwrap());
}

#[test]
fn dictionaries_are_listed_in_the_order_added() {
    let (_dir, mut library) = new_library();
    add(&mut library, "basic/basic.mdx");
    add(&mut library, "encrypted/encrypted.mdx");
    add(&mut library, "untitled/untitled.mdx");

    let listed = library.dictionaries().unwrap();
    let summary: Vec<(u32, &str, bool)> = listed
        .iter()
        .map(|d| (d.position, d.title.as_str(), d.status == Status::Ready))
        .collect();
    assert_eq!(
        summary,
        [
            (0, "Basic Test Dictionary", true),
            (1, "encrypted", false),
            (2, "untitled", true),
        ]
    );
}

#[test]
fn listing_matches_what_add_file_returned() {
    let (_dir, mut library) = new_library();
    let added = vec![
        add(&mut library, "basic/basic.mdx"),
        add(&mut library, "damaged/damaged.mdx"),
    ];
    assert_eq!(library.dictionaries().unwrap(), added);
}

#[test]
fn registration_key_dictionary_reports_the_dedicated_error() {
    let (_dir, mut library) = new_library();
    let info = add(&mut library, "encrypted/encrypted.mdx");
    assert_eq!(
        info.status,
        Status::Error("unsupported: needs registration key".to_owned())
    );
    assert_eq!(info.title, "encrypted", "falls back to the file name");
    assert_eq!(info.headword_count, 0);
    assert!(info.file.is_some(), "the file itself was readable");
}

#[test]
fn unreadable_file_is_recorded_as_error() {
    let (_dir, mut library) = new_library();
    let info = add(&mut library, "basic/no-such-file.mdx");
    let Status::Error(message) = &info.status else {
        panic!("expected an error, got {:?}", info.status);
    };
    assert!(message.starts_with("cannot read file"), "{message}");
    assert_eq!(info.file, None);
    assert_eq!(info.title, "no-such-file");
}

#[test]
fn unsupported_file_type_is_recorded_as_error() {
    let (_dir, mut library) = new_library();
    let info = add(&mut library, "loose-css/loose.css");
    assert!(
        matches!(&info.status, Status::Error(m) if m.starts_with("unsupported")),
        "{:?}",
        info.status
    );
}

#[test]
fn failed_import_leaves_no_headwords_behind() {
    // `damaged.mdx` opens and yields its first headwords, then fails.
    let (_dir, mut library) = new_library();
    let info = add(&mut library, "damaged/damaged.mdx");
    let Status::Error(message) = &info.status else {
        panic!("expected an error, got {:?}", info.status);
    };
    assert!(message.starts_with("damaged dictionary file"), "{message}");
    assert_eq!(info.title, "Damaged Test Dictionary");
    assert_eq!(info.headword_count, 0);

    // The library is still usable afterwards.
    let basic = add(&mut library, "basic/basic.mdx");
    assert_eq!(basic.status, Status::Ready);
    assert_eq!(basic.position, 1);
}

#[test]
fn adding_the_same_path_again_is_a_no_op() {
    let (_dir, mut library) = new_library();
    let first = add(&mut library, "basic/basic.mdx");
    let again = add(&mut library, "basic/basic.mdx");
    assert_eq!(again, first);
    assert_eq!(library.dictionaries().unwrap(), [first]);
}

#[test]
fn library_persists_across_reopening() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("library.sqlite3");
    let added = {
        let mut library = Library::open(&db).unwrap();
        vec![
            add(&mut library, "basic/basic.mdx"),
            add(&mut library, "encrypted/encrypted.mdx"),
        ]
    };
    let reopened = Library::open(&db).unwrap();
    assert_eq!(reopened.dictionaries().unwrap(), added);
}

// --- search ---------------------------------------------------------------

/// Every distinct headword of `basic.mdx`, in case-insensitive order.
const BASIC_SORTED: &[&str] = &[
    "bank", "chain0", "chain1", "chain2", "chain3", "chain4", "chain5", "chain6", "go", "hello",
    "ping", "Polish", "polish", "pong", "resume", "résumé", "self", "went",
];

fn basic_library() -> (TempDir, Library) {
    let (dir, mut library) = new_library();
    add(&mut library, "basic/basic.mdx");
    (dir, library)
}

/// All results for `query`, in one page.
fn search_all(library: &Library, query: &str) -> Vec<String> {
    let page = library.search(query, 0, 1000).unwrap();
    assert_eq!(page.total_count, page.items.len() as u64, "{query:?}");
    page.items
}

#[test]
fn search_ignores_case_and_diacritics() {
    let (_dir, library) = basic_library();
    assert_eq!(search_all(&library, "resume"), ["resume", "résumé"]);
    assert_eq!(search_all(&library, "RÉSU"), ["resume", "résumé"]);
    assert_eq!(search_all(&library, "Res"), ["resume", "résumé"]);
    assert_eq!(search_all(&library, "e\u{301}"), [] as [&str; 0], "no headword starts with é");
}

#[test]
fn search_is_a_prefix_match() {
    let (_dir, library) = basic_library();
    assert_eq!(search_all(&library, "p"), ["ping", "Polish", "polish", "pong"]);
    assert_eq!(search_all(&library, "chain6"), ["chain6"]);
    assert_eq!(search_all(&library, "ell"), [] as [&str; 0], "no infix matches");
}

#[test]
fn search_keeps_case_variants_as_separate_rows() {
    let (_dir, library) = basic_library();
    assert_eq!(search_all(&library, "pol"), ["Polish", "polish"]);
}

#[test]
fn exact_case_match_sorts_first() {
    let (_dir, library) = basic_library();
    assert_eq!(search_all(&library, "Polish"), ["Polish", "polish"]);
    assert_eq!(search_all(&library, "polish"), ["polish", "Polish"]);
    assert_eq!(search_all(&library, "résumé"), ["résumé", "resume"]);
    // No exact spelling: plain case-insensitive order.
    assert_eq!(search_all(&library, "POLISH"), ["Polish", "polish"]);
}

#[test]
fn search_returns_one_row_per_spelling() {
    // `bank` has two entries in `basic.mdx`; a second copy of the dictionary
    // repeats every headword in another dictionary.
    let (dir, mut library) = basic_library();
    let copy = dir.path().join("copy/basic-copy.mdx");
    fs::create_dir_all(copy.parent().unwrap()).unwrap();
    fs::copy(fixture("basic/basic.mdx"), &copy).unwrap();
    assert_eq!(add_path(&mut library, &copy).status, Status::Ready);

    assert_eq!(search_all(&library, "bank"), ["bank"]);
    assert_eq!(search_all(&library, ""), BASIC_SORTED);
}

#[test]
fn empty_query_pages_from_the_start_of_the_index() {
    let (_dir, library) = basic_library();
    let page = library.search("", 0, 3).unwrap();
    assert_eq!(page.items, ["bank", "chain0", "chain1"]);
    assert_eq!(page.total_count, BASIC_SORTED.len() as u64);
}

#[test]
fn search_pages_concatenate_to_the_full_result() {
    let (_dir, library) = basic_library();
    for query in ["", "p", "polish", "Polish", "résumé", "chain", "go"] {
        let full = search_all(&library, query);
        for page_size in 1..=4 {
            let mut joined = Vec::new();
            for offset in (0..full.len() + page_size).step_by(page_size) {
                let page = library.search(query, offset, page_size).unwrap();
                assert_eq!(page.total_count, full.len() as u64, "{query:?} @{offset}");
                assert!(page.items.len() <= page_size);
                joined.extend(page.items);
            }
            assert_eq!(joined, full, "{query:?} in pages of {page_size}");
        }
    }
}

#[test]
fn search_with_zero_limit_still_counts() {
    let (_dir, library) = basic_library();
    let page = library.search("polish", 0, 0).unwrap();
    assert_eq!(page.items, [] as [&str; 0]);
    assert_eq!(page.total_count, 2);
}

#[test]
fn search_without_matches_is_empty() {
    let (_dir, library) = basic_library();
    let page = library.search("zzz", 0, 50).unwrap();
    assert_eq!(page.items, [] as [&str; 0]);
    assert_eq!(page.total_count, 0);
}

#[test]
fn search_covers_every_ready_dictionary_and_skips_failed_ones() {
    let (_dir, mut library) = new_library();
    add(&mut library, "basic/basic.mdx");
    add(&mut library, "untitled/untitled.mdx");
    add(&mut library, "damaged/damaged.mdx");
    assert_eq!(search_all(&library, "n"), ["nameless"]);
    assert_eq!(search_all(&library, "alpha"), [] as [&str; 0], "damaged is not searchable");
    assert_eq!(library.search("", 0, 0).unwrap().total_count, 19);
}

/// How many rows `query` matches.
fn count(library: &Library, query: &str) -> u64 {
    library.search(query, 0, 1).unwrap().total_count
}

// The count may be kept between pages of one query, so these check that it
// still follows every change to what is searchable.

#[test]
fn count_follows_disabling_and_enabling() {
    let (_dir, mut library) = new_library();
    let basic = add(&mut library, "basic/basic.mdx");
    add(&mut library, "untitled/untitled.mdx");
    assert_eq!(count(&library, ""), 19);
    library.set_enabled(basic.id, false).unwrap();
    assert_eq!(count(&library, ""), 1, "only untitled");
    library.set_enabled(basic.id, true).unwrap();
    assert_eq!(count(&library, ""), 19);
}

#[test]
fn count_follows_removing() {
    let (_dir, mut library) = new_library();
    let basic = add(&mut library, "basic/basic.mdx");
    add(&mut library, "untitled/untitled.mdx");
    assert_eq!(count(&library, ""), 19);
    library.remove(basic.id).unwrap();
    assert_eq!(count(&library, ""), 1);
}

#[test]
fn count_follows_the_indexer_finishing_on_its_own_connection() {
    let (_dir, mut library) = new_library();
    add(&mut library, "basic/basic.mdx");
    library.add_file(&fixture("untitled/untitled.mdx")).unwrap();
    assert_eq!(count(&library, ""), 18, "untitled is still waiting");
    index_all(&library);
    assert_eq!(count(&library, ""), 19);
}

#[test]
fn count_follows_reindexing_and_cancelling() {
    let (_dir, mut library) = new_library();
    let basic = add(&mut library, "basic/basic.mdx");
    add(&mut library, "untitled/untitled.mdx");
    assert_eq!(count(&library, "p"), 4);
    library.reindex(basic.id).unwrap();
    assert_eq!(count(&library, "p"), 0, "not searchable while reindexing");
    library.cancel_indexing(basic.id).unwrap();
    assert_eq!(count(&library, "p"), 0, "nor once cancelled");
    library.reindex(basic.id).unwrap();
    index_all(&library);
    assert_eq!(count(&library, "p"), 4);
}

#[test]
fn count_follows_a_file_going_missing_and_coming_back() {
    let dir = tempfile::tempdir().unwrap();
    let (mut library, basic) = library_with_a_copy(dir.path());
    assert_eq!(count(&library, ""), 19);
    let saved = dir.path().join("saved.mdx");
    fs::rename(&basic.path, &saved).unwrap();
    library.check_files().unwrap();
    assert_eq!(count(&library, ""), 1, "basic is missing");
    fs::rename(&saved, &basic.path).unwrap();
    library.check_files().unwrap();
    index_all(&library);
    assert_eq!(count(&library, ""), 19);
}

#[test]
fn search_on_an_empty_library_is_empty() {
    let (_dir, library) = new_library();
    assert_eq!(library.search("", 0, 10).unwrap().total_count, 0);
}

#[test]
fn search_without_matches_suggests_close_headwords() {
    let (_dir, library) = basic_library();
    let suggestions = |query| {
        let page = library.search(query, 0, 50).unwrap();
        assert_eq!(page.total_count, 0, "{query:?}");
        page.suggestions
    };
    assert_eq!(suggestions("helo"), ["hello"], "a missing letter");
    assert_eq!(suggestions("bnak"), ["bank"], "swapped letters");
    assert_eq!(suggestions("Hallo"), ["hello"], "a wrong letter, in another case");
    // Spellings that fold alike are each offered.
    assert_eq!(suggestions("polsih"), ["Polish", "polish"]);
    assert_eq!(suggestions("resumee"), ["resume", "résumé"]);
    // Closest first, then in index order.
    assert_eq!(suggestions("chian1"), ["chain1", "chain0", "chain2", "chain3", "chain4", "chain5", "chain6"]);
}

#[test]
fn suggestions_stay_close_and_share_the_first_letter() {
    let (_dir, library) = basic_library();
    let suggestions = |query| library.search(query, 0, 50).unwrap().suggestions;
    assert_eq!(suggestions("zzz"), [] as [&str; 0], "nothing like it");
    assert_eq!(suggestions("hxyzw"), [] as [&str; 0], "too many edits from hello");
    assert_eq!(suggestions("ello"), [] as [&str; 0], "the first letter is missing");
    assert_eq!(suggestions("q"), [] as [&str; 0], "a single letter has no shorter prefix");
}

#[test]
fn suggestions_come_only_when_nothing_matches() {
    let (_dir, library) = basic_library();
    for query in ["", "hel", "hello", "Polish"] {
        assert_eq!(library.search(query, 0, 50).unwrap().suggestions, [] as [&str; 0], "{query:?}");
    }
}

#[test]
fn suggestions_skip_disabled_dictionaries() {
    let (_dir, mut library) = new_library();
    let basic = add(&mut library, "basic/basic.mdx");
    add(&mut library, "untitled/untitled.mdx");
    assert_eq!(library.search("namless", 0, 50).unwrap().suggestions, ["nameless"]);
    library.set_enabled(basic.id, false).unwrap();
    assert_eq!(library.search("helo", 0, 50).unwrap().suggestions, [] as [&str; 0]);
}

// --- articles -------------------------------------------------------------

fn no_article() -> Article {
    Article { sections: vec![], see_also: vec![] }
}

#[test]
fn article_lists_the_other_spellings_as_see_also() {
    let (_dir, library) = basic_library();
    assert_eq!(library.article("resume").unwrap().see_also, ["résumé"]);
    assert_eq!(library.article("résumé").unwrap().see_also, ["resume"]);
    assert_eq!(library.article("Polish").unwrap().see_also, ["polish"]);
    assert_eq!(library.article("go").unwrap().see_also, [] as [&str; 0]);
    // A spelling no dictionary has still leads to the ones it has.
    assert_eq!(library.article("POLISH").unwrap().see_also, ["Polish", "polish"]);
    assert_eq!(library.article("Resume").unwrap().see_also, ["resume", "résumé"]);
}

#[test]
fn see_also_lists_each_spelling_once_and_skips_disabled_dictionaries() {
    let (_dir, mut library, first, second) = two_basic_dictionaries();
    assert_eq!(library.article("resume").unwrap().see_also, ["résumé"]);
    library.set_enabled(first.id, false).unwrap();
    library.set_enabled(second.id, false).unwrap();
    assert_eq!(library.article("resume").unwrap().see_also, [] as [&str; 0]);
}

/// The entries of the only section of `headword`'s article.
fn entries(library: &Library, headword: &str) -> Vec<String> {
    let article = library.article(headword).unwrap();
    assert_eq!(article.sections.len(), 1, "{headword:?}: {article:?}");
    article.sections[0].entries.clone().expect("readable")
}

#[test]
fn library_can_be_shared_with_another_thread() {
    fn assert_send<T: Send>() {}
    assert_send::<Library>();
}

#[test]
fn article_returns_the_entry_html() {
    let (_dir, library) = basic_library();
    let article = library.article("go").unwrap();
    let section = &article.sections[0];
    assert_eq!(section.dictionary_title, "Basic Test Dictionary");
    assert_eq!(
        section.dictionary_id,
        library.dictionaries().unwrap()[0].id
    );
    assert_eq!(
        section.entries.as_deref().unwrap(),
        [r#"<div class="entry"><b>go</b> <i>v.</i> (went, gone) to move from one place to another.</div>"#]
    );
}

#[test]
fn article_returns_every_entry_in_file_order() {
    let (_dir, library) = basic_library();
    let banks = entries(&library, "bank");
    assert_eq!(banks.len(), 2);
    assert!(banks[0].contains("<sup>1</sup>"), "{}", banks[0]);
    assert!(banks[1].contains("<sup>2</sup>"), "{}", banks[1]);
}

#[test]
fn article_matches_the_exact_spelling_only() {
    let (_dir, library) = basic_library();
    let polish = entries(&library, "Polish");
    assert_eq!(polish.len(), 1);
    assert!(polish[0].contains("of or from Poland"));
    assert!(entries(&library, "polish")[0].contains("smooth and shiny"));
    assert!(entries(&library, "résumé")[0].contains("summary"));
    assert!(entries(&library, "resume")[0].contains("begin again"));
    assert_eq!(library.article("POLISH").unwrap().sections, []);
}

#[test]
fn unknown_headword_gives_an_empty_article() {
    let (_dir, library) = basic_library();
    assert_eq!(library.article("nope").unwrap(), no_article());
    assert_eq!(library.article("").unwrap(), no_article());
    assert_eq!(library.article("ban").unwrap(), no_article(), "not a prefix match");
}

// --- redirects ------------------------------------------------------------

/// The one section of `headword`'s article.
fn only_section(library: &Library, headword: &str) -> ArticleSection {
    let mut article = library.article(headword).unwrap();
    assert_eq!(article.sections.len(), 1, "{headword:?}: {article:?}");
    article.sections.remove(0)
}

#[test]
fn a_redirect_is_followed_to_its_target() {
    let (_dir, library) = basic_library();
    let section = only_section(&library, "went");
    assert_eq!(section.redirect.as_deref(), Some("go"));
    assert_eq!(section.entries, Ok(entries(&library, "go")));
}

#[test]
fn an_entry_reached_directly_has_no_redirect() {
    let (_dir, library) = basic_library();
    assert_eq!(only_section(&library, "go").redirect, None);
}

#[test]
fn a_chain_of_five_redirects_is_followed_to_the_end() {
    let (_dir, library) = basic_library();
    let section = only_section(&library, "chain1");
    assert_eq!(section.redirect.as_deref(), Some("chain6"), "the final target");
    assert_eq!(section.entries, Ok(entries(&library, "chain6")));
}

#[test]
fn a_sixth_redirect_in_a_row_is_refused() {
    let (_dir, library) = basic_library();
    let section = only_section(&library, "chain0");
    let error = section.entries.unwrap_err();
    assert!(error.contains("more than 5 redirects"), "{error}");
    assert_eq!(section.redirect, None);
}

#[test]
fn redirect_loops_are_refused() {
    let (_dir, library) = basic_library();
    for (headword, chain) in [("ping", "ping → pong → ping"), ("self", "self → self")] {
        let error = only_section(&library, headword).entries.unwrap_err();
        assert!(error.contains("loop") && error.contains(chain), "{headword}: {error}");
    }
}

#[test]
fn article_opens_the_dictionary_after_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("library.sqlite3");
    add(&mut Library::open(&db).unwrap(), "basic/basic.mdx");
    let reopened = Library::open(&db).unwrap();
    assert!(entries(&reopened, "hello")[0].contains("sound://hello.wav"));
}

#[test]
fn article_sections_follow_library_order() {
    let (dir, mut library) = basic_library();
    let copy = dir.path().join("copy/basic-copy.mdx");
    fs::create_dir_all(copy.parent().unwrap()).unwrap();
    fs::copy(fixture("basic/basic.mdx"), &copy).unwrap();
    let second = add_path(&mut library, &copy);

    let article = library.article("bank").unwrap();
    let ids: Vec<_> = article.sections.iter().map(|s| s.dictionary_id).collect();
    assert_eq!(ids, [library.dictionaries().unwrap()[0].id, second.id]);
    for section in &article.sections {
        assert_eq!(section.entries.as_ref().unwrap().len(), 2);
    }
}

#[test]
fn unreadable_dictionary_reports_an_error_in_its_section() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("library.sqlite3");
    let copy = dir.path().join("copy/basic-copy.mdx");
    fs::create_dir_all(copy.parent().unwrap()).unwrap();
    fs::copy(fixture("basic/basic.mdx"), &copy).unwrap();
    add_path(&mut Library::open(&db).unwrap(), &copy);
    fs::remove_file(&copy).unwrap();

    let article = Library::open(&db).unwrap().article("go").unwrap();
    assert_eq!(article.sections.len(), 1);
    let error = article.sections[0].entries.as_ref().unwrap_err();
    assert!(error.starts_with("cannot read file"), "{error}");
}

#[test]
fn failed_dictionaries_contribute_no_sections() {
    let (_dir, mut library) = new_library();
    add(&mut library, "damaged/damaged.mdx");
    assert_eq!(library.article("alpha").unwrap(), no_article());
}

// --- hover lookup ---------------------------------------------------------

/// The dictionary and headword `word`'s hover article comes from, if any.
fn hover_source(library: &Library, word: &str) -> Option<(DictionaryId, String)> {
    let found = library.hover_article(word).unwrap()?;
    Some((found.section.dictionary_id, found.headword))
}

#[test]
fn hover_matches_the_folded_word_exactly() {
    let (_dir, library) = basic_library();
    let found = library.hover_article("BANK").unwrap().expect("bank");
    assert_eq!(found.headword, "bank");
    assert_eq!(found.section.dictionary_title, "Basic Test Dictionary");
    assert_eq!(found.section.entries, Ok(entries(&library, "bank")));
    assert!(!found.has_icon);
    assert_eq!(library.hover_article("ban").unwrap(), None, "not a prefix match");
    assert_eq!(library.hover_article("banks").unwrap(), None);
    assert_eq!(library.hover_article("").unwrap(), None);
}

#[test]
fn hover_prefers_the_word_s_own_spelling() {
    let (_dir, library) = basic_library();
    let source = |word| hover_source(&library, word).map(|(_, headword)| headword);
    assert_eq!(source("résumé").as_deref(), Some("résumé"));
    assert_eq!(source("resume").as_deref(), Some("resume"));
    assert_eq!(source("Polish").as_deref(), Some("Polish"));
    assert_eq!(source("polish").as_deref(), Some("polish"));
    assert_eq!(source("POLISH").as_deref(), Some("Polish"), "else the first spelling folding alike");
    let polish = library.hover_article("POLISH").unwrap().unwrap();
    assert_eq!(polish.section.entries, Ok(entries(&library, "Polish")), "that spelling's entries only");
}

#[test]
fn hover_takes_the_first_dictionary_in_list_order() {
    let (_dir, mut library, first, second) = two_basic_dictionaries();
    assert_eq!(hover_source(&library, "bank"), Some((first.id, "bank".into())));
    library.move_dictionary(second.id, 0).unwrap();
    assert_eq!(hover_source(&library, "bank"), Some((second.id, "bank".into())));
    library.set_enabled(second.id, false).unwrap();
    assert_eq!(hover_source(&library, "bank"), Some((first.id, "bank".into())));
    library.set_enabled(first.id, false).unwrap();
    assert_eq!(hover_source(&library, "bank"), None);
}

#[test]
fn hover_skips_sound_archives() {
    let (_dir, mut library) = new_library();
    add(&mut library, "lsa/tones.lsa");
    assert_eq!(hover_source(&library, "Mid"), None, "an archive alone gives nothing");
    let sounds = add(&mut library, "dsl-sounds/sounds.dsl");
    assert_eq!(hover_source(&library, "high"), Some((sounds.id, "high".into())));
}

#[test]
fn hover_follows_redirects() {
    let (_dir, library) = basic_library();
    let found = library.hover_article("went").unwrap().expect("went");
    assert_eq!(found.headword, "went");
    assert_eq!(found.section.redirect.as_deref(), Some("go"));
    assert_eq!(found.section.entries, Ok(entries(&library, "go")));
}

#[test]
fn hover_passes_over_a_dictionary_whose_entries_are_broken_redirects() {
    let (_dir, library) = basic_library();
    assert_eq!(library.hover_article("ping").unwrap(), None);
    assert_eq!(library.hover_article("chain0").unwrap(), None);
}

#[test]
fn hover_reports_the_dictionary_s_icon() {
    let (_dir, mut library) = new_library();
    add(&mut library, "icon/icon.mdx");
    assert!(library.hover_article("icon").unwrap().expect("icon").has_icon);
}

// --- resources ------------------------------------------------------------

fn resource(library: &Library, dict: &DictionaryInfo, path: &str) -> Option<Resource> {
    library
        .resource(dict.id, path)
        .unwrap_or_else(|e| panic!("resource {path:?}: {e}"))
}

fn resource_text(library: &Library, dict: &DictionaryInfo, path: &str) -> Option<String> {
    resource(library, dict, path).map(|r| String::from_utf8(r.bytes).unwrap())
}

/// Copies fixture `rel` (with its `.mdd` volumes) into `dir/sub` and adds it.
fn add_copy(library: &mut Library, dir: &Path, sub: &str, rel: &str) -> DictionaryInfo {
    let from = fixture(rel);
    let folder = dir.join(sub);
    fs::create_dir_all(&folder).unwrap();
    let stem = from.file_stem().unwrap().to_str().unwrap().to_owned();
    for entry in fs::read_dir(from.parent().unwrap()).unwrap() {
        let path = entry.unwrap().path();
        if path.file_name().unwrap().to_str().unwrap().starts_with(&stem) {
            fs::copy(&path, folder.join(path.file_name().unwrap())).unwrap();
        }
    }
    let info = add_path(library, &folder.join(from.file_name().unwrap()));
    assert_eq!(info.status, Status::Ready);
    info
}

#[test]
fn resources_come_from_the_mdd_with_a_content_type() {
    let (_dir, mut library) = new_library();
    let basic = add(&mut library, "basic/basic.mdx");

    let css = resource(&library, &basic, "basic.css").expect("basic.css");
    assert_eq!(css.content_type, "text/css");
    assert!(String::from_utf8(css.bytes).unwrap().contains(".entry"));

    let png = resource(&library, &basic, "img/dot.png").expect("img/dot.png");
    assert_eq!(png.content_type, "image/png");
    assert!(png.bytes.starts_with(b"\x89PNG"));

    let wav = resource(&library, &basic, "hello.wav").expect("hello.wav");
    assert_eq!(wav.content_type, "audio/wav");
}

#[test]
fn speex_sounds_are_served_as_wav() {
    let (_dir, mut library) = new_library();
    let speex = add(&mut library, "speex/speex.mdx");
    // From the .mdd (narrowband, 8 kHz) and beside the .mdx (wideband, 16 kHz).
    for (path, rate) in [("hello.spx", 8000u32), ("loose.spx", 16000)] {
        let sound = resource(&library, &speex, path).unwrap_or_else(|| panic!("{path}"));
        assert_eq!(sound.content_type, "audio/wav", "{path}");
        assert_eq!(&sound.bytes[..4], b"RIFF", "{path}");
        assert_eq!(&sound.bytes[8..12], b"WAVE", "{path}");
        assert_eq!(sound.bytes[24..28], rate.to_le_bytes(), "{path}");
    }
}

#[test]
fn audio_that_isnt_speex_is_served_as_it_is() {
    let (_dir, mut library) = new_library();
    let speex = add(&mut library, "speex/speex.mdx");
    // A .spx that won't decode keeps a type no webview mistakes for Vorbis,
    // so it fails to play as an unsupported format.
    let broken = resource(&library, &speex, "broken.spx").expect("broken.spx");
    assert_eq!(broken.content_type, "audio/ogg; codecs=speex");
    assert_eq!(broken.bytes, b"not a Speex stream");
    let ogg = resource(&library, &speex, "tone.ogg").expect("tone.ogg");
    assert_eq!(ogg.content_type, "audio/ogg");
    assert_eq!(&ogg.bytes[..4], b"OggS");
}

#[test]
fn resource_paths_accept_leading_and_back_slashes() {
    let (_dir, mut library) = new_library();
    let basic = add(&mut library, "basic/basic.mdx");
    let png = resource(&library, &basic, "img/dot.png").unwrap();
    for path in ["/img/dot.png", r"\img\dot.png", "///img//./dot.png"] {
        assert_eq!(resource(&library, &basic, path).as_ref(), Some(&png), "{path:?}");
    }
}

#[test]
fn loose_files_in_the_folder_are_the_fallback() {
    let (_dir, mut library) = new_library();
    let loose = add(&mut library, "loose-css/loose.mdx");
    let css = resource(&library, &loose, "loose.css").expect("loose.css beside the .mdx");
    assert_eq!(css.content_type, "text/css");
    assert_eq!(css.bytes, fs::read(fixture("loose-css/loose.css")).unwrap());
    assert_eq!(resource(&library, &loose, "/loose.css"), Some(css));
}

#[test]
fn the_mdd_wins_over_a_loose_file_of_the_same_name() {
    let (dir, mut library) = new_library();
    let basic = add_copy(&mut library, dir.path(), "dicts", "basic/basic.mdx");
    fs::write(dir.path().join("dicts/basic.css"), "/* loose */").unwrap();
    fs::create_dir_all(dir.path().join("dicts/js")).unwrap();
    fs::write(dir.path().join("dicts/js/extra.js"), "// loose").unwrap();

    assert!(resource_text(&library, &basic, "basic.css").unwrap().contains(".entry"));
    let js = resource(&library, &basic, "js/extra.js").expect("only loose");
    assert_eq!(js.content_type, "text/javascript");
    assert_eq!(js.bytes, b"// loose");
}

#[test]
fn every_mdd_volume_is_searched_in_volume_order() {
    let (_dir, mut library) = new_library();
    let multi = add(&mut library, "multivolume/multi.mdx");
    assert!(resource(&library, &multi, "multi.css").is_some(), "from multi.mdd");
    assert!(resource(&library, &multi, "img/v1.png").is_some(), "from multi.1.mdd");
    assert_eq!(
        resource_text(&library, &multi, "shared.css").as_deref(),
        Some("/* volume 0 */\n"),
        "the first volume wins"
    );
}

#[test]
fn missing_resources_are_not_found_not_errors() {
    let (_dir, mut library) = new_library();
    let basic = add(&mut library, "basic/basic.mdx");
    let loose = add(&mut library, "loose-css/loose.mdx");
    for path in ["missing.png", "img/", "'+replace(_r,", "basic.css?v=2"] {
        assert_eq!(resource(&library, &basic, path), None, "{path:?}");
    }
    assert_eq!(resource(&library, &loose, "basic.css"), None, "another dictionary's mdd");
}

#[test]
fn resources_of_unknown_or_failed_dictionaries_are_not_found() {
    let (_dir, mut library) = new_library();
    let damaged = add(&mut library, "damaged/damaged.mdx");
    assert_eq!(resource(&library, &damaged, "damaged.mdx"), None);
    assert_eq!(library.resource(DictionaryId::from_raw(999), "basic.css").unwrap(), None);
}

#[test]
fn loose_files_still_resolve_when_the_dictionary_file_is_gone() {
    let (dir, mut library) = new_library();
    let basic = add_copy(&mut library, dir.path(), "dicts", "basic/basic.mdx");
    fs::write(dir.path().join("dicts/extra.css"), "/* loose */").unwrap();
    let db = dir.path().join("library.sqlite3");
    drop(library);
    fs::remove_file(dir.path().join("dicts/basic.mdx")).unwrap();

    let library = Library::open(&db).unwrap();
    assert_eq!(resource(&library, &basic, "basic.css"), None);
    assert_eq!(resource_text(&library, &basic, "extra.css").as_deref(), Some("/* loose */"));
}

#[test]
fn paths_escaping_the_dictionary_folder_are_refused() {
    let (dir, mut library) = new_library();
    let basic = add_copy(&mut library, dir.path(), "dicts/basic", "basic/basic.mdx");
    fs::write(dir.path().join("dicts/secret.txt"), "secret").unwrap();
    fs::write(dir.path().join("dicts/basic/inside.txt"), "inside").unwrap();
    let secret = dir.path().join("dicts/secret.txt");
    let secret = secret.to_str().unwrap();

    for path in [
        "../secret.txt",
        r"..\secret.txt",
        "/../secret.txt",
        "img/../../secret.txt",
        "../basic/inside.txt",
        secret,
        &secret.replace('\\', "/"),
    ] {
        assert_eq!(resource(&library, &basic, path), None, "{path:?}");
    }
    assert!(resource(&library, &basic, "inside.txt").is_some(), "the folder itself is served");
}

// --- allow scripts --------------------------------------------------------

#[test]
fn scripts_are_off_for_new_dictionaries() {
    let (_dir, mut library) = new_library();
    assert!(!add(&mut library, "basic/basic.mdx").allow_scripts);
    assert!(!library.article("go").unwrap().sections[0].allow_scripts);
}

#[test]
fn allow_scripts_is_set_per_dictionary_and_shows_in_articles() {
    let (dir, mut library) = basic_library();
    let first = library.dictionaries().unwrap()[0].clone();
    let copy = dir.path().join("copy/basic-copy.mdx");
    fs::create_dir_all(copy.parent().unwrap()).unwrap();
    fs::copy(fixture("basic/basic.mdx"), &copy).unwrap();
    let second = add_path(&mut library, &copy);

    let updated = library.set_allow_scripts(first.id, true).unwrap();
    assert_eq!(updated, DictionaryInfo { allow_scripts: true, ..first.clone() });
    let flags: Vec<bool> = library.article("go").unwrap().sections.iter().map(|s| s.allow_scripts).collect();
    assert_eq!(flags, [true, false]);
    assert!(!library.dictionaries().unwrap()[1].allow_scripts, "{second:?}");

    assert!(!library.set_allow_scripts(first.id, false).unwrap().allow_scripts);
}

#[test]
fn allow_scripts_persists_across_reopening() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("library.sqlite3");
    {
        let mut library = Library::open(&db).unwrap();
        let id = add(&mut library, "basic/basic.mdx").id;
        library.set_allow_scripts(id, true).unwrap();
    }
    assert!(Library::open(&db).unwrap().dictionaries().unwrap()[0].allow_scripts);
}

#[test]
fn allow_scripts_on_an_unknown_dictionary_is_an_error() {
    let (_dir, mut library) = new_library();
    let error = library.set_allow_scripts(DictionaryId::from_raw(7), true).unwrap_err();
    assert_eq!(error.to_string(), "no dictionary with id 7 in the library");
}

#[test]
fn an_old_library_is_upgraded_in_place() {
    // The schema as v0.1 created it, with one indexed dictionary.
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("library.sqlite3");
    {
        let conn = rusqlite::Connection::open(&db).unwrap();
        conn.execute_batch(
            "CREATE TABLE dictionaries (
                 id INTEGER PRIMARY KEY, path TEXT NOT NULL UNIQUE, title TEXT NOT NULL,
                 position INTEGER NOT NULL, enabled INTEGER NOT NULL DEFAULT 1,
                 file_size INTEGER, file_mtime_ns INTEGER, status TEXT NOT NULL, error TEXT);
             CREATE TABLE headwords (
                 id INTEGER PRIMARY KEY,
                 dictionary_id INTEGER NOT NULL REFERENCES dictionaries (id) ON DELETE CASCADE,
                 headword TEXT NOT NULL, folded TEXT NOT NULL, locator INTEGER NOT NULL);
             CREATE INDEX headwords_by_folded ON headwords (folded, headword, dictionary_id);
             CREATE INDEX headwords_by_dictionary ON headwords (dictionary_id);
             CREATE TABLE history (
                 id INTEGER PRIMARY KEY, headword TEXT NOT NULL, looked_up_at INTEGER NOT NULL);
             PRAGMA user_version = 1;",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO dictionaries (path, title, position, status) VALUES (?1, 'Old', 0, 'ready')",
            [fixture("basic/basic.mdx").to_str().unwrap()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO headwords (dictionary_id, headword, folded, locator) VALUES (1, 'go', 'go', 0)",
            [],
        )
        .unwrap();
    }

    let mut library = Library::open(&db).unwrap();
    let old = library.dictionaries().unwrap().remove(0);
    assert_eq!((old.title.as_str(), old.allow_scripts, old.has_icon), ("Old", false, false));
    assert_eq!(library.search("g", 0, 10).unwrap().items, ["go"]);
    assert_eq!(old.file_title, "Old");
    assert!(library.set_allow_scripts(old.id, true).unwrap().allow_scripts);
    assert_eq!(library.rename(old.id, "New").unwrap().title, "New");
    let scan = add_folder(&mut library, &fixture("untitled"));
    assert_eq!(scan.added.len(), 1, "folders work after the upgrade");
    library.record_lookup("go").unwrap();
    assert_eq!(library.recent_lookups(10).unwrap(), ["go"], "history works after the upgrade");
    drop(library);
    let reopened = Library::open(&db).unwrap().dictionaries().unwrap().remove(0);
    assert!(reopened.allow_scripts, "reopens");
    assert_eq!((reopened.title.as_str(), reopened.file_title.as_str()), ("New", "Old"));

    let mut library = Library::open(&db).unwrap();
    library.reindex(old.id).unwrap();
    index_all(&library);
    let reindexed = current(&library, old.id);
    assert_eq!(reindexed.status, Status::Ready, "reindexing works after the upgrade");
    assert_eq!((reindexed.title.as_str(), reindexed.headword_count), ("New", 19));
}

#[test]
fn dictionary_scripts_are_served_from_the_mdd_and_the_folder() {
    let (_dir, mut library) = new_library();
    let scripts = add(&mut library, "scripts/scripts.mdx");
    let probe = resource(&library, &scripts, "probe.js").expect("probe.js from scripts.mdd");
    assert_eq!(probe.content_type, "text/javascript");
    let loose = resource(&library, &scripts, "loose.js").expect("loose.js beside the .mdx");
    assert_eq!(loose.content_type, "text/javascript");
    assert_eq!(loose.bytes, fs::read(fixture("scripts/loose.js")).unwrap());
}

// --- library management ---------------------------------------------------

/// `basic.mdx` and a copy of it in another folder: two dictionaries with the
/// same headwords.
fn two_basic_dictionaries() -> (TempDir, Library, DictionaryInfo, DictionaryInfo) {
    let (dir, mut library) = new_library();
    let first = add(&mut library, "basic/basic.mdx");
    let copy = dir.path().join("copy/basic-copy.mdx");
    fs::create_dir_all(copy.parent().unwrap()).unwrap();
    fs::copy(fixture("basic/basic.mdx"), &copy).unwrap();
    let second = add_path(&mut library, &copy);
    (dir, library, first, second)
}

fn section_ids(library: &Library, headword: &str) -> Vec<DictionaryId> {
    library.article(headword).unwrap().sections.iter().map(|s| s.dictionary_id).collect()
}

#[test]
fn disabled_dictionaries_drop_out_of_search_and_articles() {
    let (_dir, mut library) = new_library();
    let basic = add(&mut library, "basic/basic.mdx");
    let untitled = add(&mut library, "untitled/untitled.mdx");

    let updated = library.set_enabled(basic.id, false).unwrap();
    assert_eq!(updated, DictionaryInfo { enabled: false, ..basic.clone() });
    assert_eq!(search_all(&library, "go"), [] as [&str; 0]);
    assert_eq!(search_all(&library, ""), ["nameless"]);
    assert_eq!(library.article("go").unwrap(), no_article());
    assert_eq!(section_ids(&library, "nameless"), [untitled.id]);

    assert!(library.set_enabled(basic.id, true).unwrap().enabled);
    assert_eq!(search_all(&library, "go"), ["go"]);
    assert_eq!(section_ids(&library, "go"), [basic.id]);
}

#[test]
fn disabling_one_copy_keeps_the_other_section() {
    let (_dir, mut library, first, second) = two_basic_dictionaries();
    library.set_enabled(first.id, false).unwrap();
    assert_eq!(section_ids(&library, "bank"), [second.id]);
    assert_eq!(search_all(&library, "bank"), ["bank"]);
}

fn titles_in_order(library: &Library) -> Vec<(u32, String)> {
    library.dictionaries().unwrap().into_iter().map(|d| (d.position, d.title)).collect()
}

fn three_dictionaries() -> (TempDir, Library, [DictionaryId; 3]) {
    let (dir, mut library) = new_library();
    let ids = [
        add(&mut library, "basic/basic.mdx").id,
        add(&mut library, "encrypted/encrypted.mdx").id,
        add(&mut library, "untitled/untitled.mdx").id,
    ];
    (dir, library, ids)
}

#[test]
fn moving_a_dictionary_reorders_the_library() {
    let (_dir, mut library, [basic, encrypted, untitled]) = three_dictionaries();

    let listed = library.move_dictionary(untitled, 0).unwrap();
    assert_eq!(listed, library.dictionaries().unwrap(), "returns the new listing");
    let order = |l: &Library| l.dictionaries().unwrap().iter().map(|d| (d.position, d.id)).collect::<Vec<_>>();
    assert_eq!(order(&library), [(0, untitled), (1, basic), (2, encrypted)]);

    library.move_dictionary(untitled, 2).unwrap();
    assert_eq!(order(&library), [(0, basic), (1, encrypted), (2, untitled)]);

    library.move_dictionary(basic, 1).unwrap();
    assert_eq!(order(&library), [(0, encrypted), (1, basic), (2, untitled)]);

    // Past the end means last.
    library.move_dictionary(encrypted, 99).unwrap();
    assert_eq!(order(&library), [(0, basic), (1, untitled), (2, encrypted)]);
}

#[test]
fn article_sections_follow_a_changed_order() {
    let (_dir, mut library, first, second) = two_basic_dictionaries();
    library.move_dictionary(second.id, 0).unwrap();
    assert_eq!(section_ids(&library, "bank"), [second.id, first.id]);
}

#[test]
fn new_dictionaries_go_last_after_a_reorder() {
    let (_dir, mut library) = new_library();
    let basic = add(&mut library, "basic/basic.mdx");
    add(&mut library, "encrypted/encrypted.mdx");
    library.move_dictionary(basic.id, 1).unwrap();
    assert_eq!(add(&mut library, "untitled/untitled.mdx").position, 2);
    assert_eq!(
        titles_in_order(&library),
        [(0, "encrypted".into()), (1, "Basic Test Dictionary".into()), (2, "untitled".into())]
    );
}

#[test]
fn order_persists_across_reopening() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("library.sqlite3");
    {
        let mut library = Library::open(&db).unwrap();
        add(&mut library, "basic/basic.mdx");
        let untitled = add(&mut library, "untitled/untitled.mdx");
        library.move_dictionary(untitled.id, 0).unwrap();
    }
    assert_eq!(
        titles_in_order(&Library::open(&db).unwrap()),
        [(0, "untitled".into()), (1, "Basic Test Dictionary".into())]
    );
}

#[test]
fn moving_an_unknown_dictionary_is_an_error() {
    let (_dir, mut library, _) = three_dictionaries();
    let error = library.move_dictionary(DictionaryId::from_raw(99), 0).unwrap_err();
    assert_eq!(error.to_string(), "no dictionary with id 99 in the library");
}

#[test]
fn renaming_changes_the_display_name_everywhere() {
    let (_dir, mut library) = new_library();
    let basic = add(&mut library, "basic/basic.mdx");
    assert_eq!(basic.file_title, "Basic Test Dictionary");

    let renamed = library.rename(basic.id, "  Basic  ").unwrap();
    assert_eq!(
        renamed,
        DictionaryInfo { title: "Basic".into(), ..basic.clone() },
        "trimmed; the file's own title is kept"
    );
    assert_eq!(library.dictionaries().unwrap(), [renamed]);
    assert_eq!(library.article("go").unwrap().sections[0].dictionary_title, "Basic");
}

#[test]
fn an_empty_name_restores_the_file_title() {
    let (_dir, mut library) = new_library();
    let basic = add(&mut library, "basic/basic.mdx");
    library.rename(basic.id, "Basic").unwrap();
    assert_eq!(library.rename(basic.id, " ").unwrap(), basic);
    library.rename(basic.id, "Basic").unwrap();
    assert_eq!(library.rename(basic.id, "").unwrap(), basic);
}

#[test]
fn a_rename_persists_across_reopening() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("library.sqlite3");
    let renamed = {
        let mut library = Library::open(&db).unwrap();
        let id = add(&mut library, "encrypted/encrypted.mdx").id;
        library.rename(id, "Locked").unwrap()
    };
    assert_eq!(renamed.title, "Locked", "unusable dictionaries can be renamed too");
    assert_eq!(Library::open(&db).unwrap().dictionaries().unwrap(), [renamed]);
}

#[test]
fn renaming_an_unknown_dictionary_is_an_error() {
    let (_dir, mut library) = new_library();
    let error = library.rename(DictionaryId::from_raw(5), "x").unwrap_err();
    assert_eq!(error.to_string(), "no dictionary with id 5 in the library");
}

#[test]
fn removing_a_dictionary_takes_it_out_of_everything() {
    let (_dir, mut library, first, second) = two_basic_dictionaries();
    let untitled = add(&mut library, "untitled/untitled.mdx");

    let listed = library.remove(first.id).unwrap();
    assert_eq!(listed, library.dictionaries().unwrap(), "returns the new listing");
    let order: Vec<_> = listed.iter().map(|d| (d.position, d.id)).collect();
    assert_eq!(order, [(0, second.id), (1, untitled.id)], "the rest close up");
    assert_eq!(section_ids(&library, "bank"), [second.id]);
    assert_eq!(library.resource(first.id, "basic.css").unwrap(), None);

    library.remove(second.id).unwrap();
    assert_eq!(search_all(&library, ""), ["nameless"]);
    assert_eq!(library.article("bank").unwrap(), no_article());
}

#[test]
fn a_removed_dictionary_can_be_added_again() {
    let (_dir, mut library) = new_library();
    let basic = add(&mut library, "basic/basic.mdx");
    library.rename(basic.id, "Basic").unwrap();
    library.remove(basic.id).unwrap();
    assert_eq!(library.dictionaries().unwrap(), []);

    let again = add(&mut library, "basic/basic.mdx");
    assert_eq!((again.title.as_str(), again.position), ("Basic Test Dictionary", 0));
    assert_eq!(search_all(&library, "go"), ["go"]);
    assert_eq!(entries(&library, "bank").len(), 2, "headwords not doubled");
}

#[test]
fn removing_leaves_the_file_alone() {
    let (dir, mut library) = new_library();
    let basic = add_copy(&mut library, dir.path(), "dicts", "basic/basic.mdx");
    library.remove(basic.id).unwrap();
    assert!(dir.path().join("dicts/basic.mdx").is_file());
    assert!(dir.path().join("dicts/basic.mdd").is_file());
}

#[test]
fn removal_persists_across_reopening() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("library.sqlite3");
    {
        let mut library = Library::open(&db).unwrap();
        let basic = add(&mut library, "basic/basic.mdx");
        add(&mut library, "untitled/untitled.mdx");
        library.remove(basic.id).unwrap();
    }
    let library = Library::open(&db).unwrap();
    assert_eq!(titles_in_order(&library), [(0, "untitled".into())]);
    assert_eq!(library.search("", 0, 0).unwrap().total_count, 1);
}

#[test]
fn removing_an_unknown_dictionary_is_an_error() {
    let (_dir, mut library) = basic_library();
    let error = library.remove(DictionaryId::from_raw(42)).unwrap_err();
    assert_eq!(error.to_string(), "no dictionary with id 42 in the library");
    assert_eq!(library.dictionaries().unwrap().len(), 1);
}

#[test]
fn enabled_flag_persists_across_reopening() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("library.sqlite3");
    {
        let mut library = Library::open(&db).unwrap();
        let id = add(&mut library, "basic/basic.mdx").id;
        library.set_enabled(id, false).unwrap();
    }
    let library = Library::open(&db).unwrap();
    assert!(!library.dictionaries().unwrap()[0].enabled);
    assert_eq!(search_all(&library, "go"), [] as [&str; 0]);
}

// --- folders --------------------------------------------------------------

/// Copies fixture folder `rel` (every file in it) into `dir/sub`.
fn copy_fixture_folder(dir: &Path, sub: &str, rel: &str) {
    let folder = dir.join(sub);
    fs::create_dir_all(&folder).unwrap();
    for entry in fs::read_dir(fixture(rel)).unwrap() {
        let path = entry.unwrap().path();
        fs::copy(&path, folder.join(path.file_name().unwrap())).unwrap();
    }
}

/// A folder tree of dictionaries under `dir/dicts`:
///
/// ```text
/// dicts/basic/basic.mdx, basic.mdd, notes.txt
/// dicts/more/deeper/untitled.mdx
/// dicts/more/deeper/multi.mdx, multi.mdd, multi.1.mdd
/// ```
fn dictionary_tree(dir: &Path) -> PathBuf {
    copy_fixture_folder(dir, "dicts/basic", "basic");
    fs::write(dir.join("dicts/basic/notes.txt"), "not a dictionary").unwrap();
    copy_fixture_folder(dir, "dicts/more/deeper", "untitled");
    copy_fixture_folder(dir, "dicts/more/deeper", "multivolume");
    dir.join("dicts")
}

fn titles(infos: &[DictionaryInfo]) -> Vec<&str> {
    infos.iter().map(|d| d.title.as_str()).collect()
}

fn file_name(info: &DictionaryInfo) -> &str {
    info.path.file_name().unwrap().to_str().unwrap()
}

#[test]
fn adding_a_folder_adds_every_mdx_in_it_recursively() {
    let (dir, mut library) = new_library();
    let folder = dictionary_tree(dir.path());

    let scan = add_folder(&mut library, &folder);
    assert_eq!(
        titles(&scan.added),
        ["Basic Test Dictionary", "Multi-volume Test Dictionary", "untitled"],
        "in path order; .mdd and other files are not dictionaries"
    );
    assert!(scan.added.iter().all(|d| d.status == Status::Ready), "{:?}", scan.added);
    assert_eq!(library.dictionaries().unwrap(), scan.added);
    assert_eq!(search_all(&library, "n"), ["nameless"]);

    // Their resource volumes were found as for a single file.
    let multi = &scan.added[1];
    assert!(resource(&library, multi, "img/v1.png").is_some(), "from multi.1.mdd");
}

#[test]
fn adding_a_folder_remembers_it() {
    let (dir, mut library) = new_library();
    let folder = dictionary_tree(dir.path());
    let scan = add_folder(&mut library, &folder);
    assert_eq!(library.folders().unwrap(), std::slice::from_ref(&scan.folder));
    assert_eq!(
        fs::canonicalize(&scan.folder.path).unwrap(),
        fs::canonicalize(&folder).unwrap()
    );

    let db = dir.path().join("library.sqlite3");
    drop(library);
    assert_eq!(Library::open(&db).unwrap().folders().unwrap(), [scan.folder]);
}

#[test]
fn mdx_extension_matches_in_any_case() {
    let (dir, mut library) = new_library();
    fs::create_dir_all(dir.path().join("dicts")).unwrap();
    fs::copy(fixture("untitled/untitled.mdx"), dir.path().join("dicts/LOUD.MDX")).unwrap();
    let scan = add_folder(&mut library, &dir.path().join("dicts"));
    assert_eq!(titles(&scan.added), ["LOUD"]);
}

#[test]
fn unusable_dictionaries_in_a_folder_are_added_with_their_error() {
    let (dir, mut library) = new_library();
    copy_fixture_folder(dir.path(), "dicts", "encrypted");
    copy_fixture_folder(dir.path(), "dicts", "untitled");
    let scan = add_folder(&mut library, &dir.path().join("dicts"));
    let statuses: Vec<_> = scan.added.iter().map(|d| (file_name(d), d.status.clone())).collect();
    assert_eq!(
        statuses,
        [
            ("encrypted.mdx", Status::Error("unsupported: needs registration key".into())),
            ("untitled.mdx", Status::Ready),
        ]
    );
}

#[test]
fn an_empty_folder_adds_nothing_but_is_remembered() {
    let (dir, mut library) = new_library();
    fs::create_dir_all(dir.path().join("empty")).unwrap();
    let scan = add_folder(&mut library, &dir.path().join("empty"));
    assert_eq!(scan.added, []);
    assert_eq!(library.folders().unwrap(), [scan.folder]);
}

#[test]
fn adding_a_missing_folder_is_an_error_and_records_nothing() {
    let (dir, mut library) = new_library();
    let error = library.add_folder(&dir.path().join("no-such-folder")).unwrap_err();
    assert!(error.to_string().starts_with("cannot read folder"), "{error}");
    assert_eq!(library.folders().unwrap(), []);
}

#[test]
fn adding_a_file_as_a_folder_is_an_error() {
    let (_dir, mut library) = new_library();
    let error = library.add_folder(&fixture("basic/basic.mdx")).unwrap_err();
    assert!(error.to_string().starts_with("cannot read folder"), "{error}");
    assert_eq!(library.folders().unwrap(), []);
    assert_eq!(library.dictionaries().unwrap(), []);
}

#[test]
fn rescanning_adds_only_dictionaries_placed_there_since() {
    let (dir, mut library) = new_library();
    copy_fixture_folder(dir.path(), "dicts/a", "basic");
    let first = add_folder(&mut library, &dir.path().join("dicts"));
    let basic = first.added[0].clone();
    let renamed = library.rename(basic.id, "Mine").unwrap();

    copy_fixture_folder(dir.path(), "dicts/b", "untitled");
    let rescan = rescan(&mut library, first.folder.id);
    assert_eq!(rescan.folder, first.folder);
    assert_eq!(titles(&rescan.added), ["untitled"]);
    assert_eq!(rescan.added[0].position, 1);

    let listed = library.dictionaries().unwrap();
    assert_eq!(listed, [renamed, rescan.added[0].clone()], "the first kept as it was");
    assert_eq!(library.search("", 0, 0).unwrap().total_count, 19, "headwords not doubled");
}

#[test]
fn rescanning_an_unchanged_folder_adds_nothing() {
    let (dir, mut library) = new_library();
    let folder = dictionary_tree(dir.path());
    let first = add_folder(&mut library, &folder);
    let before = library.dictionaries().unwrap();
    assert_eq!(rescan(&mut library, first.folder.id).added, []);
    assert_eq!(library.dictionaries().unwrap(), before);
}

#[test]
fn rescan_works_after_reopening() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("library.sqlite3");
    copy_fixture_folder(dir.path(), "dicts", "basic");
    let folder = add_folder(&mut Library::open(&db).unwrap(), &dir.path().join("dicts")).folder;
    copy_fixture_folder(dir.path(), "dicts", "untitled");
    let scan = rescan(&mut Library::open(&db).unwrap(), folder.id);
    assert_eq!(titles(&scan.added), ["untitled"]);
}

#[test]
fn rescanning_a_folder_that_is_gone_is_an_error_and_keeps_it() {
    let (dir, mut library) = new_library();
    copy_fixture_folder(dir.path(), "dicts", "untitled");
    let folder = add_folder(&mut library, &dir.path().join("dicts")).folder;
    fs::remove_dir_all(dir.path().join("dicts")).unwrap();

    let error = library.rescan_folder(folder.id).unwrap_err();
    assert!(error.to_string().starts_with("cannot read folder"), "{error}");
    assert_eq!(library.folders().unwrap(), [folder]);
    assert_eq!(library.dictionaries().unwrap().len(), 1);
}

#[test]
fn rescanning_an_unknown_folder_is_an_error() {
    let (_dir, mut library) = new_library();
    let error = library.rescan_folder(FolderId::from_raw(3)).unwrap_err();
    assert_eq!(error.to_string(), "no folder with id 3 in the library");
}

#[test]
fn adding_the_same_folder_again_is_a_no_op() {
    let (dir, mut library) = new_library();
    let folder = dictionary_tree(dir.path());
    let first = add_folder(&mut library, &folder);
    let before = library.dictionaries().unwrap();

    for again in [folder.clone(), folder.join("basic/.."), folder.join(".")] {
        let scan = add_folder(&mut library, &again);
        assert_eq!(scan.folder, first.folder, "{again:?}");
        assert_eq!(scan.added, [], "{again:?}");
    }
    assert_eq!(library.folders().unwrap(), [first.folder]);
    assert_eq!(library.dictionaries().unwrap(), before);
}

#[test]
fn a_folder_skips_dictionaries_already_added_as_files() {
    let (dir, mut library) = new_library();
    let folder = dictionary_tree(dir.path());
    let basic = add_path(&mut library, &folder.join("basic/basic.mdx"));

    let scan = add_folder(&mut library, &folder);
    assert_eq!(titles(&scan.added), ["Multi-volume Test Dictionary", "untitled"]);
    let listed = library.dictionaries().unwrap();
    assert_eq!((listed.len(), &listed[0]), (3, &basic));
}

#[test]
fn a_file_already_found_in_a_folder_is_not_added_again() {
    let (dir, mut library) = new_library();
    let folder = dictionary_tree(dir.path());
    let scan = add_folder(&mut library, &folder);
    let again = add_path(&mut library, &folder.join("more/deeper/untitled.mdx"));
    assert_eq!(again, scan.added[2]);
    assert_eq!(library.dictionaries().unwrap(), scan.added);
}

#[test]
fn a_nested_folder_adds_nothing_its_parent_already_added() {
    let (dir, mut library) = new_library();
    let folder = dictionary_tree(dir.path());
    add_folder(&mut library, &folder);
    let nested = add_folder(&mut library, &folder.join("more"));
    assert_eq!(nested.added, []);
    assert_eq!(library.folders().unwrap().len(), 2, "both remembered");
}

#[test]
fn the_same_file_spelled_differently_is_not_added_twice() {
    let (dir, mut library) = new_library();
    copy_fixture_folder(dir.path(), "dicts/basic", "basic");
    let first = add_path(&mut library, &dir.path().join("dicts/basic/basic.mdx"));
    for spelling in [
        dir.path().join("dicts/basic/./basic.mdx"),
        dir.path().join("dicts/basic/../basic/basic.mdx"),
    ] {
        assert_eq!(add_path(&mut library, &spelling), first, "{spelling:?}");
    }
    assert_eq!(library.dictionaries().unwrap(), [first]);
}

#[cfg(windows)]
#[test]
fn paths_differing_only_in_case_are_the_same_on_windows() {
    let (dir, mut library) = new_library();
    copy_fixture_folder(dir.path(), "dicts/basic", "basic");
    let first = add_path(&mut library, &dir.path().join("dicts/basic/basic.mdx"));
    assert_eq!(add_path(&mut library, &dir.path().join("DICTS/BASIC/BASIC.MDX")), first);

    let scan = add_folder(&mut library, &dir.path().join("Dicts"));
    assert_eq!(scan.added, []);
    assert_eq!(add_folder(&mut library, &dir.path().join("dicts")).folder, scan.folder);
    assert_eq!(library.folders().unwrap().len(), 1);
    assert_eq!(library.dictionaries().unwrap(), [first]);
}

#[test]
fn removing_a_folder_forgets_it_and_keeps_its_dictionaries() {
    let (dir, mut library) = new_library();
    copy_fixture_folder(dir.path(), "a", "basic");
    copy_fixture_folder(dir.path(), "b", "untitled");
    let a = add_folder(&mut library, &dir.path().join("a"));
    let b = add_folder(&mut library, &dir.path().join("b"));
    let before = library.dictionaries().unwrap();

    assert_eq!(library.remove_folder(a.folder.id).unwrap(), std::slice::from_ref(&b.folder));
    assert_eq!(library.folders().unwrap(), [b.folder]);
    assert_eq!(library.dictionaries().unwrap(), before);
    assert!(dir.path().join("a/basic.mdx").is_file());

    let error = library.remove_folder(a.folder.id).unwrap_err();
    assert_eq!(error.to_string(), format!("no folder with id {} in the library", a.folder.id));
}

#[test]
fn a_removed_dictionary_comes_back_when_its_folder_is_rescanned() {
    let (dir, mut library) = new_library();
    copy_fixture_folder(dir.path(), "dicts", "untitled");
    let scan = add_folder(&mut library, &dir.path().join("dicts"));
    library.remove(scan.added[0].id).unwrap();
    let rescan = rescan(&mut library, scan.folder.id);
    assert_eq!(titles(&rescan.added), ["untitled"]);
}

// --- indexing -------------------------------------------------------------

fn go_on(_: DictionaryId, _: Progress) -> ControlFlow<()> {
    ControlFlow::Continue(())
}

#[test]
fn a_new_dictionary_waits_for_the_indexer() {
    let (_dir, mut library) = new_library();
    let added = library.add_file(&fixture("basic/basic.mdx")).unwrap();
    assert_eq!(added.status, Status::Indexing);
    assert_eq!(added.title, "basic", "the file name until indexed");
    assert_eq!((added.headword_count, added.file), (0, None));
    assert_eq!(library.search("", 0, 10).unwrap().total_count, 0);
    assert_eq!(library.article("go").unwrap(), no_article());
    assert_eq!(library.resource(added.id, "basic.css").unwrap(), None);

    let mut indexer = library.indexer().unwrap();
    assert_eq!(indexer.index_next(go_on).unwrap(), Some(added.id));
    assert_eq!(indexer.index_next(go_on).unwrap(), None, "nothing else waits");
    let ready = current(&library, added.id);
    assert_eq!(ready.status, Status::Ready);
    assert_eq!(ready.title, "Basic Test Dictionary");
    assert_eq!(search_all(&library, "pol"), ["Polish", "polish"]);
}

#[test]
fn dictionaries_are_indexed_in_the_order_added() {
    let (_dir, mut library) = new_library();
    let untitled = library.add_file(&fixture("untitled/untitled.mdx")).unwrap().id;
    let basic = library.add_file(&fixture("basic/basic.mdx")).unwrap().id;
    let mut indexer = library.indexer().unwrap();
    assert_eq!(indexer.index_next(go_on).unwrap(), Some(untitled));
    assert_eq!(indexer.index_next(go_on).unwrap(), Some(basic));
    assert_eq!(indexer.index_next(go_on).unwrap(), None);
}

#[test]
fn indexing_reports_progress_after_each_batch() {
    let (_dir, mut library) = new_library();
    let id = library.add_file(&fixture("basic/basic.mdx")).unwrap().id;
    let mut seen = Vec::new();
    library
        .indexer()
        .unwrap()
        .batch_size(5)
        .index_next(|dictionary, progress| {
            seen.push((dictionary, progress.done, progress.total));
            ControlFlow::Continue(())
        })
        .unwrap();
    assert_eq!(seen, [(id, 0, 19), (id, 5, 19), (id, 10, 19), (id, 15, 19)]);
    assert_eq!(current(&library, id).headword_count, 19);
}

#[test]
fn search_keeps_working_while_another_dictionary_is_indexed() {
    let (_dir, mut library) = basic_library();
    library.add_file(&fixture("untitled/untitled.mdx")).unwrap();
    let mut during = Vec::new();
    library
        .indexer()
        .unwrap()
        .batch_size(1)
        .index_next(|_, _| {
            during.push((search_all(&library, "go"), search_all(&library, "n")));
            ControlFlow::Continue(())
        })
        .unwrap();
    assert!(!during.is_empty());
    for (go, n) in during {
        assert_eq!(go, ["go"], "ready dictionaries stay searchable");
        assert_eq!(n, [] as [&str; 0], "not searchable until indexing completes");
    }
    assert_eq!(search_all(&library, "n"), ["nameless"]);
}

#[test]
fn cancelling_a_run_under_way_keeps_nothing() {
    let (_dir, mut library) = new_library();
    let id = library.add_file(&fixture("basic/basic.mdx")).unwrap().id;
    let mut indexer = library.indexer().unwrap().batch_size(5);
    let mut cancelled = None;
    let indexed = indexer
        .index_next(|_, progress| {
            if progress.done == 10 {
                cancelled = Some(library.cancel_indexing(id).unwrap());
            }
            ControlFlow::Continue(())
        })
        .unwrap();
    assert_eq!(indexed, Some(id));
    assert_eq!(cancelled.expect("cancelled mid-run").status, Status::NeedsReindex);

    let info = current(&library, id);
    assert_eq!((info.status, info.headword_count), (Status::NeedsReindex, 0));
    assert_eq!(library.search("", 0, 10).unwrap().total_count, 0);
    assert_eq!(library.article("bank").unwrap(), no_article());
    assert_eq!(indexer.index_next(go_on).unwrap(), None, "not picked up again");

    assert_eq!(library.reindex(id).unwrap().status, Status::Indexing);
    index_all(&library);
    let info = current(&library, id);
    assert_eq!((info.status, info.headword_count), (Status::Ready, 19), "nothing doubled");
    assert_eq!(search_all(&library, ""), BASIC_SORTED);
}

#[test]
fn cancelling_a_waiting_dictionary() {
    let (_dir, mut library) = new_library();
    let id = library.add_file(&fixture("basic/basic.mdx")).unwrap().id;
    assert_eq!(library.cancel_indexing(id).unwrap().status, Status::NeedsReindex);
    assert_eq!(library.indexer().unwrap().index_next(go_on).unwrap(), None);
    assert_eq!(library.cancel_indexing(id).unwrap().status, Status::NeedsReindex, "again: no change");

    let ready = add(&mut library, "untitled/untitled.mdx");
    assert_eq!(library.cancel_indexing(ready.id).unwrap(), ready, "nothing to cancel");
    let error = library.cancel_indexing(DictionaryId::from_raw(99)).unwrap_err();
    assert_eq!(error.to_string(), "no dictionary with id 99 in the library");
}

#[test]
fn an_interrupted_run_needs_reindexing_after_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("library.sqlite3");
    let id = {
        let mut library = Library::open(&db).unwrap();
        add(&mut library, "untitled/untitled.mdx");
        let id = library.add_file(&fixture("basic/basic.mdx")).unwrap().id;
        let indexed = library
            .indexer()
            .unwrap()
            .batch_size(5)
            .index_next(|_, progress| {
                if progress.done < 10 {
                    ControlFlow::Continue(())
                } else {
                    ControlFlow::Break(())
                }
            })
            .unwrap();
        assert_eq!(indexed, Some(id));
        assert_eq!(current(&library, id).status, Status::Indexing, "stopped mid-run");
        assert_eq!(search_all(&library, "bank"), [] as [&str; 0], "half an index is not searchable");
        id
        // The app stops here.
    };

    let mut library = Library::open(&db).unwrap();
    let info = current(&library, id);
    assert_eq!((info.status, info.headword_count), (Status::NeedsReindex, 0));
    assert_eq!(search_all(&library, "bank"), [] as [&str; 0]);
    assert_eq!(search_all(&library, "n"), ["nameless"], "ready dictionaries are untouched");
    assert_eq!(library.indexer().unwrap().index_next(go_on).unwrap(), None, "not resumed by itself");

    library.reindex(id).unwrap();
    index_all(&library);
    let info = current(&library, id);
    assert_eq!((info.status, info.headword_count), (Status::Ready, 19), "nothing doubled");
    assert_eq!(search_all(&library, "bank"), ["bank"]);
}

#[test]
fn reindexing_keeps_the_settings() {
    let (_dir, mut library) = new_library();
    add(&mut library, "untitled/untitled.mdx");
    let id = add(&mut library, "basic/basic.mdx").id;
    library.rename(id, "Mine").unwrap();
    library.set_allow_scripts(id, true).unwrap();
    library.move_dictionary(id, 0).unwrap();
    let before = current(&library, id);

    let reindexing = library.reindex(id).unwrap();
    assert_eq!((reindexing.status, reindexing.headword_count), (Status::Indexing, 0));
    assert_eq!(search_all(&library, "bank"), [] as [&str; 0], "not searchable while reindexing");
    index_all(&library);
    assert_eq!(current(&library, id), before);

    library.set_enabled(id, false).unwrap();
    library.reindex(id).unwrap();
    index_all(&library);
    assert!(!current(&library, id).enabled);

    let error = library.reindex(DictionaryId::from_raw(99)).unwrap_err();
    assert_eq!(error.to_string(), "no dictionary with id 99 in the library");
}

#[test]
fn reindexing_during_a_run_starts_it_over() {
    let (_dir, mut library) = new_library();
    let id = library.add_file(&fixture("basic/basic.mdx")).unwrap().id;
    let mut indexer = library.indexer().unwrap().batch_size(5);
    let mut restarted = false;
    indexer
        .index_next(|_, progress| {
            if progress.done == 10 {
                library.reindex(id).unwrap();
                restarted = true;
            }
            ControlFlow::Continue(())
        })
        .unwrap();
    assert!(restarted);
    assert_eq!(current(&library, id).status, Status::Indexing, "the new run waits");
    assert_eq!(indexer.index_next(go_on).unwrap(), Some(id));
    let info = current(&library, id);
    assert_eq!((info.status, info.headword_count), (Status::Ready, 19));
    assert_eq!(search_all(&library, ""), BASIC_SORTED);
}

#[test]
fn removing_a_dictionary_during_its_run_stops_it() {
    let (_dir, mut library) = new_library();
    let id = library.add_file(&fixture("basic/basic.mdx")).unwrap().id;
    let other = library.add_file(&fixture("untitled/untitled.mdx")).unwrap().id;
    let mut indexer = library.indexer().unwrap().batch_size(5);
    let indexed = indexer
        .index_next(|_, progress| {
            if progress.done == 5 {
                library.remove(id).unwrap();
            }
            ControlFlow::Continue(())
        })
        .unwrap();
    assert_eq!(indexed, Some(id));
    assert_eq!(indexer.index_next(go_on).unwrap(), Some(other));
    let ids: Vec<_> = library.dictionaries().unwrap().iter().map(|d| d.id).collect();
    assert_eq!(ids, [other]);
    assert_eq!(search_all(&library, "bank"), [] as [&str; 0]);
    assert_eq!(search_all(&library, "n"), ["nameless"]);
}

#[test]
fn a_dictionary_failing_mid_run_keeps_nothing() {
    let (_dir, mut library) = new_library();
    let id = library.add_file(&fixture("damaged/damaged.mdx")).unwrap().id;
    let mut written = 0;
    library
        .indexer()
        .unwrap()
        .batch_size(1)
        .index_next(|_, progress| {
            written = progress.done;
            ControlFlow::Continue(())
        })
        .unwrap();
    assert!(written > 0, "some headwords were written before the failure");
    let info = current(&library, id);
    assert!(matches!(&info.status, Status::Error(m) if m.starts_with("damaged")), "{:?}", info.status);
    assert_eq!(info.headword_count, 0);
    assert_eq!(search_all(&library, "alpha"), [] as [&str; 0]);
}

#[test]
fn the_background_indexer_indexes_what_it_is_woken_for() {
    let (_dir, mut library) = new_library();
    let (send, events) = mpsc::channel();
    let indexer = library.indexer().unwrap().batch_size(5).spawn(move |event| {
        let _ = send.send(event);
    });
    let wait_until_finished = |id| {
        let mut seen = Vec::new();
        loop {
            let event = events.recv_timeout(Duration::from_secs(30)).expect("an event");
            seen.push(event);
            if event == (IndexEvent::Finished { dictionary: id }) {
                return seen;
            }
        }
    };

    let id = library.add_file(&fixture("basic/basic.mdx")).unwrap().id;
    indexer.wake();
    let progress = |done| IndexEvent::Progress { dictionary: id, progress: Progress { done, total: 19 } };
    assert_eq!(
        wait_until_finished(id),
        [progress(0), progress(5), progress(10), progress(15), IndexEvent::Finished { dictionary: id }]
    );
    assert_eq!(current(&library, id).status, Status::Ready);

    // It sleeps between jobs, and wakes for the next.
    let other = library.add_file(&fixture("untitled/untitled.mdx")).unwrap().id;
    indexer.wake();
    wait_until_finished(other);
    assert_eq!(search_all(&library, "n"), ["nameless"]);
}

// --- startup check and re-locate ------------------------------------------

/// A library on `dir/library.sqlite3` holding `untitled` and, first in
/// order, a copy of `basic` (with its `.mdd`) in `dir/dicts`, renamed
/// "Mine" and with scripts on. Both indexed.
fn library_with_a_copy(dir: &Path) -> (Library, DictionaryInfo) {
    let mut library = Library::open(&dir.join("library.sqlite3")).unwrap();
    add(&mut library, "untitled/untitled.mdx");
    let id = add_copy(&mut library, dir, "dicts", "basic/basic.mdx").id;
    library.rename(id, "Mine").unwrap();
    library.set_allow_scripts(id, true).unwrap();
    library.move_dictionary(id, 0).unwrap();
    let info = current(&library, id);
    (library, info)
}

/// The settings the startup check and re-locating must keep.
fn settings(info: &DictionaryInfo) -> (String, u32, bool, bool) {
    (info.title.clone(), info.position, info.enabled, info.allow_scripts)
}

#[test]
fn the_startup_check_leaves_unchanged_files_alone() {
    let dir = tempfile::tempdir().unwrap();
    let (mut library, basic) = library_with_a_copy(dir.path());
    add(&mut library, "encrypted/encrypted.mdx");
    let before = library.dictionaries().unwrap();

    assert_eq!(library.check_files().unwrap(), []);
    assert_eq!(library.dictionaries().unwrap(), before);
    assert_eq!(current(&library, basic.id).status, Status::Ready);
    assert_eq!(search_all(&library, "bank"), ["bank"]);
}

#[test]
fn a_changed_file_is_reindexed_with_its_settings_kept() {
    let dir = tempfile::tempdir().unwrap();
    let (mut library, basic) = library_with_a_copy(dir.path());
    library.set_enabled(basic.id, false).unwrap();
    let basic = current(&library, basic.id);
    // Another dictionary's content under the same name: size and time change.
    fs::copy(fixture("untitled/untitled.mdx"), &basic.path).unwrap();

    let changed = library.check_files().unwrap();
    assert_eq!(changed.len(), 1);
    assert_eq!((changed[0].id, &changed[0].status), (basic.id, &Status::Indexing));
    assert_eq!(settings(&changed[0]), settings(&basic));

    index_all(&library);
    let reindexed = current(&library, basic.id);
    assert_eq!(reindexed.status, Status::Ready);
    assert_eq!(settings(&reindexed), settings(&basic));
    assert_eq!(reindexed.headword_count, 1);
    let meta = fs::metadata(&basic.path).unwrap();
    let file = reindexed.file.unwrap();
    assert_eq!((file.size, file.modified), (meta.len(), meta.modified().unwrap()));
}

#[test]
fn a_changed_file_is_not_searchable_until_reindexed() {
    let dir = tempfile::tempdir().unwrap();
    let (mut library, basic) = library_with_a_copy(dir.path());
    fs::copy(fixture("untitled/untitled.mdx"), &basic.path).unwrap();

    library.check_files().unwrap();
    assert_eq!(search_all(&library, "bank"), [] as [&str; 0]);
    assert_eq!(search_all(&library, "nameless"), ["nameless"], "only untitled's own copy");
    index_all(&library);
    assert_eq!(search_all(&library, "bank"), [] as [&str; 0]);
    assert_eq!(section_ids(&library, "nameless")[0], basic.id, "the new content, first in order");
}

#[test]
fn a_file_with_only_a_new_modification_time_counts_as_changed() {
    let dir = tempfile::tempdir().unwrap();
    let (mut library, basic) = library_with_a_copy(dir.path());
    let file = fs::File::options().write(true).open(&basic.path).unwrap();
    file.set_modified(basic.file.unwrap().modified + Duration::from_secs(60)).unwrap();
    drop(file);

    let changed = library.check_files().unwrap();
    assert_eq!(changed.iter().map(|d| d.id).collect::<Vec<_>>(), [basic.id]);
    index_all(&library);
    assert_eq!(current(&library, basic.id).headword_count, basic.headword_count);
}

#[test]
fn details_report_the_files_and_what_they_declare() {
    let (_dir, mut library) = new_library();
    let multi = add(&mut library, "multivolume/multi.mdx");
    let details = library.details(multi.id).unwrap();
    assert_eq!(details.info, multi);
    assert_eq!(details.unreadable, None);
    assert_eq!(details.file.map(|f| f.size), Some(fs::metadata(&multi.path).unwrap().len()));
    let declared = details.declared.expect("declared details");
    assert_eq!(declared.format, "MDict 2.0");
    let volume = |name: &str| {
        let path = multi.path.with_file_name(name);
        CompanionFile { size: Some(fs::metadata(&path).unwrap().len()), path }
    };
    assert_eq!(details.companions, [volume("multi.mdd"), volume("multi.1.mdd")]);

    let basic = add(&mut library, "basic/basic.mdx");
    let details = library.details(basic.id).unwrap();
    assert_eq!(details.description.as_deref(), Some("Fixture for ultra-dict automated tests."));

    let unknown = library.details(DictionaryId::from_raw(999)).unwrap_err();
    assert_eq!(unknown.to_string(), "no dictionary with id 999 in the library");
}

#[test]
fn details_of_a_missing_file_are_the_library_s_alone() {
    let dir = tempfile::tempdir().unwrap();
    let (mut library, basic) = library_with_a_copy(dir.path());
    fs::remove_file(&basic.path).unwrap();
    library.check_files().unwrap();

    let details = library.details(basic.id).unwrap();
    assert_eq!(details.info.status, Status::Missing);
    assert_eq!(details.file, None);
    assert_eq!(details.declared, None);
    assert_eq!(details.description, None);
    assert_eq!(details.companions, []);
    assert_eq!(details.unreadable.as_deref(), Some("file not found"));
}

#[test]
fn a_missing_file_gets_status_missing() {
    let dir = tempfile::tempdir().unwrap();
    let (mut library, basic) = library_with_a_copy(dir.path());
    fs::remove_file(&basic.path).unwrap();

    let changed = library.check_files().unwrap();
    let missing = current(&library, basic.id);
    assert_eq!(changed, std::slice::from_ref(&missing));
    assert_eq!(missing.status, Status::Missing);
    assert_eq!(missing.headword_count, 0);
    assert_eq!(missing.path, basic.path);
    assert_eq!(settings(&missing), settings(&basic));
    assert_eq!(search_all(&library, "bank"), [] as [&str; 0]);
    assert_eq!(section_ids(&library, "go"), []);
    assert_eq!(resource(&library, &missing, "basic.css"), None);

    // Still missing next time: nothing more to change, and it persists.
    assert_eq!(library.check_files().unwrap(), []);
    drop(library);
    let reopened = Library::open(&dir.path().join("library.sqlite3")).unwrap();
    assert_eq!(current(&reopened, basic.id).status, Status::Missing);
}

#[test]
fn a_missing_file_that_is_back_is_reindexed() {
    let dir = tempfile::tempdir().unwrap();
    let (mut library, basic) = library_with_a_copy(dir.path());
    let aside = dir.path().join("aside.mdx");
    fs::rename(&basic.path, &aside).unwrap();
    library.check_files().unwrap();
    fs::rename(&aside, &basic.path).unwrap();

    let changed = library.check_files().unwrap();
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0].status, Status::Indexing);
    index_all(&library);
    let back = current(&library, basic.id);
    assert_eq!(back.status, Status::Ready);
    assert_eq!(settings(&back), settings(&basic));
    assert_eq!(search_all(&library, "bank"), ["bank"]);
}

#[test]
fn a_failed_dictionary_whose_file_changed_is_tried_again() {
    let dir = tempfile::tempdir().unwrap();
    let mut library = Library::open(&dir.path().join("library.sqlite3")).unwrap();
    let path = dir.path().join("dict.mdx");
    fs::copy(fixture("damaged/damaged.mdx"), &path).unwrap();
    let failed = add_path(&mut library, &path);
    assert!(matches!(failed.status, Status::Error(_)), "{:?}", failed.status);

    fs::copy(fixture("basic/basic.mdx"), &path).unwrap();
    library.check_files().unwrap();
    index_all(&library);
    assert_eq!(current(&library, failed.id).status, Status::Ready);
}

#[test]
fn the_startup_check_leaves_waiting_and_stopped_dictionaries_alone() {
    let dir = tempfile::tempdir().unwrap();
    let (mut library, basic) = library_with_a_copy(dir.path());
    let untitled = library.dictionaries().unwrap()[1].id;
    library.reindex(basic.id).unwrap();
    library.reindex(untitled).unwrap();
    library.cancel_indexing(untitled).unwrap();
    fs::copy(fixture("untitled/untitled.mdx"), &basic.path).unwrap();

    assert_eq!(library.check_files().unwrap(), []);
    assert_eq!(current(&library, basic.id).status, Status::Indexing);
    assert_eq!(current(&library, untitled).status, Status::NeedsReindex);
}

#[test]
fn relocating_a_missing_dictionary_keeps_its_settings() {
    let dir = tempfile::tempdir().unwrap();
    let (library, basic) = library_with_a_copy(dir.path());
    // Moved while the app isn't running (it holds the open files).
    drop(library);
    let moved = dir.path().join("moved");
    fs::rename(dir.path().join("dicts"), &moved).unwrap();
    let mut library = Library::open(&dir.path().join("library.sqlite3")).unwrap();
    library.check_files().unwrap();

    let relocating = library.relocate(basic.id, &moved.join("./basic.mdx")).unwrap();
    assert_eq!(relocating.status, Status::Indexing);
    assert_eq!(relocating.path, dunce::canonicalize(moved.join("basic.mdx")).unwrap());
    index_all(&library);

    let relocated = current(&library, basic.id);
    assert_eq!(relocated.status, Status::Ready);
    assert_eq!(settings(&relocated), settings(&basic));
    assert_eq!(relocated.headword_count, basic.headword_count);
    assert_eq!(search_all(&library, "bank"), ["bank"]);
    assert_eq!(section_ids(&library, "go"), [basic.id]);
    assert!(resource(&library, &relocated, "basic.css").is_some(), "the .mdd beside the new file");
    assert_eq!(library.check_files().unwrap(), [], "the new file is the one on record");
}

#[test]
fn relocating_to_a_file_already_in_the_library_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let (mut library, basic) = library_with_a_copy(dir.path());
    fs::remove_file(&basic.path).unwrap();
    library.check_files().unwrap();

    let other = dunce::canonicalize(fixture("untitled/untitled.mdx")).unwrap();
    let error = library.relocate(basic.id, &other).unwrap_err();
    assert_eq!(
        error.to_string(),
        format!("{} is already in the library as \"untitled\"", other.display())
    );
    assert_eq!(current(&library, basic.id).status, Status::Missing, "unchanged");
}

#[test]
fn relocating_an_unknown_dictionary_is_an_error() {
    let (_dir, mut library) = new_library();
    let error = library
        .relocate(DictionaryId::from_raw(5), &fixture("basic/basic.mdx"))
        .unwrap_err();
    assert_eq!(error.to_string(), "no dictionary with id 5 in the library");
    assert_eq!(library.dictionaries().unwrap(), []);
}

#[test]
fn lookups_are_listed_most_recent_first() {
    let (_dir, mut library) = new_library();
    assert!(library.recent_lookups(10).unwrap().is_empty());
    for word in ["go", "bank", "Polish"] {
        library.record_lookup(word).unwrap();
    }
    assert_eq!(library.recent_lookups(10).unwrap(), ["Polish", "bank", "go"]);
    assert_eq!(library.recent_lookups(2).unwrap(), ["Polish", "bank"], "limited");
}

#[test]
fn looking_a_word_up_again_moves_it_to_the_top() {
    let (_dir, mut library) = new_library();
    for word in ["go", "bank", "go", "polish", "Polish"] {
        library.record_lookup(word).unwrap();
    }
    // Spellings are distinct lookups; the same spelling is listed once.
    assert_eq!(library.recent_lookups(10).unwrap(), ["Polish", "polish", "go", "bank"]);
}

#[test]
fn an_empty_lookup_is_not_recorded() {
    let (_dir, mut library) = new_library();
    library.record_lookup("").unwrap();
    assert!(library.recent_lookups(10).unwrap().is_empty());
}

#[test]
fn history_keeps_only_the_newest_lookups() {
    let (_dir, mut library) = new_library();
    for n in 0..MAX_HISTORY + 5 {
        library.record_lookup(&format!("word{n}")).unwrap();
    }
    let recent = library.recent_lookups(usize::MAX).unwrap();
    assert_eq!(recent.len(), MAX_HISTORY);
    assert_eq!(recent[0], format!("word{}", MAX_HISTORY + 4));
    assert_eq!(recent[MAX_HISTORY - 1], "word5", "the oldest five are forgotten");
}

#[test]
fn a_dsl_dictionary_is_indexed_searched_and_read() {
    let (_dir, mut library) = new_library();
    let dsl = add(&mut library, "dsl/basic.dsl");
    assert_eq!(dsl.status, Status::Ready);
    assert_eq!(dsl.title, "Basic DSL Test");
    assert_eq!(dsl.headword_count, 6);

    assert_eq!(search_all(&library, "b"), ["bank"]);
    assert_eq!(search_all(&library, "resume"), ["résumé"]);
    assert_eq!(search_all(&library, "fish"), ["fish (n.)"]);

    let article = library.article("apple").unwrap();
    assert_eq!(article.sections[0].dictionary_title, "Basic DSL Test");
    let apple = &entries(&library, "apple")[0];
    assert!(
        apple.contains(r#"<div class="dsl-headword">apple</div><div class="dsl-m1">1) <b>яблоко</b></div>"#),
        "{apple}"
    );
    let banks = entries(&library, "bank");
    assert_eq!(banks.len(), 2);
    assert!(banks[0].contains("берег реки") && banks[1].contains("банк"), "{banks:?}");
}

#[test]
fn a_folder_scan_finds_dsl_dictionaries_beside_mdict_ones() {
    let dir = tempfile::tempdir().unwrap();
    let dicts = dir.path().join("dicts");
    fs::create_dir_all(&dicts).unwrap();
    fs::copy(fixture("dsl/basic.dsl"), dicts.join("en-ru.dsl")).unwrap();
    fs::copy(fixture("untitled/untitled.mdx"), dicts.join("untitled.mdx")).unwrap();
    fs::write(dicts.join("en-ru.dsl.bak"), "not a dictionary").unwrap();

    let mut library = Library::open(&dir.path().join("library.sqlite3")).unwrap();
    let scan = add_folder(&mut library, &dicts);
    let titles: Vec<&str> = scan.added.iter().map(|d| d.title.as_str()).collect();
    assert_eq!(titles, ["Basic DSL Test", "untitled"]);
    assert!(scan.added.iter().all(|d| d.status == Status::Ready), "{:?}", scan.added);
}

/// The heading of the first section of `word`'s article.
fn heading(library: &Library, word: &str) -> String {
    let entry = &entries(library, word)[0];
    let start = entry.find(r#"<div class="dsl-headword">"#).expect("a DSL heading") + 26;
    entry[start..start + entry[start..].find("</div>").unwrap()].to_owned()
}

#[test]
fn every_spelling_a_dsl_card_declares_is_found() {
    let (_dir, mut library) = new_library();
    let dsl = add(&mut library, "dsl/headwords.dsl");
    // colour, color; abjure; car, automobile; car park; tea; 16 of the 32
    // spellings of a(b)(c)(d)(e)(f).
    assert_eq!(dsl.headword_count, 2 + 1 + 2 + 1 + 1 + 16);

    assert_eq!(search_all(&library, "colo"), ["color", "colour"]);
    assert_eq!(heading(&library, "color"), "colo(u)r");
    assert_eq!(entries(&library, "colour"), entries(&library, "color"));

    assert_eq!(search_all(&library, "abjure"), ["abjure"]);
    assert_eq!(search_all(&library, "to"), [] as [&str; 0], "the unsorted part isn't looked up");
    assert_eq!(heading(&library, "abjure"), "to abjure");

    assert_eq!(entries(&library, "automobile"), entries(&library, "car"));
    let car = &entries(&library, "car")[0];
    assert!(car.contains("автомобиль") && car.contains("see also: garage"), "{car}");
    assert!(!car.contains("автостоянка"), "the subentry is not part of its card: {car}");

    assert_eq!(search_all(&library, "car "), ["car park"]);
    let park = &entries(&library, "car park")[0];
    assert_eq!(heading(&library, "car park"), "car park");
    assert!(park.contains("автостоянка"), "{park}");
    assert!(!park.contains("автомобиль") && !park.contains("garage"), "only the subentry's block: {park}");

    assert_eq!(search_all(&library, "tea"), ["tea"]);
    let tea = &entries(&library, "tea")[0];
    assert!(tea.contains("чай") && tea.contains("напиток"), "{tea}");
    assert!(!tea.contains("check this") && !tea.contains("comment") && !tea.contains("editor"), "{tea}");
}

#[test]
fn a_dsl_card_renders_its_markup_even_when_misnested() {
    let (_dir, mut library) = new_library();
    add(&mut library, "dsl/markup.dsl");
    let cat = &entries(&library, "cat")[0];
    for expected in [
        r#"<div class="dsl-m1"><b>1.</b> <span class="dsl-p" title="noun">n</span> <span class="dsl-t">[kæt]</span> "#,
        r#"<a class="dsl-sound" href="sound://cat.wav" title="cat.wav">"#,
        // [/c] closes the [i] opened inside it, and reopens it after.
        concat!(
            r#"<div class="dsl-m2"><span class="dsl-trn"><span style="color:red">кот, <i>кошка</i></span>"#,
            r#"<i> (domestic)</i></span></div>"#,
        ),
        r#"<span class="dsl-ex"><span lang="en">The cat sat.</span></span>"#,
        r#"<a class="dsl-ref" href="entry://dog">dog</a>, <a class="dsl-ref" href="entry://hot%20dog">hot dog</a>"#,
        r#"<img class="dsl-picture" src="cat.png" alt=""> <span class="dsl-url">https://example.com/cat</span>"#,
    ] {
        assert!(cat.contains(expected), "{expected}\nnot in\n{cat}");
    }
    assert!(cat.contains(".dsl-ex") && cat.contains("prefers-color-scheme: dark"), "the stylesheet: {cat}");
}

#[test]
fn dsl_labels_are_explained_by_the_abbreviations_file_as_it_is_now() {
    let dir = tempfile::tempdir().unwrap();
    let mut library = Library::open(&dir.path().join("library.sqlite3")).unwrap();
    let dsl = add_copy(&mut library, dir.path(), "dicts", "dsl/markup.dsl");
    let abbreviations = dsl.path.with_file_name("markup_abrv.dsl");
    let companions: Vec<PathBuf> = library.details(dsl.id).unwrap().companions.into_iter().map(|c| c.path).collect();
    assert_eq!(companions[0], abbreviations);
    assert!(entries(&library, "cat")[0].contains(r#"<span class="dsl-p" title="noun">n</span>"#));

    // No reindex: the next article reads the changed file.
    fs::write(&abbreviations, dsl_file("n\n\tnoun (changed)\n")).unwrap();
    assert!(entries(&library, "cat")[0].contains(r#"<span class="dsl-p" title="noun (changed)">n</span>"#));
    fs::remove_file(&abbreviations).unwrap();
    assert!(entries(&library, "cat")[0].contains(r#"<span class="dsl-p">n</span>"#));
    let companions = library.details(dsl.id).unwrap().companions;
    assert!(companions.iter().all(|c| c.path != abbreviations), "{companions:?}");
}

#[test]
fn dsl_details_show_the_annotation_languages_and_companion_files() {
    let dir = tempfile::tempdir().unwrap();
    let mut library = Library::open(&dir.path().join("library.sqlite3")).unwrap();
    let dsl = add_copy(&mut library, dir.path(), "dicts", "dsl/markup.dsl");
    let details = library.details(dsl.id).unwrap();
    assert_eq!(
        details.description.as_deref(),
        Some("Cats &amp; dogs, &lt;b&gt;not bold&lt;/b&gt;.<br>Вторая строка."),
        "the directive left out, the text escaped"
    );
    let declared = details.declared.unwrap();
    assert_eq!(declared.format, "DSL");
    assert_eq!(declared.encoding.as_deref(), Some("UTF-16LE"));
    assert_eq!(
        declared.other,
        [
            ("INDEX_LANGUAGE".to_owned(), "English".to_owned()),
            ("CONTENTS_LANGUAGE".to_owned(), "Russian".to_owned())
        ]
    );
    let annotation = dsl.path.with_file_name("markup.ann");
    let companions: Vec<PathBuf> = details.companions.into_iter().map(|c| c.path).collect();
    assert_eq!(
        companions,
        [
            dsl.path.with_file_name("markup_abrv.dsl"),
            annotation.clone(),
            dsl.path.with_file_name("markup-icon.png")
        ]
    );

    // No reindex: the details read the changed file.
    fs::write(&annotation, "Changed.").unwrap();
    assert_eq!(library.details(dsl.id).unwrap().description.as_deref(), Some("Changed."));
    fs::remove_file(&annotation).unwrap();
    assert_eq!(library.details(dsl.id).unwrap().description, None);
}

#[test]
fn a_folder_scan_skips_dsl_abbreviation_files() {
    let dir = tempfile::tempdir().unwrap();
    let dicts = dir.path().join("dicts");
    fs::create_dir_all(&dicts).unwrap();
    for name in ["markup.dsl", "markup_abrv.dsl"] {
        fs::copy(fixture(&format!("dsl/{name}")), dicts.join(name)).unwrap();
    }
    fs::copy(fixture("dsl/markup_abrv.dsl"), dicts.join("other_ABRV.dsl.dz")).unwrap();

    let mut library = Library::open(&dir.path().join("library.sqlite3")).unwrap();
    let scan = add_folder(&mut library, &dicts);
    let files: Vec<_> = scan.added.iter().map(|d| d.path.file_name().unwrap().to_owned()).collect();
    assert_eq!(files, ["markup.dsl"]);
}

#[test]
fn dsl_pictures_and_sounds_come_from_the_resource_archive_or_folder() {
    let (_dir, mut library) = new_library();
    for (rel, companion) in [
        ("dsl-resources/zipped.dsl", "zipped.dsl.files.zip"),
        ("dsl-resources/foldered.dsl.dz", "foldered.dsl.dz.files"),
    ] {
        let dsl = add(&mut library, rel);
        let png = library.resource(dsl.id, "cat.png").unwrap().unwrap_or_else(|| panic!("{rel}: cat.png"));
        assert!(png.bytes.starts_with(b"\x89PNG"), "{rel}");
        assert_eq!(png.content_type, "image/png");
        let wav = library.resource(dsl.id, "sounds/cat.wav").unwrap().unwrap_or_else(|| panic!("{rel}: cat.wav"));
        assert!(wav.bytes.starts_with(b"RIFF"), "{rel}");
        assert_eq!(wav.content_type, "audio/wav");
        assert_eq!(library.resource(dsl.id, "/cat.png").unwrap().map(|r| r.bytes), Some(png.bytes), "{rel}");
        assert!(library.resource(dsl.id, "missing.wav").unwrap().is_none(), "{rel}");
        assert!(library.resource(dsl.id, "../dsl/basic.dsl").unwrap().is_none(), "{rel}");
        let companions: Vec<PathBuf> = library.details(dsl.id).unwrap().companions.into_iter().map(|c| c.path).collect();
        assert_eq!(companions, [dsl.path.with_file_name(companion)], "{rel}");
    }
}

#[test]
fn dictionaries_show_the_icon_shipped_with_them() {
    let (_dir, mut library) = new_library();
    for (rel, icon, content_type) in [
        ("icon/icon.mdx", "icon/icon.bmp", "image/bmp"),
        ("dsl/markup.dsl", "dsl/markup-icon.png", "image/png"),
        ("dsl/headwords.dsl", "dsl/headwords.png", "image/png"),
    ] {
        let dict = add(&mut library, rel);
        assert!(dict.has_icon, "{rel}");
        let served = library.icon(dict.id).unwrap().unwrap_or_else(|| panic!("{rel}: no icon"));
        assert_eq!(served.bytes, fs::read(fixture(icon)).unwrap(), "{rel}");
        assert_eq!(served.content_type, content_type, "{rel}");
    }
    let markup = library.dictionaries().unwrap().into_iter().find(|d| d.title == "Markup DSL Test").unwrap();
    let companions: Vec<PathBuf> = library.details(markup.id).unwrap().companions.into_iter().map(|c| c.path).collect();
    assert!(companions.contains(&markup.path.with_file_name("markup-icon.png")), "{companions:?}");

    for rel in ["basic/basic.mdx", "dsl/basic.dsl"] {
        let dict = add(&mut library, rel);
        assert!(!dict.has_icon, "{rel}");
        assert!(library.icon(dict.id).unwrap().is_none(), "{rel}");
    }
}

#[test]
fn a_dsl_icon_file_outside_the_dictionarys_folder_is_ignored() {
    let dir = tempfile::tempdir().unwrap();
    let dicts = dir.path().join("dicts");
    fs::create_dir_all(&dicts).unwrap();
    fs::copy(fixture("dsl/headwords.png"), dir.path().join("outside.png")).unwrap();
    fs::write(dicts.join("x.dsl"), dsl_file("#ICON_FILE\t\"../outside.png\"\n\nword\n\tслово\n")).unwrap();
    let mut library = Library::open(&dir.path().join("library.sqlite3")).unwrap();
    let dict = add_path(&mut library, &dicts.join("x.dsl"));
    assert!(!dict.has_icon);
}

#[test]
fn a_newly_added_icon_appears_after_reindexing() {
    let dir = tempfile::tempdir().unwrap();
    let mut library = Library::open(&dir.path().join("library.sqlite3")).unwrap();
    let dict = add_copy(&mut library, dir.path(), "dicts", "untitled/untitled.mdx");
    assert!(!dict.has_icon);
    fs::copy(fixture("icon/icon.bmp"), dict.path.with_file_name("untitled.bmp")).unwrap();
    assert!(!current(&library, dict.id).has_icon, "not until it is reindexed");
    library.reindex(dict.id).unwrap();
    index_all(&library);
    assert!(current(&library, dict.id).has_icon);
    assert_eq!(library.icon(dict.id).unwrap().unwrap().content_type, "image/bmp");
}

#[test]
fn a_compressed_dsl_dictionary_is_indexed_searched_and_read() {
    let (_dir, mut library) = new_library();
    let dsl = add(&mut library, "dsl-dz/basic.dsl.dz");
    assert_eq!(dsl.status, Status::Ready);
    assert_eq!(dsl.title, "Basic DSL Test");
    assert_eq!(dsl.headword_count, 6);
    assert_eq!(search_all(&library, "fish"), ["fish (n.)"]);
    assert!(entries(&library, "résumé")[0].contains("резюме"));
    let banks = entries(&library, "bank");
    assert!(banks[0].contains("берег реки") && banks[1].contains("банк"), "{banks:?}");
    let details = library.details(dsl.id).unwrap();
    assert_eq!(details.declared.unwrap().format, "DSL (dictzip)");
}

#[test]
fn a_folder_scan_takes_the_compressed_copy_of_a_dsl_dictionary_found_both_ways() {
    let dir = tempfile::tempdir().unwrap();
    let dicts = dir.path().join("dicts");
    fs::create_dir_all(&dicts).unwrap();
    fs::copy(fixture("dsl/basic.dsl"), dicts.join("en-ru.dsl")).unwrap();
    fs::copy(fixture("dsl-dz/basic.dsl.dz"), dicts.join("en-ru.dsl.dz")).unwrap();
    fs::copy(fixture("dsl/basic.dsl"), dicts.join("only-plain.dsl")).unwrap();

    let mut library = Library::open(&dir.path().join("library.sqlite3")).unwrap();
    let scan = add_folder(&mut library, &dicts);
    let files: Vec<_> = scan.added.iter().map(|d| d.path.file_name().unwrap().to_owned()).collect();
    assert_eq!(files, ["en-ru.dsl.dz", "only-plain.dsl"]);
}

/// `text` as a UTF-16LE DSL file with its byte-order mark.
fn dsl_file(text: &str) -> Vec<u8> {
    let mut bytes = vec![0xFF, 0xFE];
    bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
    bytes
}

#[test]
fn the_startup_check_reindexes_a_changed_dsl_file_and_marks_a_deleted_one_missing() {
    let dir = tempfile::tempdir().unwrap();
    let mut library = Library::open(&dir.path().join("library.sqlite3")).unwrap();
    let dsl = add_copy(&mut library, dir.path(), "dicts", "dsl/basic.dsl");
    fs::write(&dsl.path, dsl_file("#NAME\t\"Changed\"\n\npear\n\t[m1]груша[/m]\n")).unwrap();

    let changed = library.check_files().unwrap();
    assert_eq!(changed.iter().map(|d| (d.id, &d.status)).collect::<Vec<_>>(), [(dsl.id, &Status::Indexing)]);
    index_all(&library);
    assert_eq!(search_all(&library, "pear"), ["pear"]);
    assert_eq!(search_all(&library, "apple"), [] as [&str; 0]);
    assert!(entries(&library, "pear")[0].contains("груша"));

    fs::remove_file(&dsl.path).unwrap();
    library.check_files().unwrap();
    assert_eq!(current(&library, dsl.id).status, Status::Missing);
    assert_eq!(search_all(&library, "pear"), [] as [&str; 0]);
}

#[test]
fn a_missing_dsl_dictionary_can_be_relocated() {
    let dir = tempfile::tempdir().unwrap();
    let mut library = Library::open(&dir.path().join("library.sqlite3")).unwrap();
    let dsl = add_copy(&mut library, dir.path(), "dicts", "dsl/basic.dsl");
    library.rename(dsl.id, "Mine").unwrap();
    let dsl = current(&library, dsl.id);
    let moved = dir.path().join("moved.dsl");
    fs::rename(&dsl.path, &moved).unwrap();
    library.check_files().unwrap();
    assert_eq!(current(&library, dsl.id).status, Status::Missing);

    library.relocate(dsl.id, &moved).unwrap();
    index_all(&library);
    let relocated = current(&library, dsl.id);
    assert_eq!(relocated.status, Status::Ready);
    assert_eq!(settings(&relocated), settings(&dsl));
    assert!(entries(&library, "apple")[0].contains("яблоко"));
}

// --- Lingvo sound archives -----------------------------------------------

/// The number of samples in a 16-bit mono WAV, checking it is one.
fn wav_samples(bytes: &[u8]) -> usize {
    assert!(bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WAVE", "a WAV");
    assert_eq!(u16::from_le_bytes([bytes[22], bytes[23]]), 1, "mono");
    (bytes.len() - 44) / 2
}

#[test]
fn a_sound_archive_is_indexed_searched_and_opened() {
    let (_dir, mut library) = new_library();
    let lsa = add(&mut library, "lsa/tones.lsa");
    assert_eq!(lsa.status, Status::Ready);
    assert_eq!(lsa.title, "tones", "the file name without .lsa");
    assert_eq!(lsa.headword_count, 5);

    assert_eq!(search_all(&library, "mid"), ["Mid"]);
    assert_eq!(search_all(&library, "last"), ["last word"]);

    let article = library.article("Mid").unwrap();
    assert_eq!(article.sections.len(), 1);
    assert_eq!(article.sections[0].dictionary_id, lsa.id);
    assert_eq!(article.sections[0].dictionary_title, "tones");
    let entry = &entries(&library, "Mid")[0];
    assert!(entry.contains(r#"href="sound://Mid.wav""#), "{entry}");
    assert!(entry.contains(r#"<span class="lsa-name">Mid</span>"#), "{entry}");
}

#[test]
fn a_sound_archives_sounds_are_served_as_wav_whatever_the_case_or_extension() {
    let (_dir, mut library) = new_library();
    let lsa = add(&mut library, "lsa/tones.lsa");
    let mid = resource(&library, &lsa, "Mid.wav").expect("Mid.wav");
    assert_eq!(mid.content_type, "audio/wav");
    assert_eq!(wav_samples(&mid.bytes), 6000);
    for path in ["mid", "MID.ogg", "mid.mp3", "Mid.spx"] {
        let same = resource(&library, &lsa, path).unwrap_or_else(|| panic!("{path}"));
        assert_eq!(same.content_type, "audio/wav", "{path}");
        assert_eq!(same.bytes, mid.bytes, "{path}");
    }
    assert_eq!(wav_samples(&resource(&library, &lsa, "last word.wav").unwrap().bytes), 3000);
    assert_eq!(resource(&library, &lsa, "nope.wav"), None);
}

#[test]
fn a_folder_scan_finds_sound_archives_beside_dictionaries() {
    let dir = tempfile::tempdir().unwrap();
    let dicts = dir.path().join("dicts");
    fs::create_dir_all(dicts.join("sound")).unwrap();
    fs::copy(fixture("dsl/basic.dsl"), dicts.join("en-ru.dsl")).unwrap();
    fs::copy(fixture("lsa/tones.lsa"), dicts.join("sound/En.lsa")).unwrap();

    let mut library = Library::open(&dir.path().join("library.sqlite3")).unwrap();
    let scan = add_folder(&mut library, &dicts);
    let titles: Vec<&str> = scan.added.iter().map(|d| d.title.as_str()).collect();
    assert_eq!(titles, ["Basic DSL Test", "En"]);
    assert!(scan.added.iter().all(|d| d.status == Status::Ready), "{:?}", scan.added);
}

#[test]
fn a_sound_archive_shows_the_icon_of_the_same_name() {
    let dir = tempfile::tempdir().unwrap();
    let mut library = Library::open(&dir.path().join("library.sqlite3")).unwrap();
    fs::copy(fixture("lsa/tones.lsa"), dir.path().join("tones.lsa")).unwrap();
    fs::copy(fixture("icon/icon.bmp"), dir.path().join("tones.bmp")).unwrap();
    let lsa = add_path(&mut library, &dir.path().join("tones.lsa"));
    assert!(lsa.has_icon);
    assert!(library.icon(lsa.id).unwrap().is_some());
}

#[test]
fn a_sound_archive_s_details_give_its_sounds_rate_and_channels() {
    let (_dir, mut library) = new_library();
    let lsa = add(&mut library, "lsa/tones.lsa");
    let details = library.details(lsa.id).unwrap();
    assert_eq!(details.unreadable, None);
    assert_eq!(details.description, None);
    assert_eq!(details.companions, []);
    let declared = details.declared.expect("declared details");
    assert_eq!(declared.format, "Lingvo sound archive");
    let other: Vec<(&str, &str)> = declared.other.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    assert_eq!(other, [("Sounds", "5"), ("Sample rate", "16000 Hz"), ("Channels", "mono")]);
}

#[test]
fn a_sound_archive_s_details_need_only_its_index_and_stream_headers() {
    // The fixture archive without its audio: the Ogg pages whose granule
    // position is 0, which hold the Vorbis headers, then only the last
    // page, which gives the stream's length.
    let bytes = fs::read(fixture("lsa/tones.lsa")).unwrap();
    let pages = ogg_pages(&bytes);
    let headers = pages.iter().take_while(|page| page.granule == 0).last().unwrap();
    let last = pages.last().unwrap();
    assert!(pages.len() > 4, "audio pages between");
    let mut cut = bytes[..headers.end].to_vec();
    cut.extend(&bytes[last.start..]);

    let dir = tempfile::tempdir().unwrap();
    let mut library = Library::open(&dir.path().join("library.sqlite3")).unwrap();
    let path = dir.path().join("headers.lsa");
    fs::write(&path, &cut).unwrap();
    let lsa = add_path(&mut library, &path);
    assert_eq!(lsa.status, Status::Ready);
    let details = library.details(lsa.id).unwrap();
    assert_eq!(details.unreadable, None);
    let declared = details.declared.expect("declared details");
    let other: Vec<(&str, &str)> = declared.other.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    assert_eq!(other, [("Sounds", "5"), ("Sample rate", "16000 Hz"), ("Channels", "mono")]);
}

/// One Ogg page of an archive: where it starts and ends, and its granule
/// position.
struct OggPage {
    start: usize,
    end: usize,
    granule: u64,
}

/// The Ogg pages of `archive`, in order.
fn ogg_pages(archive: &[u8]) -> Vec<OggPage> {
    let mut start = archive.windows(4).position(|w| w == b"OggS").unwrap();
    let mut pages = Vec::new();
    while archive[start..].starts_with(b"OggS") {
        let segments = usize::from(archive[start + 26]);
        let body: usize = archive[start + 27..start + 27 + segments].iter().map(|&n| usize::from(n)).sum();
        let end = start + 27 + segments + body;
        let granule = u64::from_le_bytes(archive[start + 6..start + 14].try_into().unwrap());
        pages.push(OggPage { start, end, granule });
        start = end;
    }
    pages
}

/// `archive` with a byte of the body of its first page past sample
/// `sample` changed, so that page fails its checksum.
fn damage_page_after(archive: &mut [u8], sample: u64) {
    let page = ogg_pages(archive).into_iter().find(|page| page.granule > sample && page.granule != u64::MAX).unwrap();
    archive[page.end - 10] ^= 0x5A;
}

/// The fixture archive with its index replaced by one sound, `pear.wav`,
/// the stream's first 4,000 samples.
fn one_sound_archive() -> Vec<u8> {
    one_sound_archive_named("pear.wav")
}

/// The fixture archive with its index replaced by one sound, `name`, the
/// stream's first 4,000 samples.
fn one_sound_archive_named(name: &str) -> Vec<u8> {
    let bytes = fs::read(fixture("lsa/tones.lsa")).unwrap();
    let stream = bytes.windows(4).position(|w| w == b"OggS").unwrap();
    let mut archive = vec![b'L', 0, b'9', 0, b'S', 0, b'A', 0, 0xFF];
    archive.extend(1u32.to_le_bytes());
    archive.extend(format!("{name}\r\n").encode_utf16().flat_map(u16::to_le_bytes));
    archive.push(0xFF);
    archive.extend(4000u32.to_le_bytes());
    archive.extend(&bytes[stream..]);
    archive
}

#[test]
fn the_startup_check_reindexes_a_changed_sound_archive_and_marks_a_deleted_one_missing() {
    let dir = tempfile::tempdir().unwrap();
    let mut library = Library::open(&dir.path().join("library.sqlite3")).unwrap();
    let lsa = add_copy(&mut library, dir.path(), "sounds", "lsa/tones.lsa");
    fs::write(&lsa.path, one_sound_archive()).unwrap();

    let changed = library.check_files().unwrap();
    assert_eq!(changed.iter().map(|d| (d.id, &d.status)).collect::<Vec<_>>(), [(lsa.id, &Status::Indexing)]);
    index_all(&library);
    assert_eq!(search_all(&library, "pear"), ["pear"]);
    assert_eq!(search_all(&library, "mid"), [] as [&str; 0]);
    assert_eq!(wav_samples(&resource(&library, &lsa, "pear.wav").unwrap().bytes), 4000);

    fs::remove_file(&lsa.path).unwrap();
    library.check_files().unwrap();
    assert_eq!(current(&library, lsa.id).status, Status::Missing);
    assert_eq!(search_all(&library, "pear"), [] as [&str; 0]);
}

#[test]
fn a_missing_sound_archive_can_be_relocated() {
    let dir = tempfile::tempdir().unwrap();
    let mut library = Library::open(&dir.path().join("library.sqlite3")).unwrap();
    let lsa = add_copy(&mut library, dir.path(), "sounds", "lsa/tones.lsa");
    library.rename(lsa.id, "English sounds").unwrap();
    let lsa = current(&library, lsa.id);
    let moved = dir.path().join("moved.lsa");
    fs::rename(&lsa.path, &moved).unwrap();
    library.check_files().unwrap();
    assert_eq!(current(&library, lsa.id).status, Status::Missing);

    library.relocate(lsa.id, &moved).unwrap();
    index_all(&library);
    let relocated = current(&library, lsa.id);
    assert_eq!(relocated.status, Status::Ready);
    assert_eq!(settings(&relocated), settings(&lsa));
    assert!(resource(&library, &relocated, "Mid.wav").is_some());
}

#[test]
fn a_sound_that_wont_decode_is_missing_and_its_article_unaffected() {
    let dir = tempfile::tempdir().unwrap();
    let mut library = Library::open(&dir.path().join("library.sqlite3")).unwrap();
    // A page inside `Mid.wav` (samples 4,000 to 10,000) damaged: the index
    // and the stream's headers are intact, and so are the other sounds.
    let mut bytes = fs::read(fixture("lsa/tones.lsa")).unwrap();
    damage_page_after(&mut bytes, 6000);
    let path = dir.path().join("damaged.lsa");
    fs::write(&path, bytes).unwrap();

    let lsa = add_path(&mut library, &path);
    assert_eq!(lsa.status, Status::Ready);
    let entry = &entries(&library, "Mid")[0];
    assert!(entry.contains(r#"href="sound://Mid.wav""#), "{entry}");
    assert_eq!(resource(&library, &lsa, "Mid.wav"), None);
    assert_eq!(wav_samples(&resource(&library, &lsa, "low.wav").expect("low.wav").bytes), 4000);
    assert_eq!(wav_samples(&resource(&library, &lsa, "last word.wav").expect("last word.wav").bytes), 3000);
}

#[test]
fn a_damaged_sound_archive_index_ends_in_error_with_its_reason() {
    let dir = tempfile::tempdir().unwrap();
    let mut library = Library::open(&dir.path().join("library.sqlite3")).unwrap();
    let bytes = fs::read(fixture("lsa/tones.lsa")).unwrap();
    let mut absurd_count = bytes.clone();
    absurd_count[9..13].copy_from_slice(&u32::MAX.to_le_bytes());
    let mut no_stream = bytes.clone();
    let stream = bytes.windows(4).position(|w| w == b"OggS").unwrap();
    no_stream[stream] = b'X';
    for (name, damaged, reason) in [
        ("cut.lsa", bytes[..60].to_vec(), "cut short"),
        ("count.lsa", absurd_count, "more than the file can hold"),
        ("stream.lsa", no_stream, "no Ogg stream"),
    ] {
        let path = dir.path().join(name);
        fs::write(&path, damaged).unwrap();
        let info = add_path(&mut library, &path);
        assert!(matches!(&info.status, Status::Error(why) if why.contains(reason)), "{name}: {:?}", info.status);
    }
}

#[test]
fn a_file_that_isnt_a_sound_archive_ends_in_error() {
    let dir = tempfile::tempdir().unwrap();
    let mut library = Library::open(&dir.path().join("library.sqlite3")).unwrap();
    let path = dir.path().join("fake.lsa");
    fs::write(&path, "not an archive").unwrap();
    let info = add_path(&mut library, &path);
    assert!(matches!(&info.status, Status::Error(why) if why.contains("not a Lingvo sound archive")), "{:?}", info.status);
}

// --- Kindle (MOBI) dictionaries -------------------------------------------

/// Each entry's article after the adapter's stylesheet, which every Kindle
/// entry must start with.
fn kindle_articles(entries: &[String]) -> Vec<String> {
    entries
        .iter()
        .map(|entry| {
            let rest = entry.strip_prefix("<style>").unwrap_or_else(|| panic!("no stylesheet first: {entry}"));
            let (_, article) = rest.split_once("</style>").unwrap_or_else(|| panic!("unclosed stylesheet: {entry}"));
            article.to_owned()
        })
        .collect()
}

fn kindle_entries(library: &Library, headword: &str) -> Vec<String> {
    kindle_articles(&entries(library, headword))
}

#[test]
fn a_kindle_dictionary_is_added_and_indexed() {
    let (_dir, mut library) = new_library();
    let info = add(&mut library, "mobi/basic.mobi");
    assert_eq!(info.status, Status::Ready);
    assert_eq!(info.title, "Basic Kindle Test Dictionary");
    assert_eq!(info.headword_count, 5, "every orth entry, homographs included");
}

#[test]
fn a_kindle_dictionary_is_searched_by_prefix() {
    let (_dir, mut library) = new_library();
    add(&mut library, "mobi/basic.mobi");
    assert_eq!(search_all(&library, "ba"), ["bank"]);
    assert_eq!(search_all(&library, "lo"), ["long"]);
    assert_eq!(search_all(&library, "ко"), ["кот"]);
    assert_eq!(search_all(&library, ""), ["apple", "bank", "long", "кот"]);
}

#[test]
fn a_kindle_article_is_read_after_indexing() {
    let (_dir, mut library) = new_library();
    let info = add(&mut library, "mobi/basic.mobi");
    let section = only_section(&library, "кот");
    assert_eq!(section.dictionary_id, info.id);
    assert_eq!(kindle_articles(section.entries.as_deref().unwrap()), ["<div><b>кот</b> a tomcat.</div>"]);
    assert_eq!(kindle_entries(&library, "long"), [format!("<div><b>long</b> {}</div>", "ж".repeat(2100))]);
}

#[test]
fn kindle_homographs_show_as_several_entries_in_index_order() {
    let (_dir, mut library) = new_library();
    add(&mut library, "mobi/basic.mobi");
    assert_eq!(
        kindle_entries(&library, "bank"),
        [
            "<div><b>bank</b> <sup>1</sup> the land beside a river.</div>",
            "<div><b>bank</b> <sup>2</sup> a place that keeps money.</div>",
        ]
    );
}

#[test]
fn a_kindle_articles_scripts_are_dropped_even_with_scripts_allowed() {
    let (_dir, mut library) = new_library();
    let id = add(&mut library, "mobi/markup.mobi").id;
    assert!(library.set_allow_scripts(id, true).unwrap().allow_scripts);
    assert_eq!(
        kindle_entries(&library, "unsafe"),
        ["<div class=\"a\"><b>unsafe</b>  <a>js</a> <img src=\"x.gif\"/></div>"]
    );
}

#[test]
fn a_kindle_index_redirect_is_listed_and_opens_its_target_as_a_redirect() {
    let (_dir, mut library) = new_library();
    add(&mut library, "mobi/redirects.mobi");
    assert_eq!(search_all(&library, "24"), ["24/7"]);
    let section = only_section(&library, "24/7");
    assert_eq!(section.redirect.as_deref(), Some("twenty-four-seven"));
    assert_eq!(
        kindle_articles(section.entries.as_deref().unwrap()),
        ["<div><b>twenty-four-seven</b> all the time.</div>"]
    );
    assert_eq!(only_section(&library, "A").redirect.as_deref(), Some("a"));
}

#[test]
fn a_kindle_redirect_to_a_homograph_shows_every_entry_of_its_key() {
    let (_dir, mut library) = new_library();
    add(&mut library, "mobi/redirects.mobi");
    let section = only_section(&library, "home");
    assert_eq!(section.redirect.as_deref(), Some("house"));
    assert_eq!(
        kindle_articles(section.entries.as_deref().unwrap()),
        [
            "<div><b>house</b> <sup>1</sup> a building to live in.</div>",
            "<div><b>house</b> <sup>2</sup> to give a home to.</div>",
        ]
    );
}

#[test]
fn kindle_redirects_outside_the_index_or_to_their_own_key_are_skipped() {
    let (_dir, mut library) = new_library();
    let info = add(&mut library, "mobi/redirects.mobi");
    assert_eq!(info.status, Status::Ready);
    assert_eq!(info.headword_count, 8, "5 articles and the redirects 24/7, A and home");
    assert!(search_all(&library, "no").is_empty(), "nowhere points past the index");
    let section = only_section(&library, "3-D");
    assert_eq!(section.redirect, None);
    assert_eq!(kindle_articles(section.entries.as_deref().unwrap()), ["<div><b>3-D</b> three-dimensional.</div>"]);
}

#[test]
fn a_kindle_dictionary_is_listed_by_its_exth_title_else_full_name_else_file_name() {
    let (_dir, mut library) = new_library();
    for (rel, title) in [
        ("mobi/basic.mobi", "Basic Kindle Test Dictionary"),
        ("mobi/plain-keys.mobi", "Plain Keys Test"),
        ("mobi/untitled.mobi", "untitled"),
    ] {
        let info = add(&mut library, rel);
        assert_eq!(info.status, Status::Ready, "{rel}");
        assert_eq!(info.title, title, "{rel}");
    }
}

#[test]
fn a_kindle_dictionary_s_details_show_what_it_declares() {
    let (_dir, mut library) = new_library();
    let dict = add(&mut library, "mobi/metadata.mobi");
    let details = library.details(dict.id).unwrap();
    assert_eq!(details.unreadable, None);
    assert_eq!(details.description.as_deref(), Some("A <b>test</b> dictionary."));
    assert_eq!(details.companions, []);
    let declared = details.declared.expect("declared details");
    assert_eq!(declared.format, "Kindle (MOBI)");
    let other: Vec<(&str, &str)> = declared.other.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    assert_eq!(
        other,
        [
            ("Author", "Jane Doe; John Roe"),
            ("Publisher", "Test Press"),
            ("Input language", "en-gb"),
            ("Output language", "ru"),
            ("Creator", "kindlegen (Windows) 2.9.0, build 0730-890adc2"),
        ]
    );
}

#[test]
fn a_kindle_dictionary_s_details_omit_what_it_doesn_t_declare() {
    let (_dir, mut library) = new_library();
    let dict = add(&mut library, "mobi/untitled.mobi");
    let details = library.details(dict.id).unwrap();
    assert_eq!(details.description, None);
    assert_eq!(details.declared.expect("declared details").other, []);
}

#[test]
fn a_kindle_dictionary_shows_the_icon_beside_it_not_its_cover() {
    let dir = tempfile::tempdir().unwrap();
    let mut library = Library::open(&dir.path().join("library.sqlite3")).unwrap();
    // `metadata.mobi` declares a cover (EXTH 201), which is never the icon.
    fs::copy(fixture("mobi/metadata.mobi"), dir.path().join("metadata.mobi")).unwrap();
    let without = add_path(&mut library, &dir.path().join("metadata.mobi"));
    assert!(!without.has_icon);
    assert!(library.icon(without.id).unwrap().is_none());

    fs::copy(fixture("mobi/basic.mobi"), dir.path().join("basic.mobi")).unwrap();
    fs::copy(fixture("icon/icon.bmp"), dir.path().join("basic.bmp")).unwrap();
    let with = add_path(&mut library, &dir.path().join("basic.mobi"));
    assert!(with.has_icon);
    assert_eq!(library.icon(with.id).unwrap().expect("the icon").content_type, "image/bmp");
}

// --- Kindle: HUFF/CDIC, Windows-1252, damaged articles ---------------------

#[test]
fn a_huff_cdic_kindle_dictionary_is_indexed_and_read() {
    let (_dir, mut library) = new_library();
    let info = add(&mut library, "mobi/huff.mobi");
    assert_eq!(info.status, Status::Ready);
    assert_eq!(info.headword_count, 8);
    assert_eq!(search_all(&library, "t"), ["tea"]);
    // Records 2 and 3 start after records that decompress to under 4096
    // bytes.
    assert_eq!(kindle_entries(&library, "wolf"), ["<div><b>wolf</b> a wild animal of the dog family; волк.</div>"]);
    assert_eq!(kindle_entries(&library, "zebra"), ["<div><b>zebra</b> a striped animal; зебра.</div>"]);
    assert_eq!(kindle_entries(&library, "long"), [format!("<div><b>long</b> {}</div>", "ж".repeat(2000))]);
}

#[test]
fn a_windows_1252_kindle_dictionary_is_indexed_and_read() {
    let (_dir, mut library) = new_library();
    let info = add(&mut library, "mobi/cp1252.mobi");
    assert_eq!(info.status, Status::Ready);
    assert_eq!(info.title, "Windows-1252 Test — Café");
    assert_eq!(search_all(&library, "caf"), ["café"]);
    assert_eq!(
        kindle_entries(&library, "café"),
        ["<div><b>café</b> a small restaurant \u{2014} \u{201C}coffee house\u{201D}.</div>"]
    );
}

#[test]
fn a_kindle_article_that_wont_decompress_fails_alone() {
    let (_dir, mut library) = new_library();
    let info = add(&mut library, "mobi/damaged-article.mobi");
    assert_eq!(info.status, Status::Ready);
    assert!(only_section(&library, "broken").entries.is_err());
    assert_eq!(kindle_entries(&library, "apple"), ["<div><b>apple</b> a fruit.</div>"]);
    assert_eq!(kindle_entries(&library, "zebra"), ["<div><b>zebra</b> a striped animal.</div>"]);
}

#[test]
fn kindle_articles_after_a_damaged_huff_record_fail_rather_than_show_wrong_text() {
    // Its second text record won't decompress, so where the later records
    // start is unknown: every article from there on fails alone, its
    // headword still listed.
    let (_dir, mut library) = new_library();
    let info = add(&mut library, "mobi/damaged-huff.mobi");
    assert_eq!(info.status, Status::Ready);
    assert_eq!(search_all(&library, ""), ["apple", "broken", "inside", "zebra"]);
    assert_eq!(kindle_entries(&library, "apple"), ["<div><b>apple</b> a fruit.</div>"]);
    for word in ["broken", "inside", "zebra"] {
        assert!(only_section(&library, word).entries.is_err(), "{word}");
    }
}

// --- Kindle: inflected forms ----------------------------------------------

#[test]
fn kindle_inflected_forms_are_listed_in_search() {
    let (_dir, mut library) = new_library();
    add(&mut library, "mobi/inflections.mobi");
    assert_eq!(search_all(&library, "ra"), ["ran"]);
    assert_eq!(search_all(&library, "run"), ["run", "running", "runs"]);
    assert_eq!(search_all(&library, "hous"), ["house", "houses", "housing"]);
    assert_eq!(search_all(&library, "кошк"), ["кошка", "кошки"]);
}

#[test]
fn a_kindle_inflected_forms_article_is_its_base_entry_as_a_redirect() {
    let (_dir, mut library) = new_library();
    add(&mut library, "mobi/inflections.mobi");
    let ran = only_section(&library, "ran");
    assert_eq!(ran.redirect.as_deref(), Some("run"));
    assert_eq!(kindle_articles(&ran.entries.unwrap()), ["<div><b>run</b> to move fast.</div>"]);

    // A form of both homographs shows both, in index order.
    let houses = only_section(&library, "houses");
    assert_eq!(houses.redirect.as_deref(), Some("house"));
    assert_eq!(
        kindle_articles(&houses.entries.unwrap()),
        [
            "<div><b>house</b> <i>n.</i> a building.</div>",
            "<div><b>house</b> <i>v.</i> to give a home to.</div>",
        ]
    );
}

#[test]
fn a_kindle_word_that_is_also_an_inflected_form_shows_its_own_entries_first() {
    let (_dir, mut library) = new_library();
    add(&mut library, "mobi/inflections.mobi");
    let left = only_section(&library, "left");
    assert_eq!(left.redirect, None, "some entries are its own");
    assert_eq!(
        kindle_articles(&left.entries.unwrap()),
        ["<div><b>left</b> <i>adj.</i> on the west side.</div>", "<div><b>leave</b> to go away.</div>"]
    );
}

#[test]
fn hover_lookup_of_a_kindle_inflected_form_finds_its_base_entry() {
    let (_dir, mut library) = new_library();
    add(&mut library, "mobi/inflections.mobi");
    let found = library.hover_article("Ran").unwrap().expect("ran");
    assert_eq!(found.headword, "ran");
    assert_eq!(found.section.redirect.as_deref(), Some("run"));
    assert_eq!(kindle_articles(&found.section.entries.unwrap()), ["<div><b>run</b> to move fast.</div>"]);
}

#[test]
fn a_failed_kindle_inflection_rule_drops_only_its_form() {
    let (_dir, mut library) = new_library();
    let info = add(&mut library, "mobi/inflections.mobi");
    assert_eq!(info.status, Status::Ready);
    // 8 entries and 11 forms: run's 3 of its 7 rules, кошка's 1 of 3.
    assert_eq!(info.headword_count, 19);
    assert_eq!(search_all(&library, "кош"), ["кошка", "кошки"]);
}

// --- Sounds falling back to archives -------------------------------------

#[test]
fn a_sound_its_dictionary_lacks_is_served_from_an_archive() {
    let (_dir, mut library) = new_library();
    let dsl = add(&mut library, "dsl-sounds/sounds.dsl");
    let lsa = add(&mut library, "lsa/tones.lsa");

    let sound = resource(&library, &dsl, "High.wav").expect("High.wav from the archive");
    assert_eq!(sound.content_type, "audio/wav");
    assert_eq!(sound, resource(&library, &lsa, "high.wav").unwrap());
    assert_eq!(wav_samples(&sound.bytes), 5000);
}

#[test]
fn a_dictionarys_own_sound_wins_over_an_archives() {
    let (_dir, mut library) = new_library();
    let dsl = add(&mut library, "dsl-sounds/sounds.dsl");
    add(&mut library, "lsa/tones.lsa");
    let own = resource(&library, &dsl, "low.wav").expect("low.wav");
    assert_eq!(own.bytes, fs::read(fixture("dsl-sounds/low.wav")).unwrap(), "the loose file beside it");
}

#[test]
fn mdict_sounds_fall_back_to_archives_too() {
    let (_dir, mut library) = new_library();
    let basic = add(&mut library, "basic/basic.mdx");
    add(&mut library, "lsa/tones.lsa");
    assert_eq!(wav_samples(&resource(&library, &basic, "Mid.wav").expect("Mid.wav").bytes), 6000);
    let own = resource(&library, &basic, "hello.wav").expect("its own hello.wav");
    assert_eq!(u16::from_le_bytes([own.bytes[34], own.bytes[35]]), 8, "the 8-bit sound in its .mdd");
}

#[test]
fn archive_sounds_are_matched_regardless_of_case_or_audio_extension() {
    let (_dir, mut library) = new_library();
    let dsl = add(&mut library, "dsl-sounds/sounds.dsl");
    add(&mut library, "lsa/tones.lsa");
    let high = resource(&library, &dsl, "High.wav").unwrap();
    for path in ["high.wav", "HIGH.OGG", "high.mp3", "High.spx", "/high.ogg"] {
        assert_eq!(resource(&library, &dsl, path).as_ref(), Some(&high), "{path}");
    }
}

#[test]
fn only_bare_audio_file_names_fall_back_to_archives() {
    let (_dir, mut library) = new_library();
    let dsl = add(&mut library, "dsl-sounds/sounds.dsl");
    add(&mut library, "lsa/tones.lsa");
    for path in ["high", "high.png", "high.css", "sounds/high.wav", "x/Mid.wav", "high.wav.png"] {
        assert_eq!(resource(&library, &dsl, path), None, "{path}");
    }
}

#[test]
fn a_sound_no_archive_has_is_not_found() {
    let (_dir, mut library) = new_library();
    let dsl = add(&mut library, "dsl-sounds/sounds.dsl");
    add(&mut library, "lsa/tones.lsa");
    assert_eq!(resource(&library, &dsl, "missing.wav"), None);
}

#[test]
fn disabled_and_unready_archives_are_skipped() {
    let (_dir, mut library) = new_library();
    let dsl = add(&mut library, "dsl-sounds/sounds.dsl");
    let lsa = add(&mut library, "lsa/tones.lsa");

    library.set_enabled(lsa.id, false).unwrap();
    assert_eq!(resource(&library, &dsl, "High.wav"), None, "disabled");
    library.set_enabled(lsa.id, true).unwrap();
    assert!(resource(&library, &dsl, "High.wav").is_some(), "enabled again");

    library.reindex(lsa.id).unwrap();
    assert_eq!(resource(&library, &dsl, "High.wav"), None, "being reindexed");
}

#[test]
fn the_first_archive_in_library_order_that_has_the_sound_answers() {
    let dir = tempfile::tempdir().unwrap();
    let mut library = Library::open(&dir.path().join("library.sqlite3")).unwrap();
    let dsl = add(&mut library, "dsl-sounds/sounds.dsl");
    let other = dir.path().join("other.lsa");
    fs::write(&other, one_sound_archive_named("High.wav")).unwrap();
    let tones = add(&mut library, "lsa/tones.lsa");
    let other = add_path(&mut library, &other);
    let samples = |library: &Library| wav_samples(&resource(library, &dsl, "high.wav").unwrap().bytes);
    assert_eq!(samples(&library), 5000, "tones.lsa, listed first");

    library.move_dictionary(other.id, 0).unwrap();
    assert_eq!(samples(&library), 4000, "other.lsa, now first");

    library.set_enabled(other.id, false).unwrap();
    assert_eq!(samples(&library), 5000, "the next one when the first is disabled");
    library.set_enabled(tones.id, false).unwrap();
    assert_eq!(resource(&library, &dsl, "high.wav"), None);
}

/// A library with `dsl-sounds/named.dsl`, `lsa/tones.lsa` and then a second
/// archive whose one sound, `High.wav`, is also in `tones.lsa`, saved as
/// `other_name` (`named.dsl` names `Other`).
fn two_archives_sharing_a_sound(other_name: &str) -> (TempDir, Library, DictionaryInfo, DictionaryInfo, DictionaryInfo) {
    let dir = tempfile::tempdir().unwrap();
    let mut library = Library::open(&dir.path().join("library.sqlite3")).unwrap();
    let dsl = add(&mut library, "dsl-sounds/named.dsl");
    let tones = add(&mut library, "lsa/tones.lsa");
    let other = dir.path().join(other_name);
    fs::write(&other, one_sound_archive_named("High.wav")).unwrap();
    let other = add_path(&mut library, &other);
    (dir, library, dsl, tones, other)
}

fn high_samples(library: &Library, dict: &DictionaryInfo) -> Option<usize> {
    resource(library, dict, "High.wav").map(|sound| wav_samples(&sound.bytes))
}

#[test]
fn the_archive_a_dsl_dictionary_names_answers_before_earlier_ones() {
    // Its file name without extension matches `Other` in any letter case.
    let (_dir, mut library, dsl, _tones, other) = two_archives_sharing_a_sound("OTHER.lsa");
    assert_eq!(high_samples(&library, &dsl), Some(4000), "OTHER.lsa, though listed after tones.lsa");

    let unnamed = add(&mut library, "dsl-sounds/sounds.dsl");
    assert_eq!(high_samples(&library, &unnamed), Some(5000), "list order for a dictionary naming none");

    library.rename(other.id, "Something else").unwrap();
    assert_eq!(high_samples(&library, &dsl), Some(4000), "matched by file name, not title");
}

#[test]
fn a_named_archive_that_is_disabled_or_absent_falls_through_to_list_order() {
    let (_dir, mut library, dsl, _tones, other) = two_archives_sharing_a_sound("Other.lsa");
    library.set_enabled(other.id, false).unwrap();
    assert_eq!(high_samples(&library, &dsl), Some(5000), "disabled: tones.lsa");
    library.set_enabled(other.id, true).unwrap();
    library.remove(other.id).unwrap();
    assert_eq!(high_samples(&library, &dsl), Some(5000), "not in the library: tones.lsa");

    let (_dir, library, dsl, _tones, _other) = two_archives_sharing_a_sound("another.lsa");
    assert_eq!(high_samples(&library, &dsl), Some(5000), "no archive by that name: list order");
}

/// [`one_sound_archive_named`] with the first audio page damaged, so its
/// index and stream headers read but its one sound doesn't decode.
fn damaged_one_sound_archive_named(name: &str) -> Vec<u8> {
    let mut bytes = one_sound_archive_named(name);
    damage_page_after(&mut bytes, 0);
    bytes
}

#[test]
fn an_archive_s_own_sound_that_wont_decode_is_not_looked_for_elsewhere() {
    let dir = tempfile::tempdir().unwrap();
    let mut library = Library::open(&dir.path().join("library.sqlite3")).unwrap();
    let damaged = dir.path().join("damaged.lsa");
    fs::write(&damaged, damaged_one_sound_archive_named("High.wav")).unwrap();
    // A loose file by the same name beside it, and another archive with it.
    fs::write(dir.path().join("High.wav"), fs::read(fixture("dsl-sounds/low.wav")).unwrap()).unwrap();
    let damaged = add_path(&mut library, &damaged);
    add(&mut library, "lsa/tones.lsa");
    assert_eq!(damaged.status, Status::Ready);
    assert_eq!(resource(&library, &damaged, "High.wav"), None);
}

#[test]
fn the_first_archive_that_has_a_sound_answers_even_if_it_wont_decode() {
    let dir = tempfile::tempdir().unwrap();
    let mut library = Library::open(&dir.path().join("library.sqlite3")).unwrap();
    let dsl = add(&mut library, "dsl-sounds/sounds.dsl");
    let damaged = dir.path().join("damaged.lsa");
    fs::write(&damaged, damaged_one_sound_archive_named("High.wav")).unwrap();
    let damaged = add_path(&mut library, &damaged);
    let tones = add(&mut library, "lsa/tones.lsa");
    assert_eq!(resource(&library, &dsl, "High.wav"), None, "the damaged archive, listed first");

    library.move_dictionary(tones.id, 0).unwrap();
    assert_eq!(high_samples(&library, &dsl), Some(5000), "tones.lsa, now first");
    library.move_dictionary(damaged.id, 0).unwrap();
    library.set_enabled(damaged.id, false).unwrap();
    assert_eq!(high_samples(&library, &dsl), Some(5000), "the damaged one disabled");
}

#[test]
fn the_named_archive_answers_even_if_its_sound_wont_decode() {
    let dir = tempfile::tempdir().unwrap();
    let mut library = Library::open(&dir.path().join("library.sqlite3")).unwrap();
    let dsl = add(&mut library, "dsl-sounds/named.dsl");
    add(&mut library, "lsa/tones.lsa");
    let other = dir.path().join("Other.lsa");
    fs::write(&other, damaged_one_sound_archive_named("High.wav")).unwrap();
    add_path(&mut library, &other);
    assert_eq!(high_samples(&library, &dsl), None, "Other.lsa, named, though listed after tones.lsa");
}

#[test]
fn dsl_details_list_the_sound_dictionary_header() {
    let (_dir, mut library) = new_library();
    let dsl = add(&mut library, "dsl-sounds/named.dsl");
    let declared = library.details(dsl.id).unwrap().declared.unwrap();
    assert_eq!(declared.other, [("SOUND_DICTIONARY".to_owned(), "Other".to_owned())]);
}

#[test]
fn history_survives_reopening_and_can_be_cleared() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("library.sqlite3");
    let mut library = Library::open(&db).unwrap();
    library.record_lookup("go").unwrap();
    library.record_lookup("bank").unwrap();
    drop(library);

    let mut library = Library::open(&db).unwrap();
    assert_eq!(library.recent_lookups(10).unwrap(), ["bank", "go"]);
    library.clear_history().unwrap();
    assert!(library.recent_lookups(10).unwrap().is_empty());
    drop(library);
    assert!(Library::open(&db).unwrap().recent_lookups(10).unwrap().is_empty(), "stays cleared");
}

// --- Kindle refusals and folder scans -------------------------------------

#[test]
fn kindle_files_that_cant_be_read_are_error_rows_with_their_reason() {
    let (_dir, mut library) = new_library();
    for (name, reason) in [
        ("drm.mobi", "This dictionary is DRM-protected and can't be read"),
        ("kf8-only.mobi", "KF8-only Kindle dictionaries aren't supported yet"),
        ("ebook.mobi", "Not a dictionary (no headword index)"),
    ] {
        let info = add(&mut library, &format!("mobi/{name}"));
        assert_eq!(info.status, Status::Error(reason.to_owned()), "{name}");
    }
}

#[test]
fn a_combined_kindle_file_indexes_from_its_mobi_6_part() {
    let (_dir, mut library) = new_library();
    let info = add(&mut library, "mobi/combined.mobi");
    assert_eq!(info.status, Status::Ready);
    assert_eq!(search_all(&library, ""), ["apple", "кот"]);
    assert_eq!(kindle_entries(&library, "кот"), ["<div><b>кот</b> a cat.</div>"]);
}

#[test]
fn a_folder_scan_adds_kindle_dictionaries_and_skips_kindle_e_books_beside_them() {
    let (dir, mut library) = new_library();
    let folder = dir.path().join("books");
    fs::create_dir_all(&folder).unwrap();
    for name in ["basic.mobi", "ebook.mobi", "kf8-only.mobi"] {
        fs::copy(fixture(&format!("mobi/{name}")), folder.join(name)).unwrap();
    }
    fs::copy(fixture("mobi/ebook.mobi"), folder.join("novel.azw")).unwrap();
    copy_fixture_folder(dir.path(), "books", "untitled");
    let scan = add_folder(&mut library, &folder);
    let statuses: Vec<_> = scan.added.iter().map(|d| (file_name(d), d.status.clone())).collect();
    assert_eq!(
        statuses,
        [
            ("basic.mobi", Status::Ready),
            ("kf8-only.mobi", Status::Error("KF8-only Kindle dictionaries aren't supported yet".into())),
            ("untitled.mdx", Status::Ready),
        ]
    );
}

// --- StarDict dictionaries -------------------------------------------------

/// StarDict `entries` without the stylesheet each starts with, which this
/// checks is there.
fn stardict_articles(entries: &[String]) -> Vec<String> {
    entries
        .iter()
        .map(|entry| {
            let rest = entry.strip_prefix("<style>").unwrap_or_else(|| panic!("no stylesheet first: {entry}"));
            let (_, article) = rest.split_once("</style>").unwrap_or_else(|| panic!("unclosed stylesheet: {entry}"));
            article.to_owned()
        })
        .collect()
}

fn stardict_entries(library: &Library, headword: &str) -> Vec<String> {
    stardict_articles(&entries(library, headword))
}

#[test]
fn a_stardict_dictionary_is_added_by_its_ifo_and_indexed() {
    let (_dir, mut library) = new_library();
    let info = add(&mut library, "stardict/plain/plain.ifo");
    assert_eq!(info.status, Status::Ready);
    assert_eq!(info.title, "Plain StarDict Test Dictionary");
    assert_eq!(info.headword_count, 4, "every .idx record");
}

#[test]
fn a_stardict_dictionary_is_searched_with_the_others() {
    let (_dir, mut library) = new_library();
    add(&mut library, "stardict/plain/plain.ifo");
    add(&mut library, "mobi/basic.mobi");
    assert_eq!(search_all(&library, "p"), ["pome"]);
    assert_eq!(search_all(&library, "ко"), ["кот"]);
    assert_eq!(search_all(&library, "ba"), ["banana", "bank"]);
}

#[test]
fn a_stardict_plain_text_article_is_escaped_with_its_line_breaks_kept() {
    let (_dir, mut library) = new_library();
    let info = add(&mut library, "stardict/plain/plain.ifo");
    let section = only_section(&library, "apple");
    assert_eq!(section.dictionary_id, info.id);
    assert_eq!(section.redirect, None);
    assert_eq!(
        stardict_articles(section.entries.as_deref().unwrap()),
        ["<div class=\"stardict-text\">a round fruit<br>of the rose family &amp; &lt;Malus&gt;</div>"]
    );
    assert_eq!(stardict_entries(&library, "кот"), ["<div class=\"stardict-text\">кот: a tomcat</div>"]);
}

#[test]
fn stardict_index_entries_sharing_an_article_each_show_it() {
    let (_dir, mut library) = new_library();
    add(&mut library, "stardict/plain/plain.ifo");
    assert_eq!(stardict_entries(&library, "pome"), stardict_entries(&library, "apple"));
}

#[test]
fn a_stardict_dictionary_without_a_bookname_is_titled_by_its_file_name() {
    let (_dir, mut library) = new_library();
    let info = add(&mut library, "stardict/untitled/untitled.ifo");
    assert_eq!(info.status, Status::Ready);
    assert_eq!(info.title, "untitled");
}

// --- StarDict compressed files, 64-bit offsets and versions ---------------

#[test]
fn a_stardict_dictionary_with_a_gzipped_index_and_a_dictzip_dict_is_indexed_and_read() {
    let (_dir, mut library) = new_library();
    let info = add(&mut library, "stardict/compressed/compressed.ifo");
    assert_eq!(info.status, Status::Ready);
    assert_eq!(info.title, "Compressed StarDict Test Dictionary");
    assert_eq!(info.headword_count, 4);
    assert_eq!(search_all(&library, ""), ["apple", "banana", "pome", "кот"]);
    assert_eq!(
        stardict_entries(&library, "apple"),
        ["<div class=\"stardict-text\">a round fruit<br>of the rose family &amp; &lt;Malus&gt;</div>"]
    );
    assert_eq!(stardict_entries(&library, "кот"), ["<div class=\"stardict-text\">кот: a tomcat</div>"]);
}

#[test]
fn a_version_3_stardict_dictionary_with_64_bit_offsets_is_indexed_and_read() {
    let (_dir, mut library) = new_library();
    let info = add(&mut library, "stardict/offsets64/offsets64.ifo");
    assert_eq!(info.status, Status::Ready);
    assert_eq!(info.headword_count, 4);
    assert_eq!(stardict_entries(&library, "banana"), ["<div class=\"stardict-text\">a long yellow fruit</div>"]);
    assert_eq!(stardict_entries(&library, "pome"), stardict_entries(&library, "apple"));
}

#[test]
fn a_stardict_dictionary_of_another_version_is_an_error_row_with_its_reason() {
    let (_dir, mut library) = new_library();
    let info = add(&mut library, "stardict/unknown-version/unknown-version.ifo");
    assert_eq!(
        info.status,
        Status::Error("This StarDict version isn't supported (only 2.4.2 and 3.0.0 are)".to_owned())
    );
}

// --- StarDict: folder scans, details, icon and damaged files --------------

#[test]
fn a_folder_scan_adds_stardict_ifo_files_but_not_their_companions_or_other_ifo_files() {
    let (_dir, mut library) = new_library();
    let scan = add_folder(&mut library, &fixture("stardict/damaged"));
    let added: Vec<_> = scan.added.iter().map(|d| file_name(d).to_owned()).collect();
    // No `.idx` or `.dict`, and not `wrong-magic.ifo`, a tree dictionary.
    assert_eq!(
        added,
        [
            "empty.ifo",
            "invalid-utf8.ifo",
            "no-dict.ifo",
            "no-idx.ifo",
            "out-of-range.ifo",
            "oversized.ifo",
            "truncated.ifo"
        ]
    );
    let empty = &scan.added[0];
    assert_eq!(empty.status, Status::Error("The .ifo file is empty".to_owned()));
}

#[test]
fn a_stardict_dictionary_missing_its_idx_or_dict_is_an_error_naming_it() {
    let (_dir, mut library) = new_library();
    let no_idx = add(&mut library, "stardict/damaged/no-idx.ifo");
    assert_eq!(no_idx.status, Status::Error("The file no-idx.idx is missing".to_owned()));
    let no_dict = add(&mut library, "stardict/damaged/no-dict.ifo");
    assert_eq!(no_dict.status, Status::Error("The file no-dict.dict is missing".to_owned()));
}

#[test]
fn a_stardict_ifo_without_the_magic_line_added_by_hand_is_an_error() {
    let (_dir, mut library) = new_library();
    let info = add(&mut library, "stardict/damaged/wrong-magic.ifo");
    assert_eq!(
        info.status,
        Status::Error("damaged dictionary file: not a StarDict dictionary (no StarDict magic line)".to_owned())
    );
}

#[test]
fn the_details_name_a_stardict_dictionary_s_format_and_whether_it_is_dictzip() {
    let (_dir, mut library) = new_library();
    for (path, format) in [
        ("stardict/plain/plain.ifo", "StarDict"),
        ("stardict/offsets64/offsets64.ifo", "StarDict"),
        ("stardict/compressed/compressed.ifo", "StarDict (dictzip)"),
    ] {
        let info = add(&mut library, path);
        let details = library.details(info.id).unwrap();
        assert_eq!(details.declared.unwrap().format, format, "{path}");
    }
}

#[test]
fn a_stardict_dictionary_s_companions_are_the_files_it_reads() {
    let (_dir, mut library) = new_library();
    for (path, expected) in [
        ("stardict/compressed/compressed.ifo", ["compressed.idx.gz", "compressed.dict.dz"].as_slice()),
        ("stardict/synonyms/synonyms.ifo", ["synonyms.idx", "synonyms.dict", "synonyms.syn"].as_slice()),
    ] {
        let info = add(&mut library, path);
        let details = library.details(info.id).unwrap();
        let companions: Vec<&str> = details.companions.iter().map(|c| c.path.file_name().unwrap().to_str().unwrap()).collect();
        assert_eq!(companions, expected, "{path}");
    }
}

#[test]
fn a_truncated_stardict_idx_keeps_the_records_before_the_cut() {
    let (_dir, mut library) = new_library();
    let info = add(&mut library, "stardict/damaged/truncated.ifo");
    assert_eq!(info.status, Status::Ready);
    assert_eq!(search_all(&library, ""), ["apple", "banana", "pome"]);
    assert_eq!(stardict_entries(&library, "banana"), ["<div class=\"stardict-text\">a long yellow fruit</div>"]);
}

#[test]
fn a_stardict_article_past_the_end_of_the_dict_fails_alone() {
    let (_dir, mut library) = new_library();
    let info = add(&mut library, "stardict/damaged/out-of-range.ifo");
    assert_eq!(info.status, Status::Ready);
    let error = only_section(&library, "ghost").entries.expect_err("past the end");
    assert_eq!(error, "damaged dictionary file: the article lies past the end of the .dict file");
    assert_eq!(stardict_entries(&library, "banana"), ["<div class=\"stardict-text\">a long yellow fruit</div>"]);
}

#[test]
fn a_stardict_article_over_16_mib_is_skipped_while_indexing() {
    let (_dir, mut library) = new_library();
    let info = add(&mut library, "stardict/damaged/oversized.ifo");
    assert_eq!(info.status, Status::Ready);
    assert_eq!(search_all(&library, ""), ["apple", "banana", "pome", "кот"]);
}

#[test]
fn invalid_utf_8_in_a_stardict_dictionary_becomes_replacement_characters() {
    let (_dir, mut library) = new_library();
    add(&mut library, "stardict/damaged/invalid-utf8.ifo");
    assert_eq!(search_all(&library, "caf"), ["caf\u{FFFD}"]);
    assert_eq!(stardict_entries(&library, "caf\u{FFFD}"), ["<div class=\"stardict-text\">caf\u{FFFD} au lait</div>"]);
}

#[test]
fn a_stardict_dictionary_s_details_show_what_its_ifo_declares_and_its_files() {
    let (_dir, mut library) = new_library();
    let dict = add(&mut library, "stardict/details/details.ifo");
    let details = library.details(dict.id).unwrap();
    assert_eq!(details.unreadable, None);
    assert_eq!(details.description.as_deref(), Some("A <b>test</b> dictionary.<br>Second line."));
    let companions: Vec<(&str, Option<u64>)> = details
        .companions
        .iter()
        .map(|c| (c.path.file_name().unwrap().to_str().unwrap(), c.size))
        .collect();
    assert_eq!(companions, [("details.idx", Some(57)), ("details.dict", Some(78))]);
    let declared = details.declared.expect("declared details");
    assert_eq!(declared.format, "StarDict");
    assert_eq!(declared.created.as_deref(), Some("2024.05.17"));
    let other: Vec<(&str, &str)> = declared.other.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    assert_eq!(
        other,
        [
            ("Author", "Jane Doe"),
            ("Email", "jane@example.com"),
            ("Website", "https://example.com/dictionary"),
            ("Word count", "4"),
            ("Synonym count", "2"),
        ]
    );
}

#[test]
fn a_stardict_dictionary_s_details_omit_what_it_doesn_t_declare() {
    let (_dir, mut library) = new_library();
    let dict = add(&mut library, "stardict/untitled/untitled.ifo");
    let details = library.details(dict.id).unwrap();
    assert_eq!(details.description, None);
    let declared = details.declared.expect("declared details");
    assert_eq!(declared.created, None);
    let other: Vec<(&str, &str)> = declared.other.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    assert_eq!(other, [("Word count", "4")]);
}

#[test]
fn a_stardict_dictionary_shows_the_icon_beside_its_ifo() {
    let dir = tempfile::tempdir().unwrap();
    let mut library = Library::open(&dir.path().join("library.sqlite3")).unwrap();
    for extension in ["ifo", "idx", "dict"] {
        fs::copy(fixture(&format!("stardict/plain/plain.{extension}")), dir.path().join(format!("plain.{extension}"))).unwrap();
    }
    fs::copy(fixture("icon/icon.bmp"), dir.path().join("plain.bmp")).unwrap();
    let info = add_path(&mut library, &dir.path().join("plain.ifo"));
    assert!(info.has_icon);
    assert_eq!(library.icon(info.id).unwrap().expect("the icon").content_type, "image/bmp");
}

// --- StarDict pictures and sounds (#123) ------------------------------------

#[test]
fn a_stardict_resource_list_shows_its_pictures_sounds_and_other_files() {
    let (_dir, mut library) = new_library();
    let media = add(&mut library, "stardict/media/media.ifo");
    assert_eq!(
        stardict_entries(&library, "apple"),
        [concat!(
            r#"<div class="stardict-resource"><img class="stardict-picture" src="pic/apple.png" alt=""></div>"#,
            r#"<div class="stardict-resource"><a class="stardict-sound" href="sound://apple.wav" title="apple.wav">🔊</a></div>"#,
            r#"<div class="stardict-resource"><video class="stardict-video" src="film%201.avi" controls></video></div>"#,
            r#"<div class="stardict-resource"><span class="stardict-file">notes&amp;more.txt</span></div>"#,
            r#"<div class="stardict-resource"><span class="stardict-file">readme#1.txt</span></div>"#,
        )]
    );
    let picture = resource(&library, &media, "pic/apple.png").expect("the picture, from res/");
    assert_eq!(picture.content_type, "image/png");
    assert!(picture.bytes.starts_with(b"\x89PNG"));
    let sound = resource(&library, &media, "apple.wav").expect("the sound, from res/");
    assert_eq!(sound.content_type, "audio/wav");
    assert!(sound.bytes.starts_with(b"RIFF"));
}

#[test]
fn stardict_inline_sound_and_picture_data_show_as_a_sound_link_and_an_image() {
    let (_dir, mut library) = new_library();
    let inline = add(&mut library, "stardict/media/inline.ifo");
    // The article is 930 bytes at offset 0: the WAV's length, 844 bytes of
    // WAV, then 82 of PNG.
    assert_eq!(
        stardict_entries(&library, "chime"),
        [concat!(
            r#"<div class="stardict-resource"><a class="stardict-sound" href="sound://stardict-inline/0-930/0.wav">🔊</a></div>"#,
            r#"<div class="stardict-resource"><img class="stardict-picture" src="stardict-inline/0-930/1.png" alt=""></div>"#,
        )]
    );
    let sound = resource(&library, &inline, "stardict-inline/0-930/0.wav").expect("the inline sound");
    assert_eq!(sound.content_type, "audio/wav");
    assert_eq!(sound.bytes.len(), 844);
    assert!(sound.bytes.starts_with(b"RIFF"));
    let picture = resource(&library, &inline, "stardict-inline/0-930/1.png").expect("the inline picture");
    assert_eq!(picture.content_type, "image/png");
    assert_eq!(picture.bytes.len(), 82);
    assert!(picture.bytes.starts_with(b"\x89PNG"));

    // Only the article's own fields are there.
    for path in ["stardict-inline/0-930/2.png", "stardict-inline/0-930/0.png", "stardict-inline/0-930/x.png", "stardict-inline/9-930/1.png"] {
        assert!(resource(&library, &inline, path).is_none(), "{path}");
    }
}

#[test]
fn a_stardict_inline_path_naming_no_article_of_the_dictionary_is_not_found() {
    let (_dir, mut library) = new_library();
    let inline = add(&mut library, "stardict/media/inline.ifo");
    // Only the article's own place (0-930) is served: not a part of it,
    // nor a size no article has, however large (which would otherwise be
    // allocated before reading).
    for path in [
        "stardict-inline/0-929/1.png",
        "stardict-inline/0-931/1.png",
        "stardict-inline/0-16777215/1.png",
        "stardict-inline/0-4294967295/1.png",
        "stardict-inline/18446744073709551615-4294967295/1.png",
    ] {
        assert!(resource(&library, &inline, path).is_none(), "{path}");
    }
}

// --- StarDict synonyms (.syn) ----------------------------------------------

#[test]
fn stardict_synonyms_are_searched_and_open_their_target_s_article() {
    let (_dir, mut library) = new_library();
    let info = add(&mut library, "stardict/synonyms/synonyms.ifo");
    assert_eq!(info.status, Status::Ready);
    assert_eq!(info.headword_count, 8, "4 .idx records and 4 whole .syn records");
    assert_eq!(search_all(&library, "app"), ["apple", "apples"]);
    assert_eq!(search_all(&library, "кот"), ["кот", "котик"]);
    for (synonym, target) in [("apples", "apple"), ("bananas", "banana"), ("котик", "кот"), ("pomes", "pome")] {
        let section = only_section(&library, synonym);
        assert_eq!(section.dictionary_id, info.id);
        assert_eq!(section.redirect, None, "{synonym}");
        assert_eq!(stardict_articles(section.entries.as_deref().unwrap()), stardict_entries(&library, target), "{synonym}");
    }
}

#[test]
fn a_stardict_synonym_outside_the_index_or_cut_short_is_dropped() {
    let (_dir, mut library) = new_library();
    add(&mut library, "stardict/synonyms/synonyms.ifo");
    assert!(search_all(&library, "ghost").is_empty(), "names .idx record 4 of 4");
    assert!(search_all(&library, "cut").is_empty(), "the .syn ends partway through its number");
}

// --- StarDict content types (#122) ------------------------------------------

#[test]
fn a_stardict_html_article_is_passed_through() {
    let (_dir, mut library) = new_library();
    add(&mut library, "stardict/types/types.ifo");
    assert_eq!(
        stardict_entries(&library, "html"),
        ["<p>An <b>HTML</b> article <script>document.title = 'x'</script></p>"]
    );
}

#[test]
fn a_stardict_pango_article_is_mapped_to_html() {
    let (_dir, mut library) = new_library();
    add(&mut library, "stardict/types/types.ifo");
    assert_eq!(
        stardict_entries(&library, "pango"),
        ["<div class=\"stardict-pango\"><b>bold</b> &amp; <span style=\"color:red\">red</span><br>next</div>"]
    );
}

#[test]
fn a_stardict_article_of_a_phonetic_and_a_meaning_shows_both() {
    let (_dir, mut library) = new_library();
    add(&mut library, "stardict/types/types.ifo");
    assert_eq!(
        stardict_entries(&library, "apple"),
        ["<div class=\"stardict-text\">&#39;æpl</div><div class=\"stardict-text\">apple, a fruit</div>"]
    );
}

#[test]
fn a_stardict_article_of_an_unsupported_type_shows_a_note() {
    let (_dir, mut library) = new_library();
    add(&mut library, "stardict/types/types.ifo");
    let notes = stardict_entries(&library, "unsupported");
    assert_eq!(notes.len(), 1);
    assert!(
        notes[0].starts_with(
            "<div class=\"stardict-unsupported\">Unsupported content type: KingSoft PowerWord (k)</div>"
        ),
        "{}",
        notes[0]
    );
}

// --- StarDict XDXF articles -------------------------------------------------

#[test]
fn a_stardict_xdxf_article_renders_its_structure() {
    let (_dir, mut library) = new_library();
    add(&mut library, "stardict/xdxf/xdxf.ifo");
    assert_eq!(
        stardict_entries(&library, "cat"),
        [concat!(
            r#"<div class="stardict-xdxf"><div class="xdxf-k">cat</div>"#,
            r#"<blockquote class="xdxf-blockquote"><span class="xdxf-tr">[kæt]</span> <span class="xdxf-abr">n.</span> "#,
            r#"<span class="xdxf-dtrn">a small pet</span>, <span class="xdxf-c" style="color:red">see</span> "#,
            r#"<a class="xdxf-kref" href="entry://dog">dog</a>; <span class="xdxf-ex">the cat sat</span> "#,
            r#"<span class="xdxf-co">common</span></blockquote>"#,
            r#"<span class="xdxf-c">safe</span> unknown &quot;q&quot;</div>"#,
        )]
    );
}

#[test]
fn a_stardict_xdxf_krefs_word_opens_its_article() {
    let (_dir, mut library) = new_library();
    let info = add(&mut library, "stardict/xdxf/xdxf.ifo");
    assert!(stardict_entries(&library, "cat")[0].contains(r#"href="entry://dog""#));
    let target = only_section(&library, "dog");
    assert_eq!(target.dictionary_id, info.id);
    assert_eq!(
        stardict_articles(target.entries.as_deref().unwrap()),
        [r#"<div class="stardict-xdxf"><div class="xdxf-k">dog</div><span class="xdxf-dtrn">a loyal pet</span> <b>unclosed</b></div>"#]
    );
}
