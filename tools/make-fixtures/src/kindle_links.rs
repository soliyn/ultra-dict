//! `links.mobi`: a Kindle dictionary whose articles link to each other by
//! `filepos`, a position in the whole text written with ten digits
//! (`docs/research/mobi-format.md` section 8), and to places that are no
//! other entry: the same entry, a homograph of the same word, the front
//! matter, the back matter and past the text.

use std::collections::BTreeMap;
use std::path::Path;

use crate::kindle::{Article, Book, Keys};

/// The articles in text order, each `@name@@…` a placeholder for a target's
/// position (exactly ten characters, as the position replacing it).
const ARTICLES: &[(&str, &str)] = &[
    (
        "cat",
        concat!(
            "<div><b>cat</b> a pet that is not a <a filepos=@dog1@@@@@ >dog</a>; see also ",
            "<a class=\"x\" filepos=\"@dog2mid@@\"><i>dog</i></a>, <a filepos=@ice@@@@@@>ice cream</a>, ",
            "<a filepos=@catmid@@@>above</a>, <a filepos=@front@@@@><b>the guide</b></a>, ",
            "<a filepos=@back@@@@@>the end</a>, <a filepos=9999999999>nowhere</a>, <a filepos=x>bad</a> ",
            "and <a name=\"kept\">an anchor</a>.</div>",
        ),
    ),
    ("dog", "<div><b>dog</b> <sup>1</sup> a pet that barks; not a <a filepos=@cat@@@@@@>cat</a>; <a filepos=@dog2@@@@@>dog 2</a>.</div>"),
    ("dog", "<div><b>dog</b> <sup>2</sup> to follow.</div>"),
    ("ice cream", "<div><b>ice cream</b> a frozen sweet; <A FILEPOS=@cat@@@@@@>Cat</A>.</div>"),
];

const FRONT: &str = "<html><head><guide><reference type=\"index\" filepos=@cat@@@@@@ /></guide></head><body><p>Front matter.</p><mbp:pagebreak/>";
const BACK: &str = "<p>Back matter.</p></body></html>";

/// The fixture, its placeholders replaced by the positions they stand for.
fn links() -> Book {
    let start = |n: usize| FRONT.len() + ARTICLES[..n].iter().map(|(_, html)| html.len()).sum::<usize>();
    let text_end = start(ARTICLES.len());
    let targets = [
        ("@cat@@@@@@", start(0)),
        ("@catmid@@@", start(0) + 10),
        ("@dog1@@@@@", start(1)),
        ("@dog2@@@@@", start(2)),
        ("@dog2mid@@", start(2) + 7),
        ("@ice@@@@@@", start(3)),
        ("@front@@@@", 5),
        ("@back@@@@@", text_end + 3),
    ];
    let resolve = |html: &str| {
        let mut html = html.to_owned();
        for (placeholder, at) in targets {
            assert_eq!(placeholder.len(), 10, "{placeholder}");
            html = html.replace(placeholder, &format!("{at:010}"));
        }
        assert!(!html.contains('@'), "an unresolved placeholder: {html}");
        html
    };
    Book {
        pdb_name: "links_test",
        full_name: "Links Test",
        title: None,
        keys: Keys::Utf8,
        front: resolve(FRONT),
        articles: ARTICLES.iter().map(|&(headword, html)| Article { headword, html: resolve(html), groups: Vec::new() }).collect(),
        back: BACK,
    }
}

/// The fixture only the app's tests read, in `mobi/`.
pub fn app_only_files() -> BTreeMap<&'static str, Vec<u8>> {
    BTreeMap::from([("mobi/links.mobi", links().write())])
}

/// Reads `links.mobi` in `dir` back through the `mobi` crate and checks
/// that every article lies where its links say.
pub fn verify(dir: &Path) {
    let path = dir.join("links.mobi");
    let opened = mobi::Book::open(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let book = links();
    let (text, index) = book.text_and_index();
    let keys: Vec<&str> = opened.orth_entries().iter().map(|e| e.key.as_str()).collect();
    assert_eq!(keys, ["cat", "dog", "dog", "ice cream"], "links.mobi");
    for (entry, &(key, start, length, _)) in opened.orth_entries().iter().zip(&index) {
        let article = entry.article.unwrap_or_else(|| panic!("links.mobi {key}: no article"));
        assert_eq!((article.start as usize, article.length as usize), (start, length), "links.mobi {key}");
        assert!(text[start..].starts_with(b"<div><b>"), "links.mobi {key}");
    }
}
