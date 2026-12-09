//! The Kindle (MOBI 6) dictionary fixtures, written byte by byte.
//!
//! The layout follows `docs/research/mobi-format.md`. `kindling-mobi` was
//! considered and not used: it builds whole books from an OPF through
//! kindlegen's choices (and brings an image and CSS stack with it), while
//! these fixtures need exact control of the bytes: the extra-data flags and
//! trailing entries, a UTF-8 character split across two text records,
//! ORDT2 or plain keys, and (later) refusals such as a DRM flag.
//!
//! The text is PalmDOC-compressed by a small greedy LZ77 coder here, which
//! uses all three of PalmDOC's codes (literal runs, back-references and
//! space pairs).

use std::collections::BTreeMap;
use std::path::Path;

/// Text records hold this many bytes of text each, the last fewer.
const RECORD_SIZE: usize = 4096;

/// One article of a fixture dictionary.
pub struct Article {
    pub headword: &'static str,
    pub html: String,
    /// Its inflection groups (orth tag 42), each a list of rules.
    pub groups: Vec<Group>,
}

/// An inflection group: the rules (raw bytes) of its forms.
pub type Group = Vec<&'static [u8]>;

/// How the orthographic index stores its keys.
#[derive(Clone, Copy)]
pub enum Keys {
    /// Code 65002: each key byte indexes the ORDT2 table of UTF-16 units.
    Ordt,
    /// Code 65001: UTF-8 bytes.
    Utf8,
    /// Code 1252: Windows-1252 bytes.
    Cp1252,
}

/// A fixture dictionary: its text and how it is written.
pub struct Book {
    pub pdb_name: &'static str,
    pub full_name: &'static str,
    /// EXTH 503, the updated title.
    pub title: Option<&'static str>,
    pub keys: Keys,
    /// The text before the first article.
    pub front: String,
    /// In text order.
    pub articles: Vec<Article>,
    pub back: &'static str,
}

/// `basic.mobi`: the PalmDOC, UTF-8 dictionary with ORDT2 keys. Its text
/// spans two records, `long`'s article crossing from the first into the
/// second with a two-byte `ж` split between them. Text order (apple, bank,
/// bank, кот, long) differs from index order (apple, bank, bank, long, кот).
pub fn basic() -> Book {
    let articles = vec![
        article("apple", "<div><b>apple</b> <i>n.</i> a round fruit; яблоко.</div>"),
        article("bank", "<div><b>bank</b> <sup>1</sup> the land beside a river.</div>"),
        article("bank", "<div><b>bank</b> <sup>2</sup> a place that keeps money.</div>"),
        article("кот", "<div><b>кот</b> a tomcat.</div>"),
        article("long", &format!("<div><b>long</b> {}</div>", "ж".repeat(LONG_RUN))),
    ];
    let mut book = Book {
        pdb_name: "basic_test",
        full_name: "Basic Kindle (full name)",
        title: Some("Basic Kindle Test Dictionary"),
        keys: Keys::Ordt,
        front: "<html><head><guide></guide></head><body><p>Front matter of the basic test dictionary.</p><mbp:pagebreak/>"
            .to_owned(),
        articles,
        back: "</body></html>",
    };
    // Pad the front matter until the first record boundary splits a `ж` of
    // `long`'s run (which starts on an even or odd byte as the text before
    // it falls).
    let run_start = book.front.len()
        + book.articles[..4].iter().map(|a| a.html.len()).sum::<usize>()
        + "<div><b>long</b> ".len();
    if (RECORD_SIZE - run_start).is_multiple_of(2) {
        book.front.push(' ');
    }
    book
}

/// The length of `long`'s run of `ж`, in characters: past the first record.
pub const LONG_RUN: usize = 2100;

/// `plain-keys.mobi`: two articles with plain UTF-8 keys, no EXTH.
pub fn plain_keys() -> Book {
    Book {
        pdb_name: "plain_keys",
        full_name: "Plain Keys Test",
        title: None,
        keys: Keys::Utf8,
        front: "<html><body>".to_owned(),
        articles: vec![
            article("apple", "<div><b>apple</b> a fruit.</div>"),
            article("кот", "<div><b>кот</b> a cat.</div>"),
        ],
        back: "</body></html>",
    }
}

/// An orth entry without an article that redirects (tag 22) to another.
pub struct Redirect {
    pub key: &'static str,
    pub target: Target,
}

/// What a [`Redirect`] points to.
#[derive(Clone, Copy)]
pub enum Target {
    /// The `n`th (from 0) orth entry with an article whose key is this.
    Entry(&'static str, usize),
    /// This global entry number, as it is (to point outside the index).
    Number(u32),
}

/// `redirects.mobi`: plain UTF-8 keys, index redirects among the articles
/// (`24/7` to `twenty-four-seven`, `A` to `a`, `home` to the second of the
/// homographs `house`), one to its own key (`3-D`) and one to an entry
/// number past the index's end (`nowhere`).
pub fn redirects() -> (Book, Extra) {
    let book = Book {
        pdb_name: "redirects_test",
        full_name: "Redirects Test",
        title: None,
        keys: Keys::Utf8,
        front: "<html><body>".to_owned(),
        articles: vec![
            article("3-D", "<div><b>3-D</b> three-dimensional.</div>"),
            article("a", "<div><b>a</b> the first letter.</div>"),
            article("house", "<div><b>house</b> <sup>1</sup> a building to live in.</div>"),
            article("house", "<div><b>house</b> <sup>2</sup> to give a home to.</div>"),
            article("twenty-four-seven", "<div><b>twenty-four-seven</b> all the time.</div>"),
        ],
        back: "</body></html>",
    };
    let redirects = vec![
        Redirect { key: "24/7", target: Target::Entry("twenty-four-seven", 0) },
        Redirect { key: "3-D", target: Target::Entry("3-D", 0) },
        Redirect { key: "A", target: Target::Entry("a", 0) },
        Redirect { key: "home", target: Target::Entry("house", 1) },
        Redirect { key: "nowhere", target: Target::Number(999) },
    ];
    (book, Extra { redirects, ..Extra::default() })
}

/// `markup.mobi`: one article per kind of markup the adapter cleans up, in
/// the shapes the reference set uses (plain UTF-8 keys, one text record).
/// The front matter holds the Mobipocket search guide.
pub fn markup() -> Book {
    Book {
        pdb_name: "markup_test",
        full_name: "Markup Test",
        title: None,
        keys: Keys::Utf8,
        front: concat!(
            "<html><head><guide><reference title=\"Look up\" type=\"search\" onclick=\"index_search()\"/></guide></head>",
            "<body><a onclick=\"index_search('dic')\">Index</a><mbp:pagebreak/>",
        )
        .to_owned(),
        articles: vec![
            article(
                "mbp",
                concat!(
                    "<mbp:frameset><mbp:section><b>mbp</b> <mbp:nu>numbered</mbp:nu> <vr>variant</vr> ",
                    "<tts>spoken</tts><mbp:pagebreak/><MBP:PAGEBREAK /> <frontmatterhead>head</frontmatterhead> ",
                    "<defanghtml>kept &lt;tag&gt;</defanghtml></mbp:section></mbp:frameset>",
                ),
            ),
            article(
                "unsafe",
                concat!(
                    "<div onclick=\"index_search()\" OnMouseOver='x()' class=\"a\"><b>unsafe</b>",
                    "<script type=\"text/javascript\">alert(\"<b>\")</script><SCRIPT>go()</SCRIPT> ",
                    "<form name=\"f\"><input name=\"f\" type=\"hidden\" onload=\"open('#f')\"/>form text</form> ",
                    "<a href=\" JavaScript:alert(1)\">js</a> <img src=\"x.gif\" onerror=\"alert(1)\"/></div>",
                ),
            ),
            article(
                "wrapped",
                concat!(
                    "<html><head><guide><reference title=\"Look up\" onclick=\"index_search()\"/></guide></head>",
                    "<body topmargin=\"0\" leftmargin=\"3%\"><b>wrapped</b></body></html>",
                ),
            ),
            article(
                "spacing",
                concat!(
                    "<div width=\"9\">one</div><div width=\"18\" style=\"color: red\">two</div>",
                    "<p height=\"15\" width=\"0\" align=\"left\">three</p><blockquote width=\"-2em\">hanging</blockquote>",
                    "<div height=\"10\"></div><p height=\"1em\" width=\"0em\">four</p>",
                    "<div width=\"1;color:red\" height=\"-5\">bad</div>",
                    "<table width=\"100%\" bgcolor=\"#992211\"><tr><th widht=\"100%\" height=\"2px\"></th></tr></table>",
                    "<hr width=\"10%\"/><img width=\"20\" height=\"10\" src=\"a.gif\"/>",
                ),
            ),
            article(
                "styled",
                concat!(
                    "<font size=\"6\" color=\"#002984\"><b>styled</b></font> <blockquote align=\"left\">",
                    "<span><font size=\"3\"><b>open</span> <i>tail",
                ),
            ),
        ],
        back: "</body></html>",
    }
}

/// What a fixture holds beyond its articles: more EXTH records in record 0
/// (after the title's), the dictionary's input and output locale codes, and
/// index redirects.
pub struct Extra {
    pub exth: Vec<(u32, Vec<u8>)>,
    pub languages: (u32, u32),
    pub redirects: Vec<Redirect>,
}

impl Default for Extra {
    fn default() -> Self {
        // English to Russian.
        Self { exth: Vec::new(), languages: (0x09, 0x19), redirects: Vec::new() }
    }
}

/// `metadata.mobi`: one article, and every EXTH record the Dictionaries
/// page shows (two authors, a publisher, a description, the creator tool
/// and the languages), plus a cover offset (EXTH 201) that must not become
/// the icon.
pub fn metadata() -> (Book, Extra) {
    let text = |s: &str| s.as_bytes().to_vec();
    let number = |n: u32| n.to_be_bytes().to_vec();
    let book = Book {
        pdb_name: "metadata_test",
        full_name: "Metadata Test (full name)",
        title: Some("Metadata Test"),
        keys: Keys::Utf8,
        front: "<html><body>".to_owned(),
        articles: vec![article("apple", "<div><b>apple</b> a fruit.</div>")],
        back: "</body></html>",
    };
    let exth = vec![
        (100, text("Jane Doe")),
        (100, text("John Roe")),
        (101, text("Test Press")),
        (103, text("A <b>test</b> dictionary.")),
        (201, number(0)),
        (204, number(200)),
        (205, number(2)),
        (206, number(9)),
        (207, number(0)),
        (535, text("0730-890adc2")),
        (524, text("en")),
        (531, text("en-gb")),
        (532, text("ru")),
    ];
    (book, Extra { exth, languages: (0x09, 0x19), ..Extra::default() })
}

/// `untitled.mobi`: no EXTH, an empty full name and no locale codes, so
/// its title is its file name and it declares no languages.
pub fn untitled() -> (Book, Extra) {
    let book = Book {
        pdb_name: "untitled",
        full_name: "",
        title: None,
        keys: Keys::Utf8,
        front: "<html><body>".to_owned(),
        articles: vec![article("apple", "<div><b>apple</b> a fruit.</div>")],
        back: "</body></html>",
    };
    (book, Extra { languages: (0, 0), ..Extra::default() })
}

pub(crate) fn article(headword: &'static str, html: &str) -> Article {
    Article { headword, html: html.to_owned(), groups: Vec::new() }
}

fn inflected(headword: &'static str, html: &str, groups: Vec<Group>) -> Article {
    Article { headword, html: html.to_owned(), groups }
}

/// `inflections.mobi`: ORDT2 keys with an inflection index (code 65001)
/// whose rules use every opcode, and rules that fail.
pub fn inflections() -> Book {
    Book {
        pdb_name: "inflections",
        full_name: "Inflections Test",
        title: None,
        keys: Keys::Ordt,
        front: "<html><body>".to_owned(),
        articles: vec![
            inflected(
                "run",
                "<div><b>run</b> to move fast.</div>",
                vec![vec![
                    b"\x02s",          // runs: insert at the end
                    b"\x02gnin",       // running: inserted characters are stored reversed
                    b"\x03nu\x02na",   // ran: delete at the end, then insert there
                    b"\x03x",          // fails: deletes a byte that isn't there
                    b"\x05s",          // fails: not an opcode
                    b"",               // the headword itself: adds nothing
                    b"\x02s",          // runs again: counts once
                ]],
            ),
            inflected("house", "<div><b>house</b> <i>n.</i> a building.</div>", vec![vec![b"\x02s"]]),
            inflected(
                "house",
                "<div><b>house</b> <i>v.</i> to give a home to.</div>",
                // houses; housing, rehouses (insert at the start, then at the end).
                vec![vec![b"\x02s"], vec![b"\x02gni\x03e", b"\x01re\x02s"]],
            ),
            inflected(
                "leave",
                "<div><b>leave</b> to go away.</div>",
                vec![vec![b"\x02s", b"\x03evae\x02tfe"]], // leaves, left
            ),
            article("left", "<div><b>left</b> <i>adj.</i> on the west side.</div>"),
            inflected(
                "mother-in-law",
                "<div><b>mother-in-law</b> a spouse's mother.</div>",
                vec![vec![b"\x11s"]], // mothers-in-law: the cursor 7 back from the end
            ),
            inflected(
                "unwind",
                "<div><b>unwind</b> to undo a winding.</div>",
                vec![vec![b"\x04un\x01re"]], // rewind: delete at the start, then insert there
            ),
            inflected(
                "кошка",
                "<div><b>кошка</b> a cat.</div>",
                vec![vec![
                    b"\x03\xB0\xD0\x02\xB8\xD0", // кошки: on UTF-8 bytes
                    b"\x03\xB0",                 // fails: leaves half a character
                    b"\x13\x13s",                // fails: the cursor before the start
                ]],
            ),
        ],
        back: "</body></html>",
    }
}

/// Every inflected form of each of `inflections.mobi`'s orth entries, in
/// index order: what the rules give, failed ones and the headword itself
/// left out, each form once.
pub const INFLECTED_FORMS: &[(&str, &[&str])] = &[
    ("house", &["houses"]),
    ("house", &["houses", "housing", "rehouses"]),
    ("leave", &["leaves", "left"]),
    ("left", &[]),
    ("mother-in-law", &["mothers-in-law"]),
    ("run", &["runs", "running", "ran"]),
    ("unwind", &["rewind"]),
    ("кошка", &["кошки"]),
];

impl Book {
    /// The whole text, and each article's (headword, start, length,
    /// inflection groups), in index order: by key bytes, homographs in text
    /// order.
    pub fn text_and_index(&self) -> (Vec<u8>, Vec<IndexEntry<'_>>) {
        let mut text = self.front.clone().into_bytes();
        let mut index = Vec::new();
        for article in &self.articles {
            index.push((article.headword, text.len(), article.html.len(), article.groups.as_slice()));
            text.extend(article.html.as_bytes());
        }
        text.extend(self.back.as_bytes());
        // A stable sort keeps homographs in text order.
        index.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
        (text, index)
    }

    /// The `.mobi` file.
    pub fn write(&self) -> Vec<u8> {
        self.write_with(&Extra::default())
    }

    /// The orth index's entries: the articles' and `redirects`, by key
    /// bytes (an article before a redirect of the same key), each redirect
    /// given the global number of its target.
    pub fn orth_rows(&self, redirects: &[Redirect]) -> Vec<(&'static str, OrthValue)> {
        let (_, index) = self.text_and_index();
        let mut rows: Vec<(&'static str, Option<Target>, OrthValue)> = index
            .into_iter()
            .map(|(key, start, length, _)| (key, None, OrthValue::Article(start, length)))
            .chain(redirects.iter().map(|r| (r.key, Some(r.target), OrthValue::Redirect(0))))
            .collect();
        rows.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
        let articles: Vec<(&'static str, bool)> = rows.iter().map(|r| (r.0, r.1.is_none())).collect();
        rows.into_iter()
            .map(|(key, target, value)| match target {
                None => (key, value),
                Some(Target::Number(n)) => (key, OrthValue::Redirect(n)),
                Some(Target::Entry(to, nth)) => {
                    let n = articles
                        .iter()
                        .enumerate()
                        .filter(|&(_, &(k, is_article))| k == to && is_article)
                        .nth(nth)
                        .map(|(i, _)| i as u32)
                        .unwrap_or_else(|| panic!("no article {to} #{nth}"));
                    (key, OrthValue::Redirect(n))
                }
            })
            .collect()
    }

    /// The `.mobi` file, with `extra` in record 0 and its redirects in the
    /// orth index.
    pub fn write_with(&self, extra: &Extra) -> Vec<u8> {
        let (text, index) = self.text_and_index();
        let text_records = text_records(&text);
        let rows = self.orth_rows(&extra.redirects);
        // Article rows keep the index's order, so each takes the next
        // article's groups; redirects have none.
        let mut article_groups = index.iter().map(|e| e.3);
        let row_groups: Vec<&[Group]> = rows
            .iter()
            .map(|row| match row.1 {
                OrthValue::Article(..) => article_groups.next().unwrap(),
                OrthValue::Redirect(_) => &[],
            })
            .collect();
        let (groups, infl) = if row_groups.iter().any(|g| !g.is_empty()) {
            let (groups, infl) = inflection_index(&row_groups);
            (Some(groups), infl)
        } else {
            (None, Vec::new())
        };
        let orth = orth_index(self.keys, &rows, groups.as_deref());

        // Records: 0, the text, the orth index (meta, data), then the
        // inflection index (meta, data) if there is one.
        let first_orth = 1 + text_records.len();
        let first_infl = (!infl.is_empty()).then_some(first_orth + orth.len());
        let first_non_book = first_orth;
        let indexes = Indexes { orth: first_orth, infl: first_infl, first_non_book };
        let record0 = self.record0(&text, text_records.len(), &indexes, extra);
        let mut records = vec![record0];
        records.extend(text_records);
        records.extend(orth);
        records.extend(infl);
        pdb(self.pdb_name, &records)
    }

    pub(crate) fn record0(&self, text: &[u8], text_record_count: usize, indexes: &Indexes, extra: &Extra) -> Vec<u8> {
        let &Indexes { orth, infl, first_non_book } = indexes;
        const HEADER_LENGTH: u32 = 0xE8;
        let mut r = Vec::new();
        // PalmDOC header.
        put_u16(&mut r, 2); // PalmDOC compression
        put_u16(&mut r, 0);
        put_u32(&mut r, text.len() as u32);
        put_u16(&mut r, text_record_count as u16);
        put_u16(&mut r, RECORD_SIZE as u16);
        put_u16(&mut r, 0); // not encrypted
        put_u16(&mut r, 0);
        // MOBI header: every field we don't set is 0xFFFFFFFF ("none") or 0.
        let mut mobi = vec![0u8; HEADER_LENGTH as usize];
        let mut set = |at: usize, value: u32| mobi[at - 0x10..at - 0x10 + 4].copy_from_slice(&value.to_be_bytes());
        set(0x10, u32::from_be_bytes(*b"MOBI"));
        set(0x14, HEADER_LENGTH);
        set(0x18, 2); // a Mobipocket book
        set(0x1C, 65001); // UTF-8
        set(0x20, 0x1234_5678); // unique id
        set(0x24, 6); // file version
        set(0x28, orth as u32);
        for at in (0x2C..=0x4C).step_by(4) {
            set(at, u32::MAX); // inflection, names, keys and the extra indexes
        }
        if let Some(infl) = infl {
            set(0x2C, infl as u32);
        }
        set(0x50, first_non_book as u32);
        set(0x5C, 0x09); // English
        set(0x60, extra.languages.0);
        set(0x64, extra.languages.1);
        set(0x68, 6); // minimum reader version
        set(0x6C, u32::MAX); // no images
        let mut exth_records: Vec<(u32, &[u8])> = self.title.map(|title| (503, title.as_bytes())).into_iter().collect();
        exth_records.extend(extra.exth.iter().map(|(kind, data)| (*kind, data.as_slice())));
        set(0x80, if exth_records.is_empty() { 0 } else { 0x40 });
        // 0xF2: the extra-data flags (a u16), in the high half of the u32 at 0xF0.
        set(0xF0, u32::from(EXTRA_FLAGS));
        let exth = if exth_records.is_empty() { Vec::new() } else { exth(&exth_records) };
        let name_offset = 16 + mobi.len() + exth.len();
        mobi[0x54 - 0x10..0x58 - 0x10].copy_from_slice(&(name_offset as u32).to_be_bytes());
        mobi[0x58 - 0x10..0x5C - 0x10].copy_from_slice(&(self.full_name.len() as u32).to_be_bytes());
        r.extend(mobi);
        r.extend(exth);
        r.extend(self.full_name.as_bytes());
        // The full name is followed by padding, as kindlegen writes it.
        r.extend([0, 0]);
        pad(&mut r, 4);
        r
    }
}

/// Bit 0 (multibyte) and bit 1 (one trailing entry).
const EXTRA_FLAGS: u16 = 0x3;

/// An EXTH block of `(type, data)` records.
pub(crate) fn exth(records: &[(u32, &[u8])]) -> Vec<u8> {
    let mut body = Vec::new();
    for (kind, data) in records {
        put_u32(&mut body, *kind);
        put_u32(&mut body, data.len() as u32 + 8);
        body.extend(*data);
    }
    let mut out = b"EXTH".to_vec();
    put_u32(&mut out, body.len() as u32 + 12);
    put_u32(&mut out, records.len() as u32);
    out.extend(body);
    pad(&mut out, 4);
    out
}

/// The text cut into records of [`RECORD_SIZE`] bytes, each compressed and
/// followed by its trailing entries: the multibyte bytes (a copy of the
/// continuation bytes the next record starts with, then their count), then
/// one entry of two bytes and its size.
fn text_records(text: &[u8]) -> Vec<Vec<u8>> {
    text.chunks(RECORD_SIZE)
        .enumerate()
        .map(|(i, chunk)| {
            let mut record = palmdoc(chunk);
            let next = &text[((i + 1) * RECORD_SIZE).min(text.len())..];
            let continuation: Vec<u8> = next.iter().take(3).take_while(|&&b| b & 0xC0 == 0x80).copied().collect();
            record.extend(&continuation);
            record.push(continuation.len() as u8);
            // The trailing entry: its size (3, these bytes included) as a
            // backward varint ends it.
            record.extend([0xAA, 0xBB, 0x80 | 3]);
            record
        })
        .collect()
}

/// PalmDOC compression of `data`, greedily: the longest back-reference of
/// 3 to 10 bytes within 2047 back, else a space and a character as one
/// byte, else a literal.
pub fn palmdoc(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut literals: Vec<u8> = Vec::new();
    let flush = |out: &mut Vec<u8>, literals: &mut Vec<u8>| {
        for run in literals.chunks(8) {
            out.push(run.len() as u8);
            out.extend(run);
        }
        literals.clear();
    };
    let mut i = 0;
    while i < data.len() {
        let mut best = (0, 0);
        for distance in 1..=i.min(2047) {
            let mut length = 0;
            while length < 10 && i + length < data.len() && data[i + length - distance] == data[i + length] {
                length += 1;
            }
            if length > best.1 {
                best = (distance, length);
            }
        }
        if best.1 >= 3 {
            flush(&mut out, &mut literals);
            let value = 0x8000 | (best.0 << 3) as u16 | (best.1 - 3) as u16;
            put_u16(&mut out, value);
            i += best.1;
        } else if data[i] == b' ' && i + 1 < data.len() && (0x40..0x80).contains(&data[i + 1]) {
            flush(&mut out, &mut literals);
            out.push(data[i + 1] ^ 0x80);
            i += 2;
        } else if data[i] == 0 || (0x09..0x80).contains(&data[i]) {
            flush(&mut out, &mut literals);
            out.push(data[i]);
            i += 1;
        } else {
            literals.push(data[i]);
            i += 1;
        }
    }
    flush(&mut out, &mut literals);
    out
}

/// Where record 0 says the indexes are: the orth index, the inflection
/// index if any, and the first record after the book.
pub(crate) struct Indexes {
    pub orth: usize,
    pub infl: Option<usize>,
    pub first_non_book: usize,
}

/// What an orth entry holds.
#[derive(Clone, Copy, Debug)]
pub enum OrthValue {
    /// An article's start and length (tags 1 and 2).
    Article(usize, usize),
    /// A redirect to this global entry number (tag 22).
    Redirect(u32),
}

/// The orthographic index: a meta record (INDX header, TAGX, the ORDT
/// tables for ORDT keys) and one data record of entries with tags 1 (start)
/// and 2 (length), or tag 22 (a redirect) if any entry is one, and with
/// `groups`, each entry's inflection groups (tag 42: global entry numbers
/// in the inflection index).
pub(crate) fn orth_index(keys: Keys, entries: &[(&str, OrthValue)], groups: Option<&[Vec<u32>]>) -> Vec<Vec<u8>> {
    const HEADER: usize = 0xC0;
    // TAGX: tag 1 and 2, one value each, bits 0x01 and 0x02 of one control
    // byte; tag 22 at bit 0x04 if there are redirects; tag 42 in bits 0x18
    // if the book has inflections.
    let mut tagx = b"TAGX".to_vec();
    let mut tags: Vec<[u8; 4]> = vec![[1, 1, 0x01, 0], [2, 1, 0x02, 0]];
    if entries.iter().any(|e| matches!(e.1, OrthValue::Redirect(_))) {
        tags.push([22, 1, 0x04, 0]);
    }
    if groups.is_some() {
        tags.push([42, 1, GROUPS_MASK, 0]);
    }
    tags.push([0, 0, 0, 1]);
    put_u32(&mut tagx, 12 + 4 * tags.len() as u32);
    put_u32(&mut tagx, 1);
    for tag in tags {
        tagx.extend(tag);
    }

    // ORDT2: every UTF-16 unit the keys use, in order; a key byte is its
    // index in the table.
    let units: Vec<u16> = match keys {
        Keys::Ordt => {
            let set: std::collections::BTreeSet<u16> = entries.iter().flat_map(|e| e.0.encode_utf16()).collect();
            set.into_iter().collect()
        }
        Keys::Utf8 | Keys::Cp1252 => Vec::new(),
    };
    let key_bytes = |key: &str| -> Vec<u8> {
        match keys {
            Keys::Ordt => key.encode_utf16().map(|u| units.iter().position(|&x| x == u).unwrap() as u8).collect(),
            Keys::Utf8 => key.as_bytes().to_vec(),
            Keys::Cp1252 => crate::kindle_huff::cp1252(key),
        }
    };

    // The meta record.
    let mut meta = vec![0u8; HEADER];
    meta[..4].copy_from_slice(b"INDX");
    let set = |record: &mut Vec<u8>, at: usize, value: u32| record[at..at + 4].copy_from_slice(&value.to_be_bytes());
    set(&mut meta, 4, HEADER as u32);
    set(&mut meta, 24, 1); // one data record
    set(&mut meta, 28, match keys {
        Keys::Ordt => 65002,
        Keys::Utf8 => 65001,
        Keys::Cp1252 => 1252,
    });
    set(&mut meta, 32, 0x09);
    set(&mut meta, 36, entries.len() as u32);
    meta.extend(&tagx);
    if let Keys::Ordt = keys {
        let op1 = meta.len();
        meta.extend(b"ORDT");
        meta.extend(units.iter().map(|_| 0u8)); // ORDT1, unused
        pad(&mut meta, 4);
        let op2 = meta.len();
        meta.extend(b"ORDT");
        for &unit in &units {
            put_u16(&mut meta, unit);
        }
        set(&mut meta, 0xA4, 1); // one-byte key units
        set(&mut meta, 0xA8, units.len() as u32);
        set(&mut meta, 0xAC, op1 as u32);
        set(&mut meta, 0xB0, op2 as u32);
        set(&mut meta, 0xB4, HEADER as u32);
    }

    // The data record: header, entries, IDXT.
    let mut data = vec![0u8; HEADER];
    data[..4].copy_from_slice(b"INDX");
    set(&mut data, 4, HEADER as u32);
    set(&mut data, 12, 1);
    let mut offsets = Vec::new();
    for (i, &(key, value)) in entries.iter().enumerate() {
        offsets.push(data.len() as u16);
        let key = key_bytes(key);
        data.push(key.len() as u8);
        data.extend(&key);
        let entry_groups = groups.map(|g| g[i].as_slice()).unwrap_or_default();
        let (group_bits, group_prefix) = value_count(GROUPS_MASK, entry_groups);
        // Tag 42's byte count, if any, comes with the counts, before the values.
        match value {
            OrthValue::Article(start, length) => {
                data.push(0x03 | group_bits); // tags 1 and 2, one value each
                data.extend(group_prefix);
                data.extend(varint(start as u32));
                data.extend(varint(length as u32));
            }
            OrthValue::Redirect(target) => {
                data.push(0x04 | group_bits); // tag 22, one value
                data.extend(group_prefix);
                data.extend(varint(target));
            }
        }
        for &group in entry_groups {
            data.extend(varint(group));
        }
    }
    pad(&mut data, 2);
    let idxt = data.len();
    data.extend(b"IDXT");
    for offset in offsets {
        put_u16(&mut data, offset);
    }
    pad(&mut data, 4);
    set(&mut data, 20, idxt as u32);
    set(&mut data, 24, entries.len() as u32);
    vec![meta, data]
}

/// The orth index's control bits for tag 42 (inflection groups).
const GROUPS_MASK: u8 = 0x18;

/// The control bits saying that a tag with the two-bit `mask` has `values`,
/// and what goes before the values: nothing for up to two values, else (all
/// the mask's bits set) a varint giving their length in bytes.
fn value_count(mask: u8, values: &[u32]) -> (u8, Vec<u8>) {
    if values.len() < 3 {
        ((values.len() as u8) << mask.trailing_zeros(), Vec::new())
    } else {
        let bytes: usize = values.iter().map(|&v| varint(v).len()).sum();
        (mask, varint(bytes as u32))
    }
}

/// The inflection index for the orth entries' `entries` (each entry's
/// groups): a meta record (INDX header with code 65001, and the TAGX
/// kindlegen writes: tags 5, 26 and 27) and one data record holding a group
/// entry per inflection group (an empty key; tag 5, the inflection names,
/// all 0 as there is no CNCX; tag 26, the rules' entry numbers), then a
/// rule entry per distinct rule (the rule as its key, no tags). Also
/// returns each orth entry's group numbers.
fn inflection_index(entries: &[&[Group]]) -> (Vec<Vec<u32>>, Vec<Vec<u8>>) {
    const HEADER: usize = 0xC0;
    let groups: Vec<&Group> = entries.iter().flat_map(|e| e.iter()).collect();
    let mut rules: Vec<&[u8]> = Vec::new();
    for &rule in groups.iter().flat_map(|g| g.iter()) {
        if !rules.contains(&rule) {
            rules.push(rule);
        }
    }
    let rule_number = |rule: &[u8]| (groups.len() + rules.iter().position(|&r| r == rule).unwrap()) as u32;
    let mut numbers = Vec::new();
    let mut next = 0u32;
    for entry in entries {
        let count = entry.len() as u32;
        numbers.push((next..next + count).collect());
        next += count;
    }

    let mut tagx = b"TAGX".to_vec();
    let tags: [[u8; 4]; 4] = [[5, 1, 0x03, 0], [26, 1, 0x0C, 0], [27, 1, 0x30, 0], [0, 0, 0, 1]];
    put_u32(&mut tagx, 12 + 4 * tags.len() as u32);
    put_u32(&mut tagx, 1);
    for tag in tags {
        tagx.extend(tag);
    }
    let set = |record: &mut Vec<u8>, at: usize, value: u32| record[at..at + 4].copy_from_slice(&value.to_be_bytes());
    let total = groups.len() + rules.len();
    let mut meta = vec![0u8; HEADER];
    meta[..4].copy_from_slice(b"INDX");
    set(&mut meta, 4, HEADER as u32);
    set(&mut meta, 24, 1); // one data record
    set(&mut meta, 28, 65001);
    set(&mut meta, 32, u32::MAX);
    set(&mut meta, 36, total as u32);
    meta.extend(&tagx);

    let mut data = vec![0u8; HEADER];
    data[..4].copy_from_slice(b"INDX");
    set(&mut data, 4, HEADER as u32);
    set(&mut data, 12, 1);
    let mut offsets = Vec::new();
    for group in &groups {
        offsets.push(data.len() as u16);
        data.push(0); // the empty key
        let names = vec![0u32; group.len()];
        let rule_numbers: Vec<u32> = group.iter().map(|r| rule_number(r)).collect();
        let (name_bits, name_prefix) = value_count(0x03, &names);
        let (rule_bits, rule_prefix) = value_count(0x0C, &rule_numbers);
        data.push(name_bits | rule_bits);
        // Each tag's byte count, then the values, in tag order.
        data.extend(name_prefix);
        data.extend(rule_prefix);
        for &n in names.iter().chain(&rule_numbers) {
            data.extend(varint(n));
        }
    }
    for rule in &rules {
        offsets.push(data.len() as u16);
        data.push(rule.len() as u8);
        data.extend(*rule);
        data.push(0); // no tags
    }
    pad(&mut data, 2);
    let idxt = data.len();
    data.extend(b"IDXT");
    for offset in offsets {
        put_u16(&mut data, offset);
    }
    pad(&mut data, 4);
    set(&mut data, 20, idxt as u32);
    set(&mut data, 24, total as u32);
    (numbers, vec![meta, data])
}

/// A forward varint: 7 bits a byte, most significant first, the last byte
/// marked by its high bit.
fn varint(mut value: u32) -> Vec<u8> {
    let mut out = vec![0x80 | (value & 0x7F) as u8];
    value >>= 7;
    while value > 0 {
        out.insert(0, (value & 0x7F) as u8);
        value >>= 7;
    }
    out
}

/// A Palm database of `records`.
pub(crate) fn pdb(name: &str, records: &[Vec<u8>]) -> Vec<u8> {
    let mut out = vec![0u8; 78];
    out[..name.len()].copy_from_slice(name.as_bytes());
    out[60..68].copy_from_slice(b"BOOKMOBI");
    out[76..78].copy_from_slice(&(records.len() as u16).to_be_bytes());
    let mut offset = 78 + 8 * records.len() + 2;
    for (i, record) in records.iter().enumerate() {
        put_u32(&mut out, offset as u32);
        put_u32(&mut out, 2 * i as u32); // attributes 0, unique id
        offset += record.len();
    }
    out.extend([0, 0]); // the gap after the record list
    for record in records {
        out.extend(record);
    }
    out
}

pub(crate) fn put_u16(out: &mut Vec<u8>, value: u16) {
    out.extend(value.to_be_bytes());
}

pub(crate) fn put_u32(out: &mut Vec<u8>, value: u32) {
    out.extend(value.to_be_bytes());
}

/// Pads `out` with zeros to a multiple of `align` bytes.
pub(crate) fn pad(out: &mut Vec<u8>, align: usize) {
    out.resize(out.len().next_multiple_of(align), 0);
}

/// The records of the Palm database `bytes`, which [`pdb`] puts back
/// together once they are patched.
pub(crate) fn records_of(bytes: &[u8]) -> Vec<Vec<u8>> {
    let count = usize::from(u16::from_be_bytes([bytes[76], bytes[77]]));
    let starts: Vec<usize> = (0..count).map(|i| u32_at(bytes, 78 + 8 * i) as usize).collect();
    (0..count)
        .map(|i| bytes[starts[i]..starts.get(i + 1).copied().unwrap_or(bytes.len())].to_vec())
        .collect()
}

/// The big-endian `u32` at `at` in `bytes`.
pub(crate) fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap())
}

/// Overwrites the big-endian `u16` at `at` in `bytes` with `value`.
pub(crate) fn set_u16(bytes: &mut [u8], at: usize, value: u16) {
    bytes[at..at + 2].copy_from_slice(&value.to_be_bytes());
}

/// Overwrites the big-endian `u32` at `at` in `bytes` with `value`.
pub(crate) fn set_u32(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_be_bytes());
}

/// The fixtures, by file name, for the `mobi` crate's tests.
pub fn files() -> BTreeMap<&'static str, Vec<u8>> {
    let mut files = BTreeMap::from([
        ("basic.mobi", basic().write()),
        ("plain-keys.mobi", plain_keys().write()),
        ("inflections.mobi", inflections().write()),
    ]);
    files.insert("metadata.mobi", write(metadata()));
    files.insert("untitled.mobi", write(untitled()));
    files.insert("redirects.mobi", write(redirects()));
    files
}

fn write((book, extra): (Book, Extra)) -> Vec<u8> {
    book.write_with(&extra)
}

/// The same fixtures in `mobi/`, for the app's tests.
pub fn dictionary_files() -> BTreeMap<&'static str, Vec<u8>> {
    let mut files = BTreeMap::from([
        ("mobi/basic.mobi", basic().write()),
        ("mobi/plain-keys.mobi", plain_keys().write()),
        ("mobi/inflections.mobi", inflections().write()),
    ]);
    files.insert("mobi/metadata.mobi", write(metadata()));
    files.insert("mobi/untitled.mobi", write(untitled()));
    files.insert("mobi/redirects.mobi", write(redirects()));
    files
}

/// One orth index entry as the fixtures write it: headword, start, length
/// and inflection groups.
pub type IndexEntry<'a> = (&'static str, usize, usize, &'a [Group]);

/// Reads the fixtures in `dir` back through the `mobi` crate and checks
/// every headword and article, `inflections.mobi`'s inflected forms, and
/// that `basic.mobi` splits a character across its first record boundary.
pub fn verify(dir: &Path) {
    let books = [("basic.mobi", basic()), ("plain-keys.mobi", plain_keys()), ("inflections.mobi", inflections())];
    for (name, book) in books {
        let path = dir.join(name);
        let opened = mobi::Book::open(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let (text, index) = book.text_and_index();
        let keys: Vec<&str> = opened.orth_entries().iter().map(|e| e.key.as_str()).collect();
        let expected: Vec<&str> = index.iter().map(|e| e.0).collect();
        assert_eq!(keys, expected, "{name}");
        let map = opened.text_map().unwrap_or_else(|e| panic!("{name}: {e}"));
        for (entry, &(headword, start, length, _)) in opened.orth_entries().iter().zip(&index) {
            let article = entry.article.unwrap_or_else(|| panic!("{name} {headword}: no article"));
            assert_eq!((article.start as usize, article.length as usize), (start, length), "{name} {headword}");
            let locator = map.locate(article).unwrap_or_else(|_| panic!("{name} {headword}: not located"));
            let read = opened.read(locator).unwrap_or_else(|e| panic!("{name} {headword}: {e}"));
            assert_eq!(read.as_bytes(), &text[start..start + length], "{name} {headword}");
        }
    }
    let path = dir.join("inflections.mobi");
    let opened = mobi::Book::open(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let forms: Vec<(&str, Vec<String>)> =
        opened.orth_entries().iter().enumerate().map(|(i, e)| (e.key.as_str(), opened.inflected_forms(i))).collect();
    let expected: Vec<(&str, Vec<String>)> =
        INFLECTED_FORMS.iter().map(|&(key, forms)| (key, forms.iter().map(|&f| f.to_owned()).collect())).collect();
    assert_eq!(forms, expected, "inflections.mobi");
    verify_metadata(dir);
    verify_redirects(dir);
    let (text, _) = basic().text_and_index();
    assert!(text.len() > RECORD_SIZE && text[RECORD_SIZE] & 0xC0 == 0x80, "basic.mobi splits a character");
}

/// Reads `redirects.mobi` back: every key in index order, each article's
/// bounds and text, and each redirect's target number.
fn verify_redirects(dir: &Path) {
    let path = dir.join("redirects.mobi");
    let opened = mobi::Book::open(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let (book, extra) = redirects();
    let (text, _) = book.text_and_index();
    let rows = book.orth_rows(&extra.redirects);
    let map = opened.text_map().unwrap_or_else(|e| panic!("redirects.mobi: {e}"));
    assert_eq!(opened.orth_entries().len(), rows.len(), "redirects.mobi");
    for (entry, &(key, value)) in opened.orth_entries().iter().zip(&rows) {
        assert_eq!(entry.key, key, "redirects.mobi");
        match value {
            OrthValue::Article(start, length) => {
                let article = entry.article.unwrap_or_else(|| panic!("redirects.mobi {key}: no article"));
                assert_eq!((article.start as usize, article.length as usize), (start, length), "redirects.mobi {key}");
                assert_eq!(entry.redirect, None, "redirects.mobi {key}");
                let locator = map.locate(article).unwrap_or_else(|_| panic!("redirects.mobi {key}: not located"));
                let read = opened.read(locator).unwrap_or_else(|e| panic!("redirects.mobi {key}: {e}"));
                assert_eq!(read.as_bytes(), &text[start..start + length], "redirects.mobi {key}");
            }
            OrthValue::Redirect(n) => {
                assert_eq!((entry.article, entry.redirect), (None, Some(n)), "redirects.mobi {key}");
            }
        }
    }
}

/// The fixtures only the app's tests read, in `mobi/`.
pub fn app_only_files() -> BTreeMap<&'static str, Vec<u8>> {
    BTreeMap::from([("mobi/markup.mobi", markup().write())])
}

/// Reads `markup.mobi` in `dir` back through the `mobi` crate and checks
/// that every article reads as written.
pub fn verify_markup(dir: &Path) {
    let path = dir.join("markup.mobi");
    let opened = mobi::Book::open(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let map = opened.text_map().unwrap_or_else(|e| panic!("markup.mobi: {e}"));
    let read: Vec<(String, String)> = opened
        .orth_entries()
        .iter()
        .map(|entry| {
            let article = entry.article.unwrap_or_else(|| panic!("markup.mobi {}: no article", entry.key));
            let locator = map.locate(article).unwrap_or_else(|_| panic!("markup.mobi {}: not located", entry.key));
            let html = opened.read(locator).unwrap_or_else(|e| panic!("markup.mobi {}: {e}", entry.key));
            (entry.key.clone(), html)
        })
        .collect();
    let mut expected: Vec<(String, String)> =
        markup().articles.iter().map(|a| (a.headword.to_owned(), a.html.clone())).collect();
    expected.sort();
    assert_eq!(read, expected, "markup.mobi");
}

/// Checks that `metadata.mobi` and `untitled.mobi` read back with the
/// metadata they were written with.
fn verify_metadata(dir: &Path) {
    let open = |name: &str| {
        let path = dir.join(name);
        mobi::Book::open(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    };
    let book = open("metadata.mobi");
    assert_eq!(book.title(), Some("Metadata Test"), "metadata.mobi");
    assert_eq!(book.authors(), ["Jane Doe", "John Roe"], "metadata.mobi");
    assert_eq!(book.publishers(), ["Test Press"], "metadata.mobi");
    assert_eq!(book.input_language().as_deref(), Some("en-gb"), "metadata.mobi");
    let untitled = open("untitled.mobi");
    assert_eq!((untitled.title(), untitled.full_name()), (None, ""), "untitled.mobi");
    assert_eq!(untitled.input_language(), None, "untitled.mobi");
}
