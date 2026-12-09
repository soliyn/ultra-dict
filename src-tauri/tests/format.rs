//! Format-layer tests against the fixtures in `tests/fixtures`.
//!
//! They use only `ultra_dict_lib::format`'s own types, never the parser
//! behind it, so they double as the acceptance suite for a replacement
//! MDict reader.

use std::path::{Path, PathBuf};

use ultra_dict_lib::format::{self, Dictionary, Encryption, EntryLocator, FileDetails, FormatError, Headword};

fn fixture(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(rel)
}

fn open(rel: &str) -> Box<dyn Dictionary> {
    format::open(&fixture(rel)).unwrap_or_else(|e| panic!("open {rel}: {e}"))
}

fn headwords(dict: &dyn Dictionary) -> Vec<Headword> {
    dict.headwords().collect::<Result<_, _>>().expect("enumerate headwords")
}

fn entries_for(dict: &dyn Dictionary, word: &str) -> Vec<String> {
    let mut locators: Vec<EntryLocator> = headwords(dict)
        .into_iter()
        .filter(|h| h.text == word)
        .map(|h| h.locator)
        .collect();
    locators.sort();
    locators.into_iter().map(|l| dict.entry(l).unwrap()).collect()
}

fn resource_text(dict: &dyn Dictionary, path: &str) -> Option<String> {
    dict.resource(path)
        .unwrap()
        .map(|bytes| String::from_utf8(bytes).unwrap())
}

#[test]
fn dictionaries_are_shareable_across_threads() {
    fn assert_send_sync<T: Send + Sync + ?Sized>() {}
    assert_send_sync::<dyn Dictionary>();
}

#[test]
fn metadata_title_is_plain_text() {
    let dict = open("basic/basic.mdx");
    assert_eq!(dict.metadata().title, "Basic Test Dictionary");
    assert_eq!(
        dict.metadata().description.as_deref(),
        Some("Fixture for ultra-dict automated tests.")
    );
}

#[test]
fn metadata_title_falls_back_to_file_name() {
    let dict = open("untitled/untitled.mdx");
    assert_eq!(dict.metadata().title, "untitled");
    assert_eq!(dict.metadata().description, None);
}

#[test]
fn metadata_reports_what_the_file_declares() {
    let dict = open("basic/basic.mdx");
    assert_eq!(
        dict.metadata().details,
        FileDetails {
            format: "MDict 2.0".to_owned(),
            required_version: Some("2.0".to_owned()),
            created: None,
            encoding: Some("UTF-8".to_owned()),
            content_format: None,
            case_sensitive_keys: false,
            encryption: Encryption::None,
            has_stylesheet: false,
            // Title, description and the fields above aren't repeated.
            other: vec![("StripKey".to_owned(), "No".to_owned())],
        }
    );
}

#[test]
fn companion_files_are_the_mdd_volumes_in_order() {
    assert_eq!(
        open("multivolume/multi.mdx").companion_files(),
        [fixture("multivolume/multi.mdd"), fixture("multivolume/multi.1.mdd")]
    );
    assert_eq!(open("loose-css/loose.mdx").companion_files(), [] as [PathBuf; 0]);
}

#[test]
fn headwords_keep_exact_spelling() {
    let dict = open("basic/basic.mdx");
    let words = headwords(dict.as_ref());
    assert_eq!(words.len() as u64, dict.headword_count());
    for word in ["Polish", "polish", "resume", "résumé", "went", "go", "hello"] {
        assert_eq!(
            words.iter().filter(|h| h.text == word).count(),
            1,
            "{word:?} appears once"
        );
    }
}

#[test]
fn locators_are_distinct_and_survive_persistence() {
    let dict = open("basic/basic.mdx");
    let words = headwords(dict.as_ref());
    let mut raw: Vec<u64> = words.iter().map(|h| h.locator.to_raw()).collect();
    raw.sort();
    raw.dedup();
    assert_eq!(raw.len(), words.len(), "one locator per entry");

    let go = words.iter().find(|h| h.text == "go").unwrap();
    let reopened = open("basic/basic.mdx");
    let restored = EntryLocator::from_raw(go.locator.to_raw());
    assert!(reopened.entry(restored).unwrap().contains("<b>go</b>"));
}

#[test]
fn duplicate_headwords_return_every_entry_in_file_order() {
    let dict = open("basic/basic.mdx");
    let banks = entries_for(dict.as_ref(), "bank");
    assert_eq!(banks.len(), 2);
    assert!(banks[0].contains("<sup>1</sup>"), "{}", banks[0]);
    assert!(banks[1].contains("<sup>2</sup>"), "{}", banks[1]);
}

#[test]
fn redirects_are_returned_unfollowed() {
    let dict = open("basic/basic.mdx");
    assert_eq!(entries_for(dict.as_ref(), "went"), ["@@@LINK=go\r\n"]);
}

#[test]
fn unknown_locator_is_an_error() {
    let dict = open("basic/basic.mdx");
    let past_end = EntryLocator::from_raw(dict.headword_count());
    assert!(matches!(dict.entry(past_end), Err(FormatError::NoSuchEntry(_))));
}

#[test]
fn resources_come_from_the_mdd() {
    let dict = open("basic/basic.mdx");
    assert!(resource_text(dict.as_ref(), "basic.css").unwrap().contains(".entry"));
    let png = dict.resource("img/dot.png").unwrap().unwrap();
    assert!(png.starts_with(b"\x89PNG"));
    assert_eq!(dict.resource("/img/dot.png").unwrap(), Some(png));
    assert!(dict.resource("hello.wav").unwrap().unwrap().starts_with(b"RIFF"));
    assert_eq!(dict.resource("missing.png").unwrap(), None);
}

#[test]
fn mdd_volumes_are_searched_in_order() {
    let dict = open("multivolume/multi.mdx");
    assert!(resource_text(dict.as_ref(), "multi.css").is_some(), "from multi.mdd");
    assert!(dict.resource("img/v1.png").unwrap().is_some(), "from multi.1.mdd");
    assert_eq!(
        resource_text(dict.as_ref(), "shared.css").as_deref(),
        Some("/* volume 0 */\n"),
        "the first volume wins"
    );
}

#[test]
fn dictionary_without_mdd_has_no_bundled_resources() {
    // Loose files beside the .mdx are resolved by the Library, not the format.
    let dict = open("loose-css/loose.mdx");
    assert_eq!(dict.metadata().title, "Loose CSS Test Dictionary");
    assert_eq!(dict.resource("loose.css").unwrap(), None);
}

#[test]
fn registration_key_dictionary_is_rejected() {
    let err = format::open(&fixture("encrypted/encrypted.mdx")).err().unwrap();
    assert!(matches!(err, FormatError::NeedsRegistrationKey), "{err:?}");
    assert_eq!(err.to_string(), "unsupported: needs registration key");
}

#[test]
fn missing_file_is_an_io_error() {
    let err = format::open(&fixture("basic/nope.mdx")).err().unwrap();
    assert!(matches!(err, FormatError::Io(_)), "{err:?}");
}

#[test]
fn dsl_metadata_comes_from_the_header() {
    let dict = open("dsl/basic.dsl");
    assert_eq!(dict.metadata().title, "Basic DSL Test");
    assert_eq!(dict.metadata().description, None);
    let details = &dict.metadata().details;
    assert_eq!(details.format, "DSL");
    assert_eq!(details.encoding.as_deref(), Some("UTF-16LE"));
    assert_eq!(dict.companion_files(), [] as [PathBuf; 0]);
}

#[test]
fn dsl_headwords_come_in_file_order_with_escapes_resolved() {
    let dict = open("dsl/basic.dsl");
    let words: Vec<String> = headwords(dict.as_ref()).into_iter().map(|h| h.text).collect();
    assert_eq!(words, ["apple", "bank", "bank", "résumé", "fish (n.)", "crlf"]);
    assert!(dict.headword_count() > 0, "an estimate, but never zero for a non-empty file");
}

#[test]
fn dsl_locators_are_distinct_and_survive_persistence() {
    let dict = open("dsl/basic.dsl");
    let words = headwords(dict.as_ref());
    let mut raw: Vec<u64> = words.iter().map(|h| h.locator.to_raw()).collect();
    raw.sort();
    raw.dedup();
    assert_eq!(raw.len(), words.len(), "one locator per card");

    let apple = words.iter().find(|h| h.text == "apple").unwrap();
    let reopened = open("dsl/basic.dsl");
    let restored = EntryLocator::from_raw(apple.locator.to_raw());
    assert!(reopened.entry(restored).unwrap().contains("яблоко"));
}

#[test]
fn dsl_entries_are_the_card_under_its_headword_with_the_stylesheet() {
    let dict = open("dsl/basic.dsl");
    let apple = &entries_for(dict.as_ref(), "apple")[0];
    assert!(apple.starts_with("<style>") && apple.contains(".dsl-m1"), "{apple}");
    assert!(
        apple.ends_with(concat!(
            r#"</style><div class="dsl-headword">apple</div>"#,
            r#"<div class="dsl-m1">1) <b>яблоко</b></div>"#,
            r#"<div class="dsl-m2"><i>an [escaped] example</i></div>"#,
        )),
        "{apple}"
    );
    let fish = &entries_for(dict.as_ref(), "fish (n.)")[0];
    assert!(fish.contains(r#"<div class="dsl-headword">fish (n.)</div><div class="dsl-m1">рыба</div>"#), "{fish}");
    let resume = &entries_for(dict.as_ref(), "résumé")[0];
    assert!(
        resume.ends_with(r#"<div class="dsl-m1">резюме (Ċ, ਕ: a 0x0A byte inside a character)</div>"#),
        "{resume}"
    );
    let crlf = &entries_for(dict.as_ref(), "crlf")[0];
    assert!(crlf.ends_with(r#"<div class="dsl-headword">crlf</div><div class="dsl-m1">строка</div>"#), "{crlf}");
}

#[test]
fn dsl_duplicate_headwords_return_every_card_in_file_order() {
    let dict = open("dsl/basic.dsl");
    let banks = entries_for(dict.as_ref(), "bank");
    assert_eq!(banks.len(), 2);
    assert!(banks[0].contains("берег реки"), "{}", banks[0]);
    assert!(banks[1].ends_with(r#"<div class="dsl-m1">банк</div>"#), "{}", banks[1]);
}

#[test]
fn dsl_locator_that_is_no_card_is_an_error() {
    let dict = open("dsl/basic.dsl");
    let apple = headwords(dict.as_ref())[0].locator.to_raw();
    for raw in [0, apple + 2, apple + 1, u64::MAX] {
        let result = dict.entry(EntryLocator::from_raw(raw));
        assert!(matches!(result, Err(FormatError::NoSuchEntry(_))), "{raw}: {result:?}");
    }
}

/// Every headword with its entry, in file order.
fn cards(dict: &dyn Dictionary) -> Vec<(String, String)> {
    headwords(dict)
        .into_iter()
        .map(|h| {
            let entry = dict.entry(h.locator).unwrap_or_else(|e| panic!("entry {:?}: {e}", h.text));
            (h.text, entry)
        })
        .collect()
}

#[test]
fn dsl_files_in_every_encoding_read_the_same() {
    let reference = open("dsl-encodings/utf16le.dsl");
    let expected = cards(reference.as_ref());
    assert_eq!(
        expected.iter().map(|(word, _)| word.as_str()).collect::<Vec<_>>(),
        ["кошка", "собака"]
    );
    assert!(expected[1].1.ends_with(r#"<div class="dsl-m1">dog [n]</div>"#), "{}", expected[1].1);
    for (file, encoding) in [
        ("utf16le.dsl", "UTF-16LE"),
        ("utf16le-no-bom.dsl", "UTF-16LE"),
        ("utf16be.dsl", "UTF-16BE"),
        ("utf8.dsl", "UTF-8"),
        ("utf8-no-bom.dsl", "UTF-8"),
        ("cp1251.dsl", "windows-1251"),
    ] {
        let dict = open(&format!("dsl-encodings/{file}"));
        assert_eq!(dict.metadata().title, "Encodings DSL Test", "{file}");
        assert_eq!(dict.metadata().details.encoding.as_deref(), Some(encoding), "{file}");
        assert_eq!(cards(dict.as_ref()), expected, "{file}");
    }
}

#[test]
fn a_dsl_files_codepage_header_names_its_encoding() {
    let dict = open("dsl-encodings/latin.dsl");
    assert_eq!(dict.metadata().details.encoding.as_deref(), Some("windows-1252"));
    let words: Vec<String> = headwords(dict.as_ref()).into_iter().map(|h| h.text).collect();
    assert_eq!(words, ["café"]);
}

#[test]
fn a_dsl_dictionary_without_resource_files_has_no_bundled_resources() {
    assert_eq!(open("dsl/basic.dsl").resource("a.png").unwrap(), None);
}

#[test]
fn dictionary_files_are_recognised_by_their_file_name_suffix() {
    for name in ["a.mdx", "A.MDX", "My Dict.Mdx", "en-ru.v2.mdx", "a.dsl", "A.DSL", "a.dsl.dz", "A.DSL.DZ"] {
        assert!(format::is_dictionary_file(Path::new(name)), "{name}");
    }
    for name in ["a.mdd", "a.mdx.bak", "amdx", "mdx", ".mdx", "a", "a.", "a.dz", "a.txt.dz", "en_abrv.dsl", "En_ABRV.dsl.dz"] {
        assert!(!format::is_dictionary_file(Path::new(name)), "{name}");
    }
}

#[test]
fn sound_archives_are_recognised_by_their_file_name_suffix() {
    for name in ["a.lsa", "A.LSA", "En Sounds.Lsa"] {
        assert!(format::is_dictionary_file(Path::new(name)), "{name}");
    }
    // GoldenDict's other suffix for them is too generic to claim.
    for name in ["a.dat", "lsa", ".lsa", "a.lsa.bak"] {
        assert!(!format::is_dictionary_file(Path::new(name)), "{name}");
    }
}

#[test]
fn a_sound_archive_is_titled_by_its_file_name() {
    let dict = open("lsa/tones.lsa");
    assert_eq!(dict.metadata().title, "tones");
    assert_eq!(dict.metadata().description, None);
    assert_eq!(dict.metadata().details.format, "Lingvo sound archive");
    assert_eq!(dict.companion_files(), [] as [PathBuf; 0]);
}

#[test]
fn a_sound_archives_headwords_are_its_sound_names_without_extension_in_file_order() {
    let dict = open("lsa/tones.lsa");
    let words: Vec<String> = headwords(dict.as_ref()).into_iter().map(|h| h.text).collect();
    assert_eq!(words, ["low", "Mid", "empty", "high", "last word"]);
    assert_eq!(dict.headword_count(), 5);
}

#[test]
fn sound_archive_locators_are_distinct_and_survive_persistence() {
    let dict = open("lsa/tones.lsa");
    let words = headwords(dict.as_ref());
    let mut raw: Vec<u64> = words.iter().map(|h| h.locator.to_raw()).collect();
    raw.sort();
    raw.dedup();
    assert_eq!(raw.len(), words.len(), "one locator per sound");

    let mid = words.iter().find(|h| h.text == "Mid").unwrap();
    let reopened = open("lsa/tones.lsa");
    let restored = EntryLocator::from_raw(mid.locator.to_raw());
    assert!(reopened.entry(restored).unwrap().contains("sound://Mid.wav"));
}

#[test]
fn a_sound_archive_entry_is_its_name_and_a_play_link_under_a_stylesheet() {
    let dict = open("lsa/tones.lsa");
    let entry = &entries_for(dict.as_ref(), "last word")[0];
    assert!(entry.starts_with("<style>") && entry.contains("prefers-color-scheme: dark"), "{entry}");
    assert!(
        entry.ends_with(concat!(
            r#"</style><div class="lsa-sound">"#,
            r#"<a class="lsa-play" href="sound://last word.wav" title="last word.wav">🔊</a> "#,
            r#"<span class="lsa-name">last word</span></div>"#,
        )),
        "{entry}"
    );
}

#[test]
fn a_sound_archive_locator_that_is_no_record_is_an_error() {
    let dict = open("lsa/tones.lsa");
    let first = headwords(dict.as_ref())[0].locator.to_raw();
    for raw in [0, first + 1, u64::MAX] {
        let result = dict.entry(EntryLocator::from_raw(raw));
        assert!(matches!(result, Err(FormatError::NoSuchEntry(_))), "{raw}: {result:?}");
    }
}

/// The number of samples in a 16-bit mono WAV, checking it is one.
fn wav_samples(bytes: &[u8]) -> usize {
    assert!(bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WAVE", "a WAV");
    assert_eq!(u16::from_le_bytes([bytes[22], bytes[23]]), 1, "mono");
    (bytes.len() - 44) / 2
}

#[test]
fn a_sound_archives_resources_are_its_sounds_as_wav_in_any_case_or_audio_extension() {
    let dict = open("lsa/tones.lsa");
    let mid = dict.resource("Mid.wav").unwrap().expect("Mid.wav");
    assert_eq!(wav_samples(&mid), 6000);
    for path in ["mid.wav", "MID", "Mid.ogg", "mid.MP3", "mid.spx", "/Mid.wav"] {
        assert_eq!(dict.resource(path).unwrap().as_ref(), Some(&mid), "{path}");
    }
    assert_eq!(wav_samples(&dict.resource("last word.wav").unwrap().unwrap()), 3000);
    assert_eq!(wav_samples(&dict.resource("empty.wav").unwrap().unwrap()), 0);
    for path in ["nope.wav", "Mid.png", "Mid.wav.wav", "sub/Mid.wav", ""] {
        assert_eq!(dict.resource(path).unwrap(), None, "{path}");
    }
}

#[test]
fn a_damaged_sound_archive_is_an_error_not_a_panic() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = std::fs::read(fixture("lsa/tones.lsa")).unwrap();
    for (name, damaged) in [
        ("cut.lsa", bytes[..40].to_vec()),
        ("signature.lsa", [b"X".as_slice(), &bytes[1..]].concat()),
        ("stream.lsa", {
            let mut b = bytes.clone();
            let middle = b.len() / 2;
            b[middle..].iter_mut().for_each(|x| *x = !*x);
            b
        }),
    ] {
        let path = dir.path().join(name);
        std::fs::write(&path, damaged).unwrap();
        let outcome = format::open(&path).and_then(|dict| {
            let words = dict.headwords().collect::<Result<Vec<_>, _>>()?;
            for word in &words {
                dict.entry(word.locator)?;
            }
            let sounds: Vec<_> = words.iter().map(|w| dict.resource(&format!("{}.wav", w.text))).collect();
            Ok(sounds.iter().filter(|s| matches!(s, Ok(Some(_)))).count())
        });
        match name {
            // The index is intact: the sounds whose pages are damaged are
            // missing or errors, never a panic.
            "stream.lsa" => assert!(!matches!(outcome, Ok(5)), "{name}: {outcome:?}"),
            _ => assert!(matches!(outcome, Err(FormatError::Corrupt(_))), "{name}: {outcome:?}"),
        }
    }
}

#[test]
fn unknown_suffix_is_unsupported() {
    let err = format::open(&fixture("loose-css/loose.css")).err().unwrap();
    assert!(matches!(err, FormatError::Unsupported(_)), "{err:?}");
}

#[test]
fn compressed_dsl_files_read_the_same_as_the_plain_one() {
    let plain = open("dsl/basic.dsl");
    let expected = cards(plain.as_ref());
    for file in ["dsl-dz/basic.dsl.dz", "dsl-dz/no-index.dsl.dz"] {
        let dict = open(file);
        assert_eq!(dict.metadata().title, "Basic DSL Test", "{file}");
        assert_eq!(dict.metadata().details.format, "DSL (dictzip)", "{file}");
        assert_eq!(dict.metadata().details.encoding.as_deref(), Some("UTF-16LE"), "{file}");
        assert_eq!(cards(dict.as_ref()), expected, "{file}");
        // Out of order too, so that no read relies on the one before.
        for (word, _) in expected.iter().rev() {
            assert_eq!(entries_for(dict.as_ref(), word), entries_for(plain.as_ref(), word), "{file}: {word}");
        }
    }
}

#[test]
fn a_damaged_compressed_dsl_file_is_an_error_not_a_panic() {
    let dir = tempfile::tempdir().unwrap();
    let mut bytes = std::fs::read(fixture("dsl-dz/basic.dsl.dz")).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle..].iter_mut().for_each(|b| *b = !*b);
    let path = dir.path().join("damaged.dsl.dz");
    std::fs::write(&path, bytes).unwrap();
    let outcome = format::open(&path).and_then(|dict| {
        dict.headwords()
            .map(|h| h.and_then(|h| dict.entry(h.locator)))
            .collect::<Result<Vec<_>, _>>()
    });
    assert!(outcome.is_err(), "{outcome:?}");
}

// --- Kindle (MOBI) dictionaries ---------------------------------------------

/// The entries for `word`, each after the adapter's stylesheet, which every
/// Kindle entry must start with.
fn kindle_entries(dict: &dyn Dictionary, word: &str) -> Vec<String> {
    entries_for(dict, word)
        .into_iter()
        .map(|entry| {
            let rest = entry.strip_prefix("<style>").unwrap_or_else(|| panic!("no stylesheet first: {entry}"));
            let (_, article) = rest.split_once("</style>").unwrap_or_else(|| panic!("unclosed stylesheet: {entry}"));
            article.to_owned()
        })
        .collect()
}

#[test]
fn kindle_dictionaries_are_recognised_by_their_file_name_suffix() {
    for name in ["a.mobi", "A.MOBI", "a.azw", "A.Azw", "a.prc", "A.PRC"] {
        assert!(format::is_dictionary_file(Path::new(name)), "{name}");
    }
    for name in ["a.azw3", "a.mobi.bak", ".mobi", "mobi"] {
        assert!(!format::is_dictionary_file(Path::new(name)), "{name}");
    }
}

#[test]
fn a_kindle_dictionarys_headwords_are_its_orth_entries_in_index_order() {
    let dict = open("mobi/basic.mobi");
    let words: Vec<String> = headwords(dict.as_ref()).into_iter().map(|h| h.text).collect();
    assert_eq!(words, ["apple", "bank", "bank", "long", "кот"]);
    assert_eq!(dict.headword_count(), 5);
}

#[test]
fn a_kindle_entry_is_its_article_after_the_stylesheet() {
    let dict = open("mobi/basic.mobi");
    assert_eq!(kindle_entries(dict.as_ref(), "кот"), ["<div><b>кот</b> a tomcat.</div>"]);
    assert_eq!(
        kindle_entries(dict.as_ref(), "long"),
        [format!("<div><b>long</b> {}</div>", "ж".repeat(2100))]
    );
}

#[test]
fn kindle_homographs_are_separate_entries_in_index_order() {
    let dict = open("mobi/basic.mobi");
    assert_eq!(
        kindle_entries(dict.as_ref(), "bank"),
        [
            "<div><b>bank</b> <sup>1</sup> the land beside a river.</div>",
            "<div><b>bank</b> <sup>2</sup> a place that keeps money.</div>",
        ]
    );
}

#[test]
fn kindle_locators_are_distinct_and_survive_persistence() {
    let dict = open("mobi/basic.mobi");
    let words = headwords(dict.as_ref());
    let mut raw: Vec<u64> = words.iter().map(|h| h.locator.to_raw()).collect();
    raw.sort();
    raw.dedup();
    assert_eq!(raw.len(), words.len(), "one locator per entry");

    let apple = words.iter().find(|h| h.text == "apple").unwrap();
    let reopened = open("mobi/basic.mobi");
    let restored = EntryLocator::from_raw(apple.locator.to_raw());
    assert!(reopened.entry(restored).unwrap().contains("a round fruit"));
}

#[test]
fn a_kindle_dictionary_reads_plain_utf8_keys() {
    let dict = open("mobi/plain-keys.mobi");
    let words: Vec<String> = headwords(dict.as_ref()).into_iter().map(|h| h.text).collect();
    assert_eq!(words, ["apple", "кот"]);
    assert_eq!(kindle_entries(dict.as_ref(), "кот"), ["<div><b>кот</b> a cat.</div>"]);
}

#[test]
fn a_kindle_dictionary_is_titled_by_its_exth_title_else_its_full_name() {
    let dict = open("mobi/basic.mobi");
    assert_eq!(dict.metadata().title, "Basic Kindle Test Dictionary");
    assert_eq!(dict.metadata().details.format, "Kindle (MOBI)");
    assert_eq!(open("mobi/plain-keys.mobi").metadata().title, "Plain Keys Test");
}

#[test]
fn a_kindle_dictionary_without_a_title_or_full_name_is_titled_by_its_file_name() {
    assert_eq!(open("mobi/untitled.mobi").metadata().title, "untitled");
}

/// `details.other` of `dict`, as string pairs.
fn other_details(dict: &dyn Dictionary) -> Vec<(&str, &str)> {
    dict.metadata().details.other.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect()
}

#[test]
fn a_kindle_dictionary_s_details_are_what_its_exth_declares() {
    let dict = open("mobi/metadata.mobi");
    let metadata = dict.metadata();
    assert_eq!(metadata.title, "Metadata Test");
    assert_eq!(metadata.description.as_deref(), Some("A <b>test</b> dictionary."));
    assert_eq!(metadata.details.format, "Kindle (MOBI)");
    assert_eq!(
        other_details(dict.as_ref()),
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
    let plain = open("mobi/plain-keys.mobi");
    assert_eq!(plain.metadata().description, None);
    assert_eq!(other_details(plain.as_ref()), [("Input language", "en"), ("Output language", "ru")], "from the locale codes");
    let untitled = open("mobi/untitled.mobi");
    assert_eq!(untitled.metadata().description, None);
    assert_eq!(other_details(untitled.as_ref()), []);
}

#[test]
fn azw_and_prc_files_open_as_kindle_dictionaries() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["basic.azw", "basic.prc"] {
        let path = dir.path().join(name);
        std::fs::copy(fixture("mobi/basic.mobi"), &path).unwrap();
        let dict = format::open(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(dict.metadata().title, "Basic Kindle Test Dictionary", "{name}");
        assert_eq!(kindle_entries(dict.as_ref(), "кот"), ["<div><b>кот</b> a tomcat.</div>"], "{name}");
    }
}

#[test]
fn kindle_index_redirects_are_headwords_redirecting_to_their_targets_key() {
    let dict = open("mobi/redirects.mobi");
    let words: Vec<String> = headwords(dict.as_ref()).into_iter().map(|h| h.text).collect();
    // `3-D`'s redirect to its own key and `nowhere`'s past the index are left out.
    assert_eq!(words, ["24/7", "3-D", "A", "a", "home", "house", "house", "twenty-four-seven"]);
    assert_eq!(dict.headword_count(), 8);
    let targets: Vec<(String, Option<String>)> = headwords(dict.as_ref())
        .into_iter()
        .filter(|h| ["24/7", "A", "home", "a"].contains(&h.text.as_str()))
        .map(|h| {
            let entry = dict.entry(h.locator).unwrap();
            (h.text, dict.redirect_target(&entry).map(str::to_owned))
        })
        .collect();
    assert_eq!(
        targets,
        [
            ("24/7".to_owned(), Some("twenty-four-seven".to_owned())),
            ("A".to_owned(), Some("a".to_owned())),
            ("a".to_owned(), None),
            ("home".to_owned(), Some("house".to_owned())),
        ]
    );
}

#[test]
fn a_kindle_locator_that_is_no_article_is_an_error() {
    let dict = open("mobi/basic.mobi");
    for raw in [0, u64::MAX] {
        assert!(dict.entry(EntryLocator::from_raw(raw)).is_err(), "{raw}");
    }
}

/// Where each of `dict`'s headwords leads: `Some(target)` for a redirect,
/// `None` for an article.
fn kindle_targets(dict: &dyn Dictionary) -> Vec<(String, Option<String>)> {
    headwords(dict)
        .into_iter()
        .map(|h| {
            let entry = dict.entry(h.locator).unwrap_or_else(|e| panic!("{}: {e}", h.text));
            let target = dict.redirect_target(&entry).map(str::to_owned);
            (h.text, target)
        })
        .collect()
}

#[test]
fn kindle_inflected_forms_are_headwords_redirecting_to_what_they_inflect() {
    let dict = open("mobi/inflections.mobi");
    let targets = kindle_targets(dict.as_ref());
    let mut sorted: Vec<(&str, &str)> = targets
        .iter()
        .filter_map(|(word, target)| Some((word.as_str(), target.as_deref()?)))
        .collect();
    sorted.sort();
    // "houses", a form of both homographs, counts once; failed rules and the
    // empty one give nothing.
    assert_eq!(
        sorted,
        [
            ("houses", "house"),
            ("housing", "house"),
            ("leaves", "leave"),
            ("left", "leave"),
            ("mothers-in-law", "mother-in-law"),
            ("ran", "run"),
            ("rehouses", "house"),
            ("rewind", "unwind"),
            ("running", "run"),
            ("runs", "run"),
            ("кошки", "кошка"),
        ]
    );
    assert_eq!(dict.headword_count(), targets.len() as u64);
}

#[test]
fn a_kindle_word_that_is_also_an_inflected_form_keeps_its_own_entry() {
    let dict = open("mobi/inflections.mobi");
    let left: Vec<Option<String>> =
        kindle_targets(dict.as_ref()).into_iter().filter(|(w, _)| w == "left").map(|(_, t)| t).collect();
    assert_eq!(left.len(), 2, "its own entry and the redirect: {left:?}");
    assert!(left.contains(&None) && left.contains(&Some("leave".to_owned())), "{left:?}");
    // Articles' locators sort before redirects' (the library lists a word's
    // entries in locator order).
    let first = &entries_for(dict.as_ref(), "left")[0];
    assert!(first.ends_with("<div><b>left</b> <i>adj.</i> on the west side.</div>"), "{first}");
}

#[test]
fn kindle_articles_are_no_redirects() {
    let dict = open("mobi/inflections.mobi");
    assert_eq!(kindle_entries(dict.as_ref(), "run"), ["<div><b>run</b> to move fast.</div>"]);
    assert_eq!(dict.redirect_target(&entries_for(dict.as_ref(), "run")[0]), None);
}

#[test]
fn a_kindle_stylesheet_sets_paragraphs_tight() {
    let dict = open("mobi/markup.mobi");
    let entry = entries_for(dict.as_ref(), "spacing").remove(0);
    let stylesheet = &entry[..entry.find("</style>").expect("a stylesheet")];
    assert!(stylesheet.contains("p { margin: 0; }"), "{stylesheet}");
}

#[test]
fn kindle_mobipocket_tags_are_unwrapped_and_page_breaks_dropped() {
    let dict = open("mobi/markup.mobi");
    assert_eq!(
        kindle_entries(dict.as_ref(), "mbp"),
        ["<b>mbp</b> numbered variant spoken head kept &lt;tag&gt;"]
    );
}

#[test]
fn kindle_scripts_forms_handlers_and_script_urls_are_dropped() {
    let dict = open("mobi/markup.mobi");
    assert_eq!(
        kindle_entries(dict.as_ref(), "unsafe"),
        ["<div class=\"a\"><b>unsafe</b>  <a>js</a> <img src=\"x.gif\"/></div>"]
    );
}

#[test]
fn kindle_document_wrappers_and_the_search_guide_are_dropped() {
    let dict = open("mobi/markup.mobi");
    assert_eq!(kindle_entries(dict.as_ref(), "wrapped"), ["<b>wrapped</b>"]);
}

#[test]
fn kindle_widths_and_heights_on_blocks_become_indents_and_spacing() {
    let dict = open("mobi/markup.mobi");
    assert_eq!(
        kindle_entries(dict.as_ref(), "spacing"),
        [concat!(
            "<div style=\"margin-left: 9px\">one</div><div style=\"margin-left: 18px; color: red\">two</div>",
            "<p align=\"left\" style=\"margin-top: 15px; margin-left: 0px\">three</p>",
            "<blockquote style=\"margin-left: 2em; text-indent: -2em\">hanging</blockquote>",
            "<div style=\"margin-top: 10px\"></div><p style=\"margin-top: 1em; margin-left: 0em\">four</p>",
            "<div>bad</div>",
            "<table width=\"100%\" bgcolor=\"#992211\"><tr><th widht=\"100%\" height=\"2px\"></th></tr></table>",
            "<hr width=\"10%\"/><img width=\"20\" height=\"10\" src=\"a.gif\"/>",
        )]
    );
}

#[test]
fn kindle_presentational_html_is_kept_and_formatting_left_open_is_closed() {
    let dict = open("mobi/markup.mobi");
    assert_eq!(
        kindle_entries(dict.as_ref(), "styled"),
        [concat!(
            "<font size=\"6\" color=\"#002984\"><b>styled</b></font> <blockquote align=\"left\">",
            "<span><font size=\"3\"><b>open</span> <i>tail</i></b></font>",
        )]
    );
}

#[test]
fn no_kindle_script_survives_whatever_the_markup() {
    let dict = open("mobi/markup.mobi");
    for headword in headwords(dict.as_ref()) {
        let entry = dict.entry(headword.locator).unwrap().to_ascii_lowercase();
        for banned in ["<script", "<form", "<input", "onclick", "onload", "onerror", "onmouseover", "javascript:", "mbp:"] {
            assert!(!entry.contains(banned), "{banned} in {}: {entry}", headword.text);
        }
    }
}

#[test]
fn a_kindle_filepos_link_to_another_entry_opens_its_headword() {
    let dict = open("mobi/links.mobi");
    assert_eq!(
        kindle_entries(dict.as_ref(), "ice cream"),
        ["<div><b>ice cream</b> a frozen sweet; <a href=\"entry://cat\">Cat</A>.</div>"]
    );
}

#[test]
fn kindle_filepos_links_open_the_whole_word_and_leading_nowhere_are_plain_text() {
    let dict = open("mobi/links.mobi");
    assert_eq!(
        kindle_entries(dict.as_ref(), "cat"),
        [concat!(
            "<div><b>cat</b> a pet that is not a <a href=\"entry://dog\">dog</a>; see also ",
            // Into the middle of the second homograph: the whole word.
            "<a class=\"x\" href=\"entry://dog\"><i>dog</i></a>, <a href=\"entry://ice%20cream\">ice cream</a>, ",
            // The same entry, the front matter, the back matter, past the
            // text, and no position at all.
            "above, <b>the guide</b>, the end, nowhere, bad ",
            "and <a name=\"kept\">an anchor</a>.</div>",
        )]
    );
}

#[test]
fn a_kindle_filepos_link_to_the_word_shown_is_plain_text() {
    let dict = open("mobi/links.mobi");
    assert_eq!(
        kindle_entries(dict.as_ref(), "dog"),
        [
            "<div><b>dog</b> <sup>1</sup> a pet that barks; not a <a href=\"entry://cat\">cat</a>; dog 2.</div>",
            "<div><b>dog</b> <sup>2</sup> to follow.</div>",
        ]
    );
}

#[test]
fn a_folder_scan_takes_a_kindle_dictionary_and_skips_a_kindle_e_book() {
    for name in ["basic.mobi", "drm.mobi", "kf8-only.mobi", "combined.mobi"] {
        assert!(format::is_dictionary_file(&fixture(&format!("mobi/{name}"))), "{name}");
    }
    assert!(!format::is_dictionary_file(&fixture("mobi/ebook.mobi")));
}

#[test]
fn a_kindle_suffixed_file_that_is_no_kindle_book_is_skipped_by_a_folder_scan() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes.prc");
    std::fs::write(&path, "plain text, not a Palm database").unwrap();
    assert!(!format::is_dictionary_file(&path));
}

#[test]
fn a_damaged_kindle_file_is_taken_by_a_folder_scan_to_show_why() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cut.mobi");
    let bytes = std::fs::read(fixture("mobi/basic.mobi")).unwrap();
    // The record list cut short, just after the database header.
    std::fs::write(&path, &bytes[..90]).unwrap();
    assert!(format::is_dictionary_file(&path));
    assert!(format::open(&path).is_err());
}

#[test]
fn kindle_refusals_say_why() {
    for (name, reason) in [
        ("drm.mobi", "This dictionary is DRM-protected and can't be read"),
        ("kf8-only.mobi", "KF8-only Kindle dictionaries aren't supported yet"),
        ("ebook.mobi", "Not a dictionary (no headword index)"),
    ] {
        let error = format::open(&fixture(&format!("mobi/{name}"))).err().unwrap_or_else(|| panic!("{name} opened"));
        assert_eq!(error.to_string(), reason, "{name}");
    }
}

#[test]
fn a_combined_kindle_file_is_read_through_its_mobi_6_part() {
    let dict = open("mobi/combined.mobi");
    let words: Vec<String> = headwords(dict.as_ref()).into_iter().map(|h| h.text).collect();
    assert_eq!(words, ["apple", "кот"]);
    assert_eq!(kindle_entries(dict.as_ref(), "кот"), ["<div><b>кот</b> a cat.</div>"]);
}

#[test]
fn a_kindle_image_points_at_its_highest_resolution_record() {
    let dict = open("mobi/images.mobi");
    assert_eq!(kindle_entries(dict.as_ref(), "glyph"), [r#"<b>glyph</b> /<img align="middle" src="img/3.gif"/>/"#]);
    assert_eq!(kindle_entries(dict.as_ref(), "picture"), [r#"<b>picture</b> <img src="img/5.jpg"/>"#]);
    assert_eq!(kindle_entries(dict.as_ref(), "chart"), [r#"<b>chart</b> <img alt="chart" src="img/6.png">"#]);
}

#[test]
fn a_kindle_image_whose_record_is_no_image_falls_back_to_a_lower_resolution() {
    let dict = open("mobi/images.mobi");
    assert_eq!(kindle_entries(dict.as_ref(), "fallback"), [r#"<b>fallback</b> <img src="img/1.gif"/>"#]);
}

#[test]
fn a_kindle_image_without_an_image_record_is_dropped() {
    let dict = open("mobi/images.mobi");
    assert_eq!(kindle_entries(dict.as_ref(), "missing"), ["<b>missing</b> ."]);
}

#[test]
fn kindle_images_are_the_dictionary_s_resources_by_recindex_and_kind() {
    let dict = open("mobi/images.mobi");
    let gif = dict.resource("img/3.gif").unwrap().expect("img/3.gif");
    assert!(gif.starts_with(b"GIF89a"));
    assert_ne!(dict.resource("img/1.gif").unwrap(), Some(gif), "each number is its own record");
    assert!(dict.resource("img/5.jpg").unwrap().expect("img/5.jpg").starts_with(&[0xff, 0xd8, 0xff]));
    assert!(dict.resource("img/6.png").unwrap().expect("img/6.png").starts_with(b"\x89PNG"));
    for missing in [
        "img/0.gif",
        "img/4.gif", // a RESC record
        "img/7.gif",
        "img/3.png", // the wrong kind
        "img/3",
        "img/x.gif",
        "img/-1.gif",
        "img/3.gif/x",
        "3.gif",
        "images/3.gif",
    ] {
        assert_eq!(dict.resource(missing).unwrap(), None, "{missing}");
    }
}
