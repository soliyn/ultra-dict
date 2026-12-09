//! The Kindle fixtures beyond `kindle.rs`'s PalmDOC ones: HUFF/CDIC text
//! with the multibyte trailing flag, Windows-1252 text and keys with text
//! past the header's text length, the limits, and damaged articles.
//!
//! The HUFF/CDIC coder here is a canonical Huffman code over a phrase
//! dictionary, laid out the way `docs/research/mobi-format.md` says the
//! reader decodes it: codes of one length are contiguous, longer codes are
//! numerically smaller, and a phrase's index is its length's "max code"
//! minus its code, so the dictionary lists the phrases by code length, and
//! within a length by code, highest first. It has codes both shorter and
//! longer than 8 bits (terminal and non-terminal first bytes), phrases
//! longer than a byte, and one phrase stored compressed.

use std::collections::BTreeMap;
use std::path::Path;

use crate::kindle::{Article, Book, Extra, Indexes, Keys, OrthValue, pdb, put_u16, put_u32};

/// The whole text, and each article's (headword, start, length), in index
/// order: these books have no inflections.
fn text_and_index(book: &Book) -> (Vec<u8>, Vec<(&'static str, usize, usize)>) {
    let (text, index) = book.text_and_index();
    (text, index.into_iter().map(|(headword, start, length, _)| (headword, start, length)).collect())
}

/// The orth index of articles given as (headword, start, length).
fn orth_index(keys: Keys, articles: &[(&str, usize, usize)]) -> Vec<Vec<u8>> {
    let entries: Vec<(&str, OrthValue)> =
        articles.iter().map(|&(key, start, length)| (key, OrthValue::Article(start, length))).collect();
    crate::kindle::orth_index(keys, &entries, None)
}

/// `s` in Windows-1252, which must hold every character of it.
pub fn cp1252(s: &str) -> Vec<u8> {
    let (bytes, _, unmappable) = encoding_rs::WINDOWS_1252.encode(s);
    assert!(!unmappable, "{s:?} isn't Windows-1252");
    bytes.into_owned()
}

/// The largest phrase a CDIC entry can store (15 bits of length).
const MAX_PHRASE: usize = 0x7FFF;

/// A phrase dictionary and its Huffman code.
struct Huffman {
    /// Each phrase, in dictionary order, as decoded.
    phrases: Vec<Vec<u8>>,
    /// Each phrase's code: (value, length in bits).
    codes: Vec<(u32, u8)>,
    /// The phrases stored compressed: their stored bytes.
    compressed: BTreeMap<usize, Vec<u8>>,
    /// Per code length 1 to 32: (min code, max code) as the HUFF record
    /// stores them.
    ranges: [(u32, u32); 33],
}

impl Huffman {
    /// A code for `phrases` (every single byte is added first), weighted by
    /// how often a greedy longest-match tokenizer uses each over `texts`,
    /// plus `extra` uses given by phrase.
    fn build(phrases: &[&[u8]], texts: &[&[u8]], extra: &[(&[u8], u64)]) -> Self {
        let mut symbols: Vec<Vec<u8>> = (0..=255u8).map(|b| vec![b]).collect();
        symbols.extend(phrases.iter().map(|p| p.to_vec()));
        let mut weights = vec![1u64; symbols.len()];
        for text in texts {
            for i in tokenize(&symbols, text) {
                weights[i] += 1;
            }
        }
        for (phrase, uses) in extra {
            let i = symbols.iter().position(|s| s == phrase).expect("a known phrase");
            weights[i] += uses;
        }
        let lengths = huffman_lengths(&weights);
        let longest = *lengths.iter().max().unwrap();
        assert!(longest <= 32, "a code is longer than 32 bits");

        // Dictionary order: by code length, then by the order given.
        let mut order: Vec<usize> = (0..symbols.len()).collect();
        order.sort_by_key(|&i| (lengths[i], i));
        let phrases: Vec<Vec<u8>> = order.iter().map(|&i| symbols[i].clone()).collect();
        let lengths: Vec<u8> = order.iter().map(|&i| lengths[i]).collect();

        let count = |l: u8| lengths.iter().filter(|&&x| x == l).count() as u32;
        let mut ranges = [(0u32, 0u32); 33];
        let mut codes = vec![(0u32, 0u8); phrases.len()];
        let mut code = 0u32;
        for l in (1..=longest).rev() {
            let k = count(l);
            let base = lengths.iter().filter(|&&x| x < l).count() as u32;
            let min = code;
            // The j-th phrase of this length (in dictionary order) gets
            // code `min + k - 1 - j`, so that `max - code` is its index.
            ranges[usize::from(l)] = (min, (min + k + base).wrapping_sub(1));
            let mut j = 0;
            for (i, &length) in lengths.iter().enumerate() {
                if length == l {
                    codes[i] = (min + k - 1 - j, l);
                    j += 1;
                }
            }
            code = (min + k).div_ceil(2);
        }
        Self { phrases, codes, compressed: BTreeMap::new(), ranges }
    }

    /// The dictionary index of `phrase`.
    fn index(&self, phrase: &[u8]) -> usize {
        self.phrases.iter().position(|p| p == phrase).expect("a known phrase")
    }

    /// `indices` coded, most significant bit first, padded with zero bits
    /// (which start the longest code, longer than any padding).
    fn encode(&self, indices: &[usize]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut bits = 0u64;
        let mut held = 0u32;
        for &i in indices {
            let (code, length) = self.codes[i];
            bits = (bits << length) | u64::from(code);
            held += u32::from(length);
            while held >= 8 {
                held -= 8;
                out.push((bits >> held) as u8);
            }
        }
        if held > 0 {
            out.push((bits << (8 - held)) as u8);
        }
        out
    }

    /// `text` tokenized greedily and coded.
    fn compress(&self, text: &[u8]) -> Vec<u8> {
        self.encode(&tokenize(&self.phrases, text))
    }

    /// Stores phrase `phrase` compressed, coded from single bytes.
    fn store_compressed(&mut self, phrase: &[u8]) {
        let i = self.index(phrase);
        let singles: Vec<usize> = phrase.iter().map(|&b| self.index(&[b])).collect();
        self.compressed.insert(i, self.encode(&singles));
    }

    /// The HUFF record and the CDIC records, `1 << bits` phrases each.
    fn records(&self, bits: u32) -> Vec<Vec<u8>> {
        let mut huff = b"HUFF".to_vec();
        put_u32(&mut huff, 0x18);
        put_u32(&mut huff, 0x18);
        put_u32(&mut huff, 0x18 + 1024);
        huff.resize(0x18, 0);
        for top in 0..=255u32 {
            put_u32(&mut huff, self.first_byte(top));
        }
        for &(min, max) in &self.ranges[1..] {
            put_u32(&mut huff, min);
            put_u32(&mut huff, max);
        }

        let mut records = vec![huff];
        let per_record = 1usize << bits;
        for (n, chunk) in self.phrases.chunks(per_record).enumerate() {
            let mut entries = Vec::new();
            let mut offsets = Vec::new();
            for (j, phrase) in chunk.iter().enumerate() {
                offsets.push(2 * chunk.len() + entries.len());
                let (stored, raw) = match self.compressed.get(&(n * per_record + j)) {
                    Some(stored) => (stored, false),
                    None => (phrase, true),
                };
                assert!(stored.len() <= MAX_PHRASE);
                put_u16(&mut entries, stored.len() as u16 | if raw { 0x8000 } else { 0 });
                entries.extend(stored);
            }
            let mut cdic = b"CDIC".to_vec();
            put_u32(&mut cdic, 0x10);
            put_u32(&mut cdic, self.phrases.len() as u32);
            put_u32(&mut cdic, bits);
            for offset in offsets {
                put_u16(&mut cdic, offset as u16);
            }
            cdic.extend(entries);
            records.push(cdic);
        }
        records
    }

    /// The HUFF table entry for codes whose first byte is `top`: the code
    /// length, the terminal flag (a code of at most 8 bits) and its max
    /// code; or, for longer codes, the shortest length with that first
    /// byte, not terminal.
    fn first_byte(&self, top: u32) -> u32 {
        let mut shortest_long = None;
        for &(code, length) in &self.codes {
            if length <= 8 {
                let shift = 8 - u32::from(length);
                if code << shift <= top && top < (code + 1) << shift {
                    return (self.ranges[usize::from(length)].1 << 8) | 0x80 | u32::from(length);
                }
            } else if code >> (length - 8) == top {
                shortest_long = Some(shortest_long.map_or(length, |s: u8| s.min(length)));
            }
        }
        u32::from(shortest_long.expect("a complete code covers every first byte"))
    }
}

/// `text` as phrase indices: at each position the longest phrase that
/// matches.
fn tokenize(phrases: &[Vec<u8>], text: &[u8]) -> Vec<usize> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let best = (0..phrases.len())
            .filter(|&i| text[at..].starts_with(&phrases[i]))
            .max_by_key(|&i| (phrases[i].len(), std::cmp::Reverse(i)))
            .expect("every byte is a phrase");
        out.push(best);
        at += phrases[best].len();
    }
    out
}

/// Huffman code lengths for `weights`, ties broken by position.
fn huffman_lengths(weights: &[u64]) -> Vec<u8> {
    use std::cmp::Reverse;
    use std::collections::BinaryHeap;
    let n = weights.len();
    let mut parent = vec![usize::MAX; 2 * n];
    let mut heap: BinaryHeap<Reverse<(u64, usize)>> = weights.iter().enumerate().map(|(i, &w)| Reverse((w, i))).collect();
    let mut next = n;
    while heap.len() > 1 {
        let Reverse((wa, a)) = heap.pop().unwrap();
        let Reverse((wb, b)) = heap.pop().unwrap();
        parent[a] = next;
        parent[b] = next;
        heap.push(Reverse((wa + wb, next)));
        next += 1;
    }
    (0..n)
        .map(|mut i| {
            let mut depth = 0u8;
            while parent[i] != usize::MAX {
                i = parent[i];
                depth += 1;
            }
            depth
        })
        .collect()
}

/// The trailing entries after a text record for extra-data `flags`, when
/// the text continues with `next`: for bit 0 the multibyte bytes (the
/// continuation bytes `next` starts with, then their count), then for each
/// higher bit, lowest first, an entry whose last byte gives its size.
fn trailing_entries(flags: u16, next: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    if flags & 1 != 0 {
        let continuation: Vec<u8> = next.iter().take(3).take_while(|&&b| b & 0xC0 == 0x80).copied().collect();
        out.extend(&continuation);
        out.push(continuation.len() as u8);
    }
    for bit in 1..16u8 {
        if flags & (1 << bit) != 0 {
            // Entries of different sizes, so a wrong order shows.
            let filler = vec![0xA0 | bit; usize::from(bit)];
            out.extend(&filler);
            out.push(0x80 | (filler.len() as u8 + 1));
        }
    }
    out
}

/// What [`assemble`] writes.
struct Layout<'a> {
    book: &'a Book,
    /// 2 PalmDOC, 0x4448 HUFF/CDIC.
    compression: u16,
    /// 65001 or 1252.
    encoding: u32,
    /// The header's text length.
    text_length: usize,
    text_records: Vec<Vec<u8>>,
    orth: Vec<Vec<u8>>,
    /// The HUFF and CDIC records, after the orth index.
    huff: Vec<Vec<u8>>,
    extra_flags: u16,
    /// EXTH records beyond the book's title.
    exth: Vec<(u32, Vec<u8>)>,
}

/// The file: record 0, the text records, the orth index, then HUFF/CDIC.
fn assemble(layout: Layout<'_>) -> Vec<u8> {
    let first_orth = 1 + layout.text_records.len();
    let huff_at = first_orth + layout.orth.len();
    let mut record0 = layout.book.record0(&[], layout.text_records.len(), &Indexes { orth: first_orth, infl: None, first_non_book: first_orth }, &Extra { exth: layout.exth, ..Extra::default() });
    let set = |r: &mut Vec<u8>, at: usize, value: u32| r[at..at + 4].copy_from_slice(&value.to_be_bytes());
    record0[0..2].copy_from_slice(&layout.compression.to_be_bytes());
    set(&mut record0, 4, layout.text_length as u32);
    set(&mut record0, 0x1C, layout.encoding);
    if !layout.huff.is_empty() {
        set(&mut record0, 0x70, huff_at as u32);
        set(&mut record0, 0x74, layout.huff.len() as u32);
    }
    record0[0xF2..0xF4].copy_from_slice(&layout.extra_flags.to_be_bytes());
    let mut records = vec![record0];
    records.extend(layout.text_records);
    records.extend(layout.orth);
    records.extend(layout.huff);
    pdb(layout.book.pdb_name, &records)
}

/// `text` cut into records holding `sizes` bytes (the last the rest),
/// each coded by `huffman` and followed by its trailing entries.
fn huff_text_records(huffman: &Huffman, text: &[u8], sizes: &[usize], flags: u16) -> Vec<Vec<u8>> {
    let mut records = Vec::new();
    let mut at = 0;
    for i in 0..=sizes.len() {
        let end = sizes.get(i).map_or(text.len(), |&size| at + size);
        let mut record = huffman.compress(&text[at..end]);
        record.extend(trailing_entries(flags, &text[end..]));
        records.push(record);
        at = end;
    }
    records
}

/// The sizes of `huff.mobi`'s first two text records, decompressed: under
/// 4096, as in Collins (4090, 4065).
pub const HUFF_RECORD_SIZES: [usize; 2] = [4090, 4065];

/// `huff.mobi`: HUFF/CDIC, UTF-8 text, ORDT2 keys, extra-data flags 0x3
/// (multibyte and one entry). Its first record ends inside a `ж` of
/// `long`'s run; `wolf` starts in record 2, `tea` crosses into record 3,
/// and `zebra` lies in record 3.
pub fn huff() -> Book {
    let mut book = Book {
        pdb_name: "huff_test",
        full_name: "HUFF/CDIC Test",
        title: Some("HUFF/CDIC Test Dictionary"),
        keys: Keys::Ordt,
        front: "<html><head><guide></guide></head><body><p>Front matter of the HUFF/CDIC test dictionary.</p><mbp:pagebreak/>"
            .to_owned(),
        articles: vec![
            article("apple", "<div><b>apple</b> <i>n.</i> a round fruit; яблоко.</div>"),
            article("bank", "<div><b>bank</b> <sup>1</sup> the land beside a river.</div>"),
            article("bank", "<div><b>bank</b> <sup>2</sup> a place that keeps money.</div>"),
            article("кот", "<div><b>кот</b> a tomcat.</div>"),
            article("long", &format!("<div><b>long</b> {}</div>", "ж".repeat(2000))),
            article("wolf", "<div><b>wolf</b> a wild animal of the dog family; волк.</div>"),
            article("tea", &format!("<div><b>tea</b> {}</div>", "a cup of tea; ".repeat(300))),
            article("zebra", "<div><b>zebra</b> a striped animal; зебра.</div>"),
        ],
        back: "</body></html>",
    };
    // Pad the front matter until the first record ends inside a `ж`.
    let run_start = book.front.len()
        + book.articles[..4].iter().map(|a| a.html.len()).sum::<usize>()
        + "<div><b>long</b> ".len();
    if (HUFF_RECORD_SIZES[0] - run_start).is_multiple_of(2) {
        book.front.push(' ');
    }
    book
}

fn huff_write(book: &Book) -> Vec<u8> {
    let (text, index) = text_and_index(book);
    let mut huffman = Huffman::build(
        &[b"<div><b>", b"</b> ", b"</div>", "жжжж".as_bytes(), b"a cup of tea; ", b" the "],
        &[&text],
        &[],
    );
    huffman.store_compressed(b"<div><b>");
    let flags = 0x3;
    let text_records = huff_text_records(&huffman, &text, &HUFF_RECORD_SIZES, flags);
    assemble(Layout {
        book,
        compression: 0x4448,
        encoding: 65001,
        text_length: text.len(),
        text_records,
        orth: orth_index(book.keys, &index),
        huff: huffman.records(8),
        extra_flags: flags,
        exth: Vec::new(),
    })
}

/// The script past `cp1252.mobi`'s text length, as Merriam-Webster's.
pub const OVERRUN: &str = "<script>function index_search(){}</script>";

/// `cp1252.mobi`'s title (EXTH 503) and author (EXTH 100), in Windows-1252.
pub const CP1252_TITLE: &str = "Windows-1252 Test — Café";
pub const CP1252_AUTHOR: &str = "Jürgen Müller";

/// `cp1252.mobi`: HUFF/CDIC, Windows-1252 text and plain 1252 keys,
/// extra-data flags 0x6 (two entries, no multibyte), and [`OVERRUN`] in its
/// last record past the header's text length.
pub fn cp1252_book() -> Book {
    Book {
        pdb_name: "cp1252_test",
        full_name: "Windows-1252 Test",
        // In EXTH 503, written in Windows-1252: see `cp1252_write`.
        title: None,
        keys: Keys::Cp1252,
        front: "<html><body><p>Front matter.</p>".to_owned(),
        articles: vec![
            article("café", "<div><b>café</b> a small restaurant \u{2014} \u{201C}coffee house\u{201D}.</div>"),
            article("naïve", "<div><b>naïve</b> innocent; costs \u{20AC}0.</div>"),
            article("résumé", "<div><b>résumé</b> a summary \u{2026}</div>"),
            article("zone", "<div><b>zone</b> an area.</div>"),
        ],
        back: "</body></html>",
    }
}

/// `book`'s text in Windows-1252 and its index: (headword, start, length)
/// in index order (by key bytes, homographs in text order).
fn cp1252_text_and_index(book: &Book) -> (Vec<u8>, Vec<(&'static str, usize, usize)>) {
    let mut text = cp1252(&book.front);
    let mut index = Vec::new();
    for article in &book.articles {
        let html = cp1252(&article.html);
        index.push((article.headword, text.len(), html.len()));
        text.extend(html);
    }
    text.extend(cp1252(book.back));
    index.sort_by_key(|e| cp1252(e.0));
    (text, index)
}

fn cp1252_write(book: &Book) -> Vec<u8> {
    let (text, index) = cp1252_text_and_index(book);
    let mut records_text = text.clone();
    records_text.extend(OVERRUN.as_bytes());
    let huffman = Huffman::build(&[b"<div><b>", b"</b> ", b"</div>"], &[&records_text], &[]);
    let flags = 0x6;
    let text_records = huff_text_records(&huffman, &records_text, &[], flags);
    assemble(Layout {
        book,
        compression: 0x4448,
        encoding: 1252,
        text_length: text.len(),
        text_records,
        orth: orth_index(book.keys, &index),
        huff: huffman.records(8),
        extra_flags: flags,
        exth: vec![(503, cp1252(CP1252_TITLE)), (100, cp1252(CP1252_AUTHOR))],
    })
}

/// The reader's limits: a text record decompresses to at most this.
const RECORD_LIMIT: usize = 64 * 1024;
/// And an article is at most this long.
const ARTICLE_LIMIT: usize = 16 * 1024 * 1024;
/// `limits.mobi`'s full records: two big phrases each.
const FULL_RECORDS: usize = 257;
/// The big phrase: the longest a CDIC entry stores.
const BIG: usize = MAX_PHRASE;
const _: () = assert!(2 * BIG <= RECORD_LIMIT && 3 * BIG > RECORD_LIMIT && FULL_RECORDS * 2 * BIG > ARTICLE_LIMIT);

/// `limits.mobi`'s articles: (headword, start, length), in index order.
pub fn limits_index() -> Vec<(&'static str, usize, usize)> {
    let over = FULL_RECORDS * 2 * BIG;
    vec![
        // In record 1: reads.
        ("fine", 0, 10),
        // Over the article limit, within the text: refused.
        ("huge", 0, ARTICLE_LIMIT + 1),
        // In the record that holds a phrase nested past the depth limit.
        ("loop", over + 4096, 10),
        // In the record that decompresses past the record limit.
        ("over", over, 10),
    ]
}

/// `limits.mobi` (the `mobi` crate's only): HUFF/CDIC, no trailing
/// entries. Records 1 to [`FULL_RECORDS`] each decompress to two
/// 32,767-byte phrases (65,534 bytes, under the record limit, together
/// past the article limit); the next decompresses to three (over the
/// record limit); the last uses a phrase stored compressed as its own code.
fn limits_write() -> Vec<u8> {
    let big = vec![b'x'; BIG];
    let looped = b"<loop>".to_vec();
    let uses = (FULL_RECORDS * 2 + 3) as u64;
    let mut huffman = Huffman::build(&[&big, &looped], &[], &[(&big, uses), (&looped, 1)]);
    let (b, l) = (huffman.index(&big), huffman.index(&looped));
    huffman.compressed.insert(l, huffman.encode(&[l]));
    let mut text_records = vec![huffman.encode(&[b, b]); FULL_RECORDS];
    text_records.push(huffman.encode(&[b, b, b]));
    let mut last = vec![l];
    last.extend(b"abcdefghijklmnop".iter().map(|&c| huffman.index(&[c])));
    text_records.push(huffman.encode(&last));
    let book = Book {
        pdb_name: "limits_test",
        full_name: "Limits Test",
        title: None,
        keys: Keys::Utf8,
        front: String::new(),
        articles: Vec::new(),
        back: "",
    };
    assemble(Layout {
        book: &book,
        compression: 0x4448,
        encoding: 65001,
        // What the reader takes the damaged records' sizes to be (4096).
        text_length: FULL_RECORDS * 2 * BIG + 2 * 4096,
        text_records,
        orth: orth_index(Keys::Utf8, &limits_index()),
        huff: huffman.records(8),
        extra_flags: 0,
        exth: Vec::new(),
    })
}

/// `damaged-article.mobi`: PalmDOC, UTF-8, ORDT2 keys, flags 0x3, like
/// `basic.mobi`, with its second text record damaged (it starts with a
/// back-reference before the record's start). `broken`'s article covers
/// that record; `apple`'s lies in the first, `zebra`'s in the third.
pub fn damaged() -> Book {
    Book {
        pdb_name: "damaged_test",
        full_name: "Damaged Article Test",
        title: None,
        keys: Keys::Ordt,
        front: "<html><body><p>Front matter.</p>".to_owned(),
        articles: vec![
            article("apple", "<div><b>apple</b> a fruit.</div>"),
            article("broken", &format!("<div><b>broken</b> {}</div>", "ы".repeat(4100))),
            article("zebra", "<div><b>zebra</b> a striped animal.</div>"),
        ],
        back: "</body></html>",
    }
}

fn damaged_write() -> Vec<u8> {
    let mut bytes = damaged().write();
    let at = 78 + 8 * 2;
    let record2 = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
    bytes[record2..record2 + 2].copy_from_slice(&[0xBF, 0xFF]);
    bytes
}

/// How much text each of `damaged-huff.mobi`'s text records but the last
/// decompresses to, and how many there are.
const DAMAGED_HUFF_RECORDS: [usize; 5] = [1000; 5];

/// `damaged-huff.mobi`: HUFF/CDIC, UTF-8, ORDT2 keys, no trailing entries,
/// its text records decompressing to 1000 bytes each (the last the rest),
/// the second damaged (it starts with a phrase that nests itself), so its
/// size can't be known. `apple`'s article lies in record 1, `broken`'s runs
/// from record 1 into record 2, `inside`'s starts in record 2, and
/// `zebra`'s lies past 1000 + 4096 bytes, where taking the damaged record
/// to be 4096 bytes would place it in the readable record 3.
pub fn damaged_huff() -> Book {
    Book {
        pdb_name: "damaged_huff_test",
        full_name: "Damaged HUFF Test",
        title: None,
        keys: Keys::Ordt,
        front: "<html><body><p>Front matter.</p>".to_owned(),
        articles: vec![
            article("apple", "<div><b>apple</b> a fruit.</div>"),
            article("broken", &format!("<div><b>broken</b> {}</div>", "ы".repeat(600))),
            article("inside", &format!("<div><b>inside</b> {}</div>", "a long article; ".repeat(255))),
            article("zebra", "<div><b>zebra</b> a striped animal.</div>"),
        ],
        back: "</body></html>",
    }
}

fn damaged_huff_write() -> Vec<u8> {
    let book = damaged_huff();
    let (text, index) = text_and_index(&book);
    let looped: &[u8] = b"<loop>";
    let mut huffman = Huffman::build(&[b"<div><b>", b"</b> ", b"</div>", looped], &[&text], &[(looped, 1)]);
    let l = huffman.index(looped);
    huffman.compressed.insert(l, huffman.encode(&[l]));
    let mut text_records = huff_text_records(&huffman, &text, &DAMAGED_HUFF_RECORDS, 0);
    let second = &text[DAMAGED_HUFF_RECORDS[0]..DAMAGED_HUFF_RECORDS[0] + DAMAGED_HUFF_RECORDS[1]];
    let mut codes = vec![l];
    codes.extend(tokenize(&huffman.phrases, second));
    text_records[1] = huffman.encode(&codes);
    assemble(Layout {
        book: &book,
        compression: 0x4448,
        encoding: 65001,
        text_length: text.len(),
        text_records,
        orth: orth_index(book.keys, &index),
        huff: huffman.records(8),
        extra_flags: 0,
        exth: Vec::new(),
    })
}

fn article(headword: &'static str, html: &str) -> Article {
    Article { headword, html: html.to_owned(), groups: Vec::new() }
}

/// The fixtures, by file name, for the `mobi` crate's tests.
pub fn files() -> BTreeMap<&'static str, Vec<u8>> {
    BTreeMap::from([
        ("huff.mobi", huff_write(&huff())),
        ("cp1252.mobi", cp1252_write(&cp1252_book())),
        ("limits.mobi", limits_write()),
        ("damaged-article.mobi", damaged_write()),
        ("damaged-huff.mobi", damaged_huff_write()),
    ])
}

/// The ones the app's tests use, in `mobi/`.
pub fn dictionary_files() -> BTreeMap<&'static str, Vec<u8>> {
    BTreeMap::from([
        ("mobi/huff.mobi", huff_write(&huff())),
        ("mobi/cp1252.mobi", cp1252_write(&cp1252_book())),
        ("mobi/damaged-article.mobi", damaged_write()),
        ("mobi/damaged-huff.mobi", damaged_huff_write()),
    ])
}

/// Reads the fixtures in `dir` back through the `mobi` crate and checks
/// every key, start, length and article (and for `limits.mobi`, which only
/// the crate's own fixtures hold, its readable article). `damaged-article`
/// is checked for its two readable articles, `damaged-huff` for its one,
/// and for the two after its damaged record being lost.
pub fn verify(dir: &Path, with_limits: bool) {
    let (text, index) = text_and_index(&huff());
    check(&dir.join("huff.mobi"), &index, |start, length| Some(String::from_utf8(text[start..start + length].to_vec()).unwrap()));
    let book = cp1252_book();
    let (text, index) = cp1252_text_and_index(&book);
    check(&dir.join("cp1252.mobi"), &index, |start, length| {
        Some(encoding_rs::WINDOWS_1252.decode(&text[start..start + length]).0.into_owned())
    });
    let path = dir.join("cp1252.mobi");
    let opened = mobi::Book::open(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    assert_eq!((opened.title(), opened.authors()), (Some(CP1252_TITLE), vec![CP1252_AUTHOR]), "cp1252.mobi");
    let (text, index) = text_and_index(&damaged());
    check(&dir.join("damaged-article.mobi"), &index, |start, length| {
        (start + length < 4096 || start > 2 * 4096).then(|| String::from_utf8(text[start..start + length].to_vec()).unwrap())
    });
    let (text, index) = text_and_index(&damaged_huff());
    check(&dir.join("damaged-huff.mobi"), &index, |start, length| {
        (start + length < DAMAGED_HUFF_RECORDS[0]).then(|| String::from_utf8(text[start..start + length].to_vec()).unwrap())
    });
    let path = dir.join("damaged-huff.mobi");
    let opened = mobi::Book::open(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let map = opened.text_map().unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    for entry in &opened.orth_entries()[2..] {
        let located = map.locate(entry.article.unwrap());
        assert_eq!(located, Err(mobi::Unlocated::Lost), "damaged-huff.mobi {}", entry.key);
    }
    if with_limits {
        check(&dir.join("limits.mobi"), &limits_index(), |start, length| (start == 0 && length == 10).then(|| "x".repeat(10)));
    }
}

/// Checks the book at `path` against `index`, reading each article that
/// `expected` gives a text for.
fn check(path: &Path, index: &[(&str, usize, usize)], expected: impl Fn(usize, usize) -> Option<String>) {
    let name = path.display();
    let opened = mobi::Book::open(path).unwrap_or_else(|e| panic!("{name}: {e}"));
    let keys: Vec<&str> = opened.orth_entries().iter().map(|e| e.key.as_str()).collect();
    let wanted: Vec<&str> = index.iter().map(|e| e.0).collect();
    assert_eq!(keys, wanted, "{name}");
    let map = opened.text_map().unwrap_or_else(|e| panic!("{name}: {e}"));
    for (entry, &(headword, start, length)) in opened.orth_entries().iter().zip(index) {
        let article = entry.article.unwrap_or_else(|| panic!("{name} {headword}: no article"));
        assert_eq!((article.start as usize, article.length as usize), (start, length), "{name} {headword}");
        if let Some(text) = expected(start, length) {
            let locator = map.locate(article).unwrap_or_else(|e| panic!("{name} {headword}: not located ({e:?})"));
            let read = opened.read(locator).unwrap_or_else(|e| panic!("{name} {headword}: {e}"));
            assert_eq!(read, text, "{name} {headword}");
        }
    }
}
