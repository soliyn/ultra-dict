//! StarDict dictionaries (`docs/spec-v2.md`, "StarDict dictionaries"),
//! written byte by byte: a `.ifo` of `key=value` lines, a `.idx` of
//! NUL-terminated words each with its article's offset and size
//! (big-endian), and a `.dict` of the articles one after another.
//!
//! Each app fixture has its own folder under `stardict/`, since a
//! dictionary's files share its base name.

use std::collections::BTreeMap;
use std::path::Path;

/// A dictionary to write.
pub struct Dict {
    /// The `bookname` line, if any.
    pub bookname: Option<&'static str>,
    /// The `sametypesequence` line, if any.
    pub same_type_sequence: Option<&'static str>,
    /// The articles' bytes, written to the `.dict` in this order.
    pub articles: Vec<Vec<u8>>,
    /// The `.idx` records in file order: a word and its article's number.
    pub words: Vec<(&'static str, usize)>,
}

/// A dictionary's files.
pub struct Written {
    pub ifo: Vec<u8>,
    pub idx: Vec<u8>,
    pub dict: Vec<u8>,
}

impl Dict {
    pub fn write(&self) -> Written {
        let mut dict = Vec::new();
        let mut places = Vec::new();
        for article in &self.articles {
            places.push((dict.len() as u32, article.len() as u32));
            dict.extend(article);
        }
        let mut idx = Vec::new();
        for &(word, article) in &self.words {
            let (offset, size) = places[article];
            idx.extend(word.as_bytes());
            idx.push(0);
            idx.extend(offset.to_be_bytes());
            idx.extend(size.to_be_bytes());
        }
        let mut ifo = String::from("StarDict's dict ifo file\nversion=2.4.2\n");
        ifo.push_str(&format!("wordcount={}\nidxfilesize={}\n", self.words.len(), idx.len()));
        if let Some(name) = self.bookname {
            ifo.push_str(&format!("bookname={name}\n"));
        }
        if let Some(types) = self.same_type_sequence {
            ifo.push_str(&format!("sametypesequence={types}\n"));
        }
        Written { ifo: ifo.into_bytes(), idx, dict }
    }
}

/// `plain`: plain-text (`m`) articles, `apple` and `pome` sharing one.
pub fn plain() -> Dict {
    Dict {
        bookname: Some("Plain StarDict Test Dictionary"),
        same_type_sequence: Some("m"),
        articles: vec![
            b"a round fruit\r\nof the rose family & <Malus>".to_vec(),
            b"a long yellow fruit".to_vec(),
            "кот: a tomcat".as_bytes().to_vec(),
        ],
        words: vec![("apple", 0), ("banana", 1), ("pome", 0), ("кот", 2)],
    }
}

/// `untitled`: `plain` without a `bookname`.
fn untitled() -> Dict {
    Dict { bookname: None, ..plain() }
}

// --- Content types (#122) ---------------------------------------------------

/// `types`: no `sametypesequence`, so each field starts with its type
/// character: an `h` (HTML) article, a `g` (Pango) one, two of two text
/// fields each (`t` and `m`; `y` and `l`), and one of unsupported types
/// (`k`, `w`, an upper-case `X` with its length, and an unknown `q`).
pub fn types() -> Dict {
    let mut unsupported = b"k<ks/>\0w''wiki''\0X".to_vec();
    unsupported.extend(3u32.to_be_bytes());
    unsupported.extend(b"abcq?\0");
    Dict {
        bookname: Some("StarDict Content Types Test Dictionary"),
        same_type_sequence: None,
        articles: vec![
            b"h<p>An <b>HTML</b> article <script>document.title = 'x'</script></p>\0".to_vec(),
            b"g<b>bold</b> &amp; <span foreground=\"red\">red</span>\nnext\0".to_vec(),
            "t'æpl\0mapple, a fruit\0".as_bytes().to_vec(),
            "yねこ\0lold & text\0".as_bytes().to_vec(),
            unsupported,
        ],
        words: vec![("html", 0), ("pango", 1), ("apple", 2), ("neko", 3), ("unsupported", 4)],
    }
}

/// Reads `ifo` back through the `stardict` crate: its title, every word,
/// and every article (rendered, so checked only for being read).
fn verify_types(ifo: &Path) {
    let name = ifo.display();
    let expected = types();
    let opened = stardict::Dictionary::open(ifo).unwrap_or_else(|e| panic!("{name}: {e}"));
    assert_eq!(opened.info().bookname(), expected.bookname, "{name}");
    let index = opened.index().unwrap_or_else(|e| panic!("{name}: {e}"));
    let read: Vec<(String, u64, u32)> = index.entries().map(|e| (e.word, e.offset, e.size)).collect();
    let words: Vec<&str> = read.iter().map(|(word, _, _)| word.as_str()).collect();
    let expected_words: Vec<&str> = expected.words.iter().map(|(word, _)| *word).collect();
    assert_eq!(words, expected_words, "{name}");
    for (word, offset, size) in &read {
        let html = opened.article(*offset, *size).unwrap_or_else(|e| panic!("{name} {word}: {e}"));
        assert!(!html.is_empty(), "{name} {word}");
    }
}

// --- End of content types ----------------------------------------------------

/// `dir/stem.ifo`, `.idx` and `.dict` for `dict`.
fn insert(files: &mut BTreeMap<&'static str, Vec<u8>>, names: [&'static str; 3], dict: &Dict) {
    let Written { ifo, idx, dict } = dict.write();
    for (name, bytes) in names.into_iter().zip([ifo, idx, dict]) {
        files.insert(name, bytes);
    }
}

/// The fixtures, by file name, for the `stardict` crate's tests.
pub fn files() -> BTreeMap<&'static str, Vec<u8>> {
    let mut files = BTreeMap::new();
    insert(&mut files, ["plain.ifo", "plain.idx", "plain.dict"], &plain());
    insert(&mut files, ["types.ifo", "types.idx", "types.dict"], &types());
    insert(&mut files, ["xdxf.ifo", "xdxf.idx", "xdxf.dict"], &xdxf());
    files
}

/// The fixtures under `stardict/`, for the app's tests.
pub fn dictionary_files() -> BTreeMap<&'static str, Vec<u8>> {
    let mut files = BTreeMap::new();
    insert(&mut files, ["stardict/plain/plain.ifo", "stardict/plain/plain.idx", "stardict/plain/plain.dict"], &plain());
    insert(
        &mut files,
        ["stardict/untitled/untitled.ifo", "stardict/untitled/untitled.idx", "stardict/untitled/untitled.dict"],
        &untitled(),
    );
    insert(&mut files, ["stardict/types/types.ifo", "stardict/types/types.idx", "stardict/types/types.dict"], &types());
    insert(&mut files, ["stardict/xdxf/xdxf.ifo", "stardict/xdxf/xdxf.idx", "stardict/xdxf/xdxf.dict"], &xdxf());
    files
}

/// Reads `ifo` back through the `stardict` crate: its title, and every
/// word's article as written.
pub(crate) fn verify_one(ifo: &Path, expected: &Dict) {
    let name = ifo.display();
    let opened = stardict::Dictionary::open(ifo).unwrap_or_else(|e| panic!("{name}: {e}"));
    assert_eq!(opened.info().bookname(), expected.bookname, "{name}");
    let index = opened.index().unwrap_or_else(|e| panic!("{name}: {e}"));
    let read: Vec<(String, u64, u32)> = index.entries().map(|e| (e.word, e.offset, e.size)).collect();
    let words: Vec<&str> = read.iter().map(|(word, _, _)| word.as_str()).collect();
    let expected_words: Vec<&str> = expected.words.iter().map(|(word, _)| *word).collect();
    assert_eq!(words, expected_words, "{name}");
    for ((word, offset, size), (_, article)) in read.iter().zip(&expected.words) {
        let html = opened.article(*offset, *size).unwrap_or_else(|e| panic!("{name} {word}: {e}"));
        let text = String::from_utf8_lossy(&expected.articles[*article]).replace("\r\n", "\n");
        let last_line = text.lines().last().unwrap().replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        assert!(html.ends_with(&format!("{last_line}</div>")), "{name} {word}: {html}");
    }
}

/// Reads the app's fixtures in `dir` (`src-tauri/tests/fixtures`) back.
pub fn verify_dictionaries(dir: &Path) {
    verify_one(&dir.join("stardict/plain/plain.ifo"), &plain());
    verify_one(&dir.join("stardict/untitled/untitled.ifo"), &untitled());
    verify_types(&dir.join("stardict/types/types.ifo"));
    verify_xdxf(&dir.join("stardict/xdxf/xdxf.ifo"));
}

/// Reads the crate's fixtures in `dir` back.
pub fn verify(dir: &Path) {
    verify_one(&dir.join("plain.ifo"), &plain());
    verify_types(&dir.join("types.ifo"));
    verify_xdxf(&dir.join("xdxf.ifo"));
}

// --- Pictures and sounds (#123) ---------------------------------------------

/// The `stardict/media/` folder's picture beside its dictionaries, also in
/// `res/` under the same name in another colour, which wins.
const MEDIA_RES_PICTURE: [u8; 3] = [0x00, 0xa0, 0x00];
const MEDIA_LOOSE_PICTURE: [u8; 3] = [0x00, 0x00, 0xc0];

/// `media`: a resource list (`r`) naming a picture and a sound in `res/`, a
/// video, an attachment and a line without a prefix.
pub fn media() -> Dict {
    Dict {
        bookname: Some("Media StarDict Test Dictionary"),
        same_type_sequence: Some("r"),
        articles: vec![b"img:pic/apple.png\nsnd:apple.wav\r\nvdo:film 1.avi\natt:notes&more.txt\n\nreadme#1.txt\n".to_vec()],
        words: vec![("apple", 0)],
    }
}

/// `inline`: an article of inline WAV data then picture data
/// (`sametypesequence=WP`), the WAV preceded by its length.
pub fn inline() -> Dict {
    let wav = crate::wav_square();
    let mut article = (wav.len() as u32).to_be_bytes().to_vec();
    article.extend(&wav);
    article.extend(crate::png_checker(2, [0xc0, 0x00, 0x00]));
    Dict {
        bookname: Some("Inline Media StarDict Test Dictionary"),
        same_type_sequence: Some("WP"),
        articles: vec![article],
        words: vec![("chime", 0)],
    }
}

/// The fixtures under `stardict/media/`: `media` and `inline`, sharing the
/// folder's `res/` and the loose files beside them.
pub fn media_files() -> BTreeMap<&'static str, Vec<u8>> {
    let mut files = BTreeMap::new();
    insert(&mut files, ["stardict/media/media.ifo", "stardict/media/media.idx", "stardict/media/media.dict"], &media());
    insert(&mut files, ["stardict/media/inline.ifo", "stardict/media/inline.idx", "stardict/media/inline.dict"], &inline());
    files.insert("stardict/media/res/pic/apple.png", crate::png_checker(2, [0xff, 0x00, 0x00]));
    files.insert("stardict/media/res/apple.wav", crate::wav_square());
    files.insert("stardict/media/res/both.png", crate::png_checker(2, MEDIA_RES_PICTURE));
    files.insert("stardict/media/both.png", crate::png_checker(2, MEDIA_LOOSE_PICTURE));
    files.insert("stardict/media/beside.png", crate::png_checker(3, MEDIA_LOOSE_PICTURE));
    files
}

/// Reads `stardict/media/` back through the `stardict` crate: each
/// article's media, and the inline data as resources.
pub fn verify_media(dir: &Path) {
    let dir = dir.join("stardict/media");
    let media = stardict::Dictionary::open(&dir.join("media.ifo")).expect("media.ifo");
    let entry = media.index().expect("media.idx").into_entries().next().expect("apple");
    let html = media.article(entry.offset, entry.size).expect("apple");
    for part in [r#"src="pic/apple.png""#, r#"href="sound://apple.wav""#, r#"src="film%201.avi""#, "notes&amp;more.txt", "readme#1.txt"] {
        assert!(html.contains(part), "media apple: {part} in {html}");
    }
    assert_eq!(media.resource("both.png").expect("both.png"), Some(crate::png_checker(2, MEDIA_RES_PICTURE)));

    let inline = stardict::Dictionary::open(&dir.join("inline.ifo")).expect("inline.ifo");
    let entry = inline.index().expect("inline.idx").into_entries().next().expect("chime");
    let html = inline.article(entry.offset, entry.size).expect("chime");
    let path = |prefix: &str| {
        let start = html.find(prefix).unwrap_or_else(|| panic!("inline chime: {prefix} in {html}")) + prefix.len();
        html[start..start + html[start..].find('"').unwrap()].to_owned()
    };
    let sound = inline.resource(&path(r#"href="sound://"#)).expect("inline sound");
    assert_eq!(sound, Some(crate::wav_square()), "inline chime's sound");
    let picture = inline.resource(&path(r#"src=""#)).expect("inline picture");
    assert_eq!(picture, Some(crate::png_checker(2, [0xc0, 0x00, 0x00])), "inline chime's picture");
}

// --- XDXF (`x`) articles ---------------------------------------------------

/// `xdxf`: XDXF articles; `cat` uses every tag the old XDXF has that
/// real dictionaries use, links to `dog` and has a colour that tries to
/// inject a style, and `dog` leaves a tag open.
pub fn xdxf() -> Dict {
    Dict {
        bookname: Some("XDXF StarDict Test Dictionary"),
        same_type_sequence: Some("x"),
        articles: vec![
            concat!(
                "<k>cat</k>\n",
                "<blockquote><tr>kæt</tr> <abr>n.</abr> <dtrn>a small pet</dtrn>, ",
                "<c c=\"red\">see</c> <kref>dog</kref>; <ex>the cat sat</ex> <co>common</co></blockquote>\n",
                "<c c=\"red;background:url(x)\">safe</c> <foo>unknown</foo> &quot;q&quot;",
            )
            .as_bytes()
            .to_vec(),
            b"<k>dog</k>\n<dtrn>a loyal pet</dtrn> <b>unclosed".to_vec(),
        ],
        words: vec![("cat", 0), ("dog", 1)],
    }
}

/// Reads `ifo`, written from [`xdxf`], back through the `stardict` crate:
/// each article renders as XDXF, its headword line first.
fn verify_xdxf(ifo: &Path) {
    let name = ifo.display();
    let opened = stardict::Dictionary::open(ifo).unwrap_or_else(|e| panic!("{name}: {e}"));
    let index = opened.index().unwrap_or_else(|e| panic!("{name}: {e}"));
    let words: Vec<(String, u64, u32)> = index.entries().map(|e| (e.word, e.offset, e.size)).collect();
    assert_eq!(words.iter().map(|(word, _, _)| word.as_str()).collect::<Vec<_>>(), ["cat", "dog"], "{name}");
    for (word, offset, size) in &words {
        let html = opened.article(*offset, *size).unwrap_or_else(|e| panic!("{name} {word}: {e}"));
        let start = format!("<div class=\"stardict-xdxf\"><div class=\"xdxf-k\">{word}</div>");
        assert!(html.starts_with(&start), "{name} {word}: {html}");
    }
}
