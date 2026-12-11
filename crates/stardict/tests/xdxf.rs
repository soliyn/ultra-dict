//! Reading XDXF (`x`) articles, over the `xdxf` fixture `tools/make-fixtures`
//! writes in `tests/fixtures` (see the README there). The rendering of each
//! tag is tested beside the renderer.

use std::path::Path;

use stardict::Dictionary;

fn article(word: &str) -> String {
    let dictionary = Dictionary::open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/xdxf.ifo")).unwrap();
    let entry = dictionary.index().unwrap().into_entries().find(|e| e.word == word).unwrap();
    dictionary.article(entry.offset, entry.size).unwrap()
}

#[test]
fn an_xdxf_article_renders_as_html() {
    assert_eq!(
        article("dog"),
        r#"<div class="stardict-xdxf"><div class="xdxf-k">dog</div><span class="xdxf-dtrn">a loyal pet</span> <b>unclosed</b></div>"#
    );
}
