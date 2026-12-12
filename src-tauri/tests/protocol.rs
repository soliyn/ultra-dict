//! The `dict` URI scheme's responses, for URL paths as the webview sends them.

use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

use tauri::http::{Response, StatusCode, header};
use tempfile::TempDir;
use ultra_dict_lib::library::Library;
use ultra_dict_lib::protocol::respond;

fn fixture(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(rel)
}

/// A library holding the `basic` and `loose-css` fixtures.
struct Fixture {
    _dir: TempDir,
    library: Library,
    /// Dictionary ids, as resource URLs carry them.
    basic: i64,
    loose: i64,
}

fn library() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let mut library = Library::open(&dir.path().join("library.sqlite3")).unwrap();
    let basic = library.add_file(&fixture("basic/basic.mdx")).unwrap().id.to_raw();
    let loose = library.add_file(&fixture("loose-css/loose.mdx")).unwrap().id.to_raw();
    let mut indexer = library.indexer().unwrap();
    while indexer.index_next(|_, _| ControlFlow::Continue(())).unwrap().is_some() {}
    Fixture { _dir: dir, library, basic, loose }
}

fn header_of(response: &Response<Vec<u8>>, name: header::HeaderName) -> Option<&str> {
    response.headers().get(name).map(|v| v.to_str().unwrap())
}

#[test]
fn found_resources_are_served_with_their_type() {
    let Fixture { _dir, library, basic, loose } = library();

    let png = respond(&library, &format!("/{basic}/img/dot.png"));
    assert_eq!(png.status(), StatusCode::OK);
    assert_eq!(header_of(&png, header::CONTENT_TYPE), Some("image/png"));
    assert!(png.body().starts_with(b"\x89PNG"));

    let css = respond(&library, &format!("/{loose}/loose.css"));
    assert_eq!(css.status(), StatusCode::OK);
    assert_eq!(header_of(&css, header::CONTENT_TYPE), Some("text/css"));
    assert_eq!(css.body(), &std::fs::read(fixture("loose-css/loose.css")).unwrap());
}

#[test]
fn responses_allow_cross_origin_use() {
    // Fonts load with CORS; article frames have their own origin.
    let Fixture { _dir, library, basic, .. } = library();
    for path in [format!("/{basic}/basic.css"), format!("/{basic}/missing.css")] {
        let response = respond(&library, &path);
        assert_eq!(header_of(&response, header::ACCESS_CONTROL_ALLOW_ORIGIN), Some("*"));
    }
}

#[test]
fn path_segments_are_percent_decoded() {
    let Fixture { _dir, library, basic, .. } = library();
    assert_eq!(respond(&library, &format!("/{basic}/img%2Fdot.png")).status(), StatusCode::OK);
    assert_eq!(respond(&library, &format!("/{basic}/%62asic.css")).status(), StatusCode::OK);
}

#[test]
fn anything_unresolvable_is_an_empty_404() {
    let Fixture { _dir, library, basic, loose } = library();
    for path in [
        format!("/{basic}/missing.png"),
        format!("/{basic}/"),
        format!("/{basic}"),
        "/999/basic.css".to_owned(),
        "/abc/basic.css".to_owned(),
        "/".to_owned(),
        format!("/{basic}/%27+replace(_r,"),
        format!("/{loose}/../basic/basic.mdd"),
        format!("/{loose}/..%2Fbasic%2Fbasic.mdd"),
        format!("/{loose}/%2E%2E/basic/basic.mdd"),
    ] {
        let response = respond(&library, &path);
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
        assert!(response.body().is_empty(), "{path}");
    }
}

#[test]
fn a_dictionary_icon_is_served_at_its_own_address() {
    let dir = tempfile::tempdir().unwrap();
    let mut library = Library::open(&dir.path().join("library.sqlite3")).unwrap();
    let icon = library.add_file(&fixture("icon/icon.mdx")).unwrap().id.to_raw();
    let plain = library.add_file(&fixture("basic/basic.mdx")).unwrap().id.to_raw();
    let mut indexer = library.indexer().unwrap();
    while indexer.index_next(|_, _| ControlFlow::Continue(())).unwrap().is_some() {}

    let response = respond(&library, &format!("/icon/{icon}"));
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(header_of(&response, header::CONTENT_TYPE), Some("image/bmp"));
    assert_eq!(response.body(), &std::fs::read(fixture("icon/icon.bmp")).unwrap());
    assert_eq!(header_of(&response, header::ACCESS_CONTROL_ALLOW_ORIGIN), Some("*"));

    for path in [format!("/icon/{plain}"), "/icon/999".to_owned(), "/icon/x".to_owned(), "/icon/".to_owned()] {
        let response = respond(&library, &path);
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
        assert!(response.body().is_empty(), "{path}");
    }
    // A resource called `icon` is still a resource.
    assert_eq!(respond(&library, &format!("/{icon}/icon")).status(), StatusCode::NOT_FOUND);
    assert_eq!(respond(&library, &format!("/{plain}/img/dot.png")).status(), StatusCode::OK);
}

#[test]
fn a_sound_its_dictionary_lacks_is_served_from_an_archive_as_wav() {
    let dir = tempfile::tempdir().unwrap();
    let mut library = Library::open(&dir.path().join("library.sqlite3")).unwrap();
    let dsl = library.add_file(&fixture("dsl-sounds/sounds.dsl")).unwrap().id.to_raw();
    library.add_file(&fixture("lsa/tones.lsa")).unwrap();
    let mut indexer = library.indexer().unwrap();
    while indexer.index_next(|_, _| ControlFlow::Continue(())).unwrap().is_some() {}

    let response = respond(&library, &format!("/{dsl}/High.wav"));
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(header_of(&response, header::CONTENT_TYPE), Some("audio/wav"));
    assert!(response.body().starts_with(b"RIFF"));
    assert_eq!(header_of(&response, header::ACCESS_CONTROL_ALLOW_ORIGIN), Some("*"));

    let missing = respond(&library, &format!("/{dsl}/missing.wav"));
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    assert!(missing.body().is_empty());
}

#[test]
fn a_kindle_image_is_served_by_its_recindex_with_its_type() {
    let dir = tempfile::tempdir().unwrap();
    let mut library = Library::open(&dir.path().join("library.sqlite3")).unwrap();
    let kindle = library.add_file(&fixture("mobi/images.mobi")).unwrap().id.to_raw();
    let mut indexer = library.indexer().unwrap();
    while indexer.index_next(|_, _| ControlFlow::Continue(())).unwrap().is_some() {}

    for (path, content_type, magic) in [
        ("img/3.gif", "image/gif", &b"GIF89a"[..]),
        ("img/5.jpg", "image/jpeg", &[0xff, 0xd8, 0xff][..]),
        ("img/6.png", "image/png", &b"\x89PNG"[..]),
    ] {
        let response = respond(&library, &format!("/{kindle}/{path}"));
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        assert_eq!(header_of(&response, header::CONTENT_TYPE), Some(content_type), "{path}");
        assert!(response.body().starts_with(magic), "{path}");
    }

    for path in ["img/0.gif", "img/4.gif", "img/7.gif", "img/99.gif", "img/3.png"] {
        let response = respond(&library, &format!("/{kindle}/{path}"));
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
        assert!(response.body().is_empty(), "{path}");
    }
}
#[test]
fn stardict_resources_come_from_res_then_beside_the_ifo_then_a_sound_archive() {
    let dir = tempfile::tempdir().unwrap();
    let mut library = Library::open(&dir.path().join("library.sqlite3")).unwrap();
    let stardict = library.add_file(&fixture("stardict/media/media.ifo")).unwrap().id.to_raw();
    library.add_file(&fixture("lsa/tones.lsa")).unwrap();
    let mut indexer = library.indexer().unwrap();
    while indexer.index_next(|_, _| ControlFlow::Continue(())).unwrap().is_some() {}

    let read = |rel: &str| std::fs::read(fixture(&format!("stardict/media/{rel}"))).unwrap();
    for (path, file) in [("pic/apple.png", "res/pic/apple.png"), ("both.png", "res/both.png"), ("beside.png", "beside.png")] {
        let response = respond(&library, &format!("/{stardict}/{path}"));
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        assert_eq!(header_of(&response, header::CONTENT_TYPE), Some("image/png"), "{path}");
        assert_eq!(response.body(), &read(file), "{path}");
    }
    assert_ne!(read("res/both.png"), read("both.png"), "res/ wins over the file beside");

    let archived = respond(&library, &format!("/{stardict}/mid.wav"));
    assert_eq!(archived.status(), StatusCode::OK);
    assert_eq!(header_of(&archived, header::CONTENT_TYPE), Some("audio/wav"));
    assert!(archived.body().starts_with(b"RIFF"));

    for path in ["missing.png", "res/../media.ifo", "missing.wav"] {
        let response = respond(&library, &format!("/{stardict}/{path}"));
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
    }
}
