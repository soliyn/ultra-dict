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
    if (RECORD_SIZE - run_start) % 2 == 0 {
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

fn article(headword: &'static str, html: &str) -> Article {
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
        let (text, index) = self.text_and_index();
        let text_records = text_records(&text);
        let (groups, infl) = if index.iter().any(|e| !e.3.is_empty()) {
            let (groups, infl) = inflection_index(&index);
            (Some(groups), infl)
        } else {
            (None, Vec::new())
        };
        let orth = orth_index(self.keys, &index, groups.as_deref());

        // Records: 0, the text, the orth index (meta, data), then the
        // inflection index (meta, data) if there is one.
        let first_orth = 1 + text_records.len();
        let first_infl = (!infl.is_empty()).then_some(first_orth + orth.len());
        let first_non_book = first_orth;
        let record0 = self.record0(&text, text_records.len(), first_orth, first_infl, first_non_book);
        let mut records = vec![record0];
        records.extend(text_records);
        records.extend(orth);
        records.extend(infl);
        pdb(self.pdb_name, &records)
    }

    fn record0(
        &self,
        text: &[u8],
        text_record_count: usize,
        orth: usize,
        infl: Option<usize>,
        first_non_book: usize,
    ) -> Vec<u8> {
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
        set(0x60, 0x09);
        set(0x64, 0x19); // English to Russian
        set(0x68, 6); // minimum reader version
        set(0x6C, u32::MAX); // no images
        set(0x80, if self.title.is_some() { 0x40 } else { 0 });
        // 0xF2: the extra-data flags (a u16), in the high half of the u32 at 0xF0.
        set(0xF0, u32::from(EXTRA_FLAGS));
        let exth = self.title.map(|title| exth(&[(503, title.as_bytes())])).unwrap_or_default();
        let name_offset = 16 + mobi.len() + exth.len();
        mobi[0x54 - 0x10..0x58 - 0x10].copy_from_slice(&(name_offset as u32).to_be_bytes());
        mobi[0x58 - 0x10..0x5C - 0x10].copy_from_slice(&(self.full_name.len() as u32).to_be_bytes());
        r.extend(mobi);
        r.extend(exth);
        r.extend(self.full_name.as_bytes());
        // The full name is followed by padding, as kindlegen writes it.
        r.extend([0, 0]);
        while r.len() % 4 != 0 {
            r.push(0);
        }
        r
    }
}

/// Bit 0 (multibyte) and bit 1 (one trailing entry).
const EXTRA_FLAGS: u16 = 0x3;

/// An EXTH block of `(type, data)` records.
fn exth(records: &[(u32, &[u8])]) -> Vec<u8> {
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
    while out.len() % 4 != 0 {
        out.push(0);
    }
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

/// The orthographic index: a meta record (INDX header, TAGX, the ORDT
/// tables for ORDT keys) and one data record of entries with tags 1 (start)
/// and 2 (length), and with `groups`, each entry's inflection groups (tag
/// 42: global entry numbers in the inflection index).
fn orth_index(keys: Keys, entries: &[IndexEntry<'_>], groups: Option<&[Vec<u32>]>) -> Vec<Vec<u8>> {
    const HEADER: usize = 0xC0;
    // TAGX: tag 1 and 2, one value each, bits 0x01 and 0x02 of one control
    // byte; tag 42 in bits 0x0C if the book has inflections.
    let mut tagx = b"TAGX".to_vec();
    let mut tags: Vec<[u8; 4]> = vec![[1, 1, 0x01, 0], [2, 1, 0x02, 0]];
    if groups.is_some() {
        tags.push([42, 1, 0x0C, 0]);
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
        Keys::Utf8 => Vec::new(),
    };
    let key_bytes = |key: &str| -> Vec<u8> {
        match keys {
            Keys::Ordt => key.encode_utf16().map(|u| units.iter().position(|&x| x == u).unwrap() as u8).collect(),
            Keys::Utf8 => key.as_bytes().to_vec(),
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
    });
    set(&mut meta, 32, 0x09);
    set(&mut meta, 36, entries.len() as u32);
    meta.extend(&tagx);
    if let Keys::Ordt = keys {
        let op1 = meta.len();
        meta.extend(b"ORDT");
        meta.extend(units.iter().map(|_| 0u8)); // ORDT1, unused
        while meta.len() % 4 != 0 {
            meta.push(0);
        }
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
    for (i, &(key, start, length, _)) in entries.iter().enumerate() {
        offsets.push(data.len() as u16);
        let key = key_bytes(key);
        data.push(key.len() as u8);
        data.extend(&key);
        let entry_groups = groups.map(|g| g[i].as_slice()).unwrap_or_default();
        let (bits, prefix) = value_count(0x0C, entry_groups);
        data.push(0x03 | bits); // tags 1 and 2, one value each, and tag 42
        // Tag 42's byte count, if any, comes with the counts, before the values.
        data.extend(prefix);
        data.extend(varint(start as u32));
        data.extend(varint(length as u32));
        for &group in entry_groups {
            data.extend(varint(group));
        }
    }
    while data.len() % 2 != 0 {
        data.push(0);
    }
    let idxt = data.len();
    data.extend(b"IDXT");
    for offset in offsets {
        put_u16(&mut data, offset);
    }
    while data.len() % 4 != 0 {
        data.push(0);
    }
    set(&mut data, 20, idxt as u32);
    set(&mut data, 24, entries.len() as u32);
    vec![meta, data]
}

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

/// The inflection index for `entries`: a meta record (INDX header with code
/// 65001, and the TAGX kindlegen writes: tags 5, 26 and 27) and one data
/// record holding a group entry per inflection group (an empty key; tag 5,
/// the inflection names, all 0 as there is no CNCX; tag 26, the rules'
/// entry numbers), then a rule entry per distinct rule (the rule as its
/// key, no tags). Also returns each orth entry's group numbers.
fn inflection_index(entries: &[IndexEntry<'_>]) -> (Vec<Vec<u32>>, Vec<Vec<u8>>) {
    const HEADER: usize = 0xC0;
    let groups: Vec<&Group> = entries.iter().flat_map(|e| e.3.iter()).collect();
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
        let count = entry.3.len() as u32;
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
    while data.len() % 2 != 0 {
        data.push(0);
    }
    let idxt = data.len();
    data.extend(b"IDXT");
    for offset in offsets {
        put_u16(&mut data, offset);
    }
    while data.len() % 4 != 0 {
        data.push(0);
    }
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
fn pdb(name: &str, records: &[Vec<u8>]) -> Vec<u8> {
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

fn put_u16(out: &mut Vec<u8>, value: u16) {
    out.extend(value.to_be_bytes());
}

fn put_u32(out: &mut Vec<u8>, value: u32) {
    out.extend(value.to_be_bytes());
}

/// The fixtures, by file name, for the `mobi` crate's tests.
pub fn files() -> BTreeMap<&'static str, Vec<u8>> {
    BTreeMap::from([
        ("basic.mobi", basic().write()),
        ("plain-keys.mobi", plain_keys().write()),
        ("inflections.mobi", inflections().write()),
    ])
}

/// The same fixtures in `mobi/`, for the app's tests.
pub fn dictionary_files() -> BTreeMap<&'static str, Vec<u8>> {
    BTreeMap::from([
        ("mobi/basic.mobi", basic().write()),
        ("mobi/plain-keys.mobi", plain_keys().write()),
        ("mobi/inflections.mobi", inflections().write()),
    ])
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
            let locator = map.locate(article).unwrap_or_else(|| panic!("{name} {headword}: not located"));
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
    let (text, _) = basic().text_and_index();
    assert!(text.len() > RECORD_SIZE && text[RECORD_SIZE] & 0xC0 == 0x80, "basic.mobi splits a character");
}
