//! `images.mobi`: a Kindle dictionary with image records, written as one of
//! `kindle.rs`'s books with the image records appended and record 0's first
//! image record set (`docs/research/mobi-format.md` section 7).

use std::collections::BTreeMap;
use std::path::Path;

use crate::kindle;
use crate::kindle_refusals::{put_u32, records_of};

/// Record 0's first image record field.
const FIRST_IMAGE: usize = 0x6C;

/// The records from the first image record on, by `recindex` (1-based):
/// a glyph in three resolutions (GIFs 1 to 3), a `RESC` record that isn't
/// an image (as Collins has among its JPEGs), a JPEG and a PNG.
pub fn images() -> Vec<Vec<u8>> {
    vec![
        gif([0xc0, 0x00, 0x00]),
        gif([0x00, 0xc0, 0x00]),
        gif([0x00, 0x00, 0xc0]),
        b"RESC\0\0\0\x10not an image".to_vec(),
        jpeg(),
        crate::png_checker(2, [0x80, 0x40, 0x20]),
    ]
}

/// The articles, one per way an `<img>` names its record.
fn book() -> kindle::Book {
    let article = |headword: &'static str, html: &str| kindle::Article { headword, html: html.to_owned(), groups: Vec::new() };
    kindle::Book {
        pdb_name: "images_test",
        full_name: "Images Test",
        title: None,
        keys: kindle::Keys::Utf8,
        front: "<html><body>".to_owned(),
        articles: vec![
            article(
                "glyph",
                r#"<b>glyph</b> /<img lorecindex="00001" recindex="00002" hirecindex="00003" align="middle"/>/"#,
            ),
            article("picture", "<b>picture</b> <img recindex=00005 />"),
            article("chart", r#"<b>chart</b> <img lorecindex="00006" alt="chart">"#),
            article("fallback", r#"<b>fallback</b> <img recindex="00001" hirecindex="00004"/>"#),
            article("missing", r#"<b>missing</b> <img hirecindex="00099" src="x.gif"/>."#),
        ],
        back: "</body></html>",
    }
}

/// The `.mobi` file: the book, then its images.
fn write() -> Vec<u8> {
    let mut records = records_of(&book().write());
    let first_image = records.len() as u32;
    put_u32(&mut records[0], FIRST_IMAGE, first_image);
    records.extend(images());
    kindle::pdb("images_test", &records)
}

/// A 1×1 GIF of `color`.
fn gif(color: [u8; 3]) -> Vec<u8> {
    let mut out = b"GIF89a".to_vec();
    out.extend([1, 0, 1, 0, 0x80, 0, 0]); // 1×1, a global colour table of 2
    out.extend(color);
    out.extend([0xff, 0xff, 0xff]);
    out.extend([0x2c, 0, 0, 0, 0, 1, 0, 1, 0, 0]); // the image descriptor
    out.extend([2, 2, 0x44, 0x01, 0]); // LZW data: one pixel of colour 0
    out.push(0x3b);
    out
}

/// A JPEG's start and end markers around a JFIF header: enough to be told
/// apart by its bytes, not a picture.
fn jpeg() -> Vec<u8> {
    let mut out = vec![0xff, 0xd8, 0xff, 0xe0, 0, 16];
    out.extend(b"JFIF\0");
    out.extend([1, 1, 0, 0, 1, 0, 1, 0, 0]);
    out.extend([0xff, 0xd9]);
    out
}

/// The fixture, by file name, for the `mobi` crate's tests.
pub fn files() -> BTreeMap<&'static str, Vec<u8>> {
    BTreeMap::from([("images.mobi", write())])
}

/// The same fixture in `mobi/`, for the app's tests.
pub fn dictionary_files() -> BTreeMap<&'static str, Vec<u8>> {
    BTreeMap::from([("mobi/images.mobi", write())])
}

/// Reads `images.mobi` in `dir` back through the `mobi` crate: every
/// article as written, and each image record by its `recindex`.
pub fn verify(dir: &Path) {
    let path = dir.join("images.mobi");
    let opened = mobi::Book::open(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let map = opened.text_map().unwrap_or_else(|e| panic!("images.mobi: {e}"));
    let mut read: Vec<(String, String)> = opened
        .orth_entries()
        .iter()
        .map(|entry| {
            let article = entry.article.unwrap_or_else(|| panic!("images.mobi {}: no article", entry.key));
            let locator = map.locate(article).unwrap_or_else(|_| panic!("images.mobi {}: not located", entry.key));
            let html = opened.read(locator).unwrap_or_else(|e| panic!("images.mobi {}: {e}", entry.key));
            (entry.key.clone(), html)
        })
        .collect();
    let mut expected: Vec<(String, String)> =
        book().articles.iter().map(|a| (a.headword.to_owned(), a.html.clone())).collect();
    read.sort();
    expected.sort();
    assert_eq!(read, expected, "images.mobi");
    for (n, bytes) in (1..).zip(images()) {
        let image = opened.image(n).unwrap_or_else(|e| panic!("images.mobi image {n}: {e}"));
        let found = image.map(|i| i.bytes);
        let expected = (n != 4).then_some(bytes);
        assert_eq!(found, expected, "images.mobi image {n}");
    }
}
