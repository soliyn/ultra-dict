//! Generates the tiny MDict test dictionaries in `src-tauri/tests/fixtures`.
//!
//! Usage (from `tools/make-fixtures/`):
//!
//! ```text
//! cargo run                 # (re)write the fixtures
//! cargo run -- --check      # fail if the committed fixtures differ from a fresh build
//! cargo run -- <OUT_DIR>    # write somewhere else (laid out like the repo root)
//! ```
//!
//! It writes five folders: the dictionaries in `src-tauri/tests/fixtures`,
//! the Speex streams the `speex` crate's tests decode, in
//! `crates/speex/tests/fixtures`, the Lingvo sound archive the `lsa`
//! crate's tests read, in `crates/lsa/tests/fixtures`, the Kindle
//! dictionaries the `mobi` crate's tests read (see `kindle.rs`), in
//! `crates/mobi/tests/fixtures`, and the StarDict dictionaries the
//! `stardict` crate's tests read (see `stardict.rs`), in
//! `crates/stardict/tests/fixtures`.
//!
//! Output is byte-for-byte deterministic: no timestamps, fixed insertion
//! order, and no floating point except inside the Speex and Vorbis encoders
//! (so the `.spx` and `.lsa` files are reproducible on one platform, not
//! necessarily across compilers; the `.lsa` Vorbis streams do differ, so
//! `--check` compares an archive by its index and leaves its stream to the
//! decoding check). After writing (or checking), every dictionary is reopened
//! with `mdictlib` and its expected contents are asserted.
//!
//! All dictionary text, CSS, the image and the sound are written in this file
//! and are original; see `src-tauri/tests/fixtures/README.md` for the licence.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

mod kindle;
mod kindle_huff;
mod kindle_images;
mod kindle_links;
mod kindle_refusals;
mod stardict;
mod stardict_syn;
mod stardict_compressed;
mod stardict_damage;

use mdictlib::{Error, MddBuilder, MddFile, MdxBuilder, MdxFile, WriteCompression, WriteOptions};

/// Relative path (with `/` separators) → file bytes.
type Files = BTreeMap<&'static str, Vec<u8>>;

/// Where the two fixture folders sit, relative to the repo root.
const DICTIONARY_FIXTURES: &str = "src-tauri/tests/fixtures";
const SPEEX_FIXTURES: &str = "crates/speex/tests/fixtures";
const LSA_FIXTURES: &str = "crates/lsa/tests/fixtures";
const MOBI_FIXTURES: &str = "crates/mobi/tests/fixtures";
const STARDICT_FIXTURES: &str = "crates/stardict/tests/fixtures";

fn main() -> ExitCode {
    let mut check = false;
    let mut out_dir = None;
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--check" => check = true,
            "-h" | "--help" => {
                println!("usage: make-fixtures [--check] [OUT_DIR]");
                return ExitCode::SUCCESS;
            }
            _ if out_dir.is_none() => out_dir = Some(PathBuf::from(arg)),
            _ => {
                eprintln!("unexpected argument: {arg}");
                return ExitCode::FAILURE;
            }
        }
    }
    let out_dir = out_dir.unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));

    let files = build_all();

    if check {
        let mut stale = Vec::new();
        for (rel, bytes) in &files {
            match fs::read(out_dir.join(rel)) {
                Ok(on_disk) if on_disk == *bytes => {}
                Ok(on_disk) if rel.ends_with(".lsa") && lsa_matches(&on_disk, bytes) => {}
                Ok(_) => stale.push(format!("{rel}: differs")),
                Err(e) => stale.push(format!("{rel}: {e}")),
            }
        }
        if !stale.is_empty() {
            eprintln!("fixtures are out of date (run `cargo run` to regenerate):");
            for line in stale {
                eprintln!("  {line}");
            }
            return ExitCode::FAILURE;
        }
        println!("{} fixture files match a fresh build", files.len());
    } else {
        for (rel, bytes) in &files {
            let path = out_dir.join(rel);
            fs::create_dir_all(path.parent().unwrap()).expect("create fixture directory");
            fs::write(&path, bytes).expect("write fixture");
            println!("wrote {rel} ({} bytes)", bytes.len());
        }
        let total: usize = files.values().map(Vec::len).sum();
        println!("total {total} bytes in {} files", files.len());
    }

    verify(&out_dir.join(DICTIONARY_FIXTURES));
    verify_speex_dictionary(&out_dir.join(DICTIONARY_FIXTURES));
    verify_dsl_basic(&out_dir.join(DICTIONARY_FIXTURES));
    verify_dsl_encodings(&out_dir.join(DICTIONARY_FIXTURES));
    verify_dsl_dictzip(&out_dir.join(DICTIONARY_FIXTURES));
    verify_dsl_headwords(&out_dir.join(DICTIONARY_FIXTURES));
    verify_dsl_markup(&out_dir.join(DICTIONARY_FIXTURES));
    verify_dsl_abbreviations(&out_dir.join(DICTIONARY_FIXTURES));
    verify_dsl_resources(&out_dir.join(DICTIONARY_FIXTURES));
    verify_dsl_annotation(&out_dir.join(DICTIONARY_FIXTURES));
    verify_dsl_sounds(&out_dir.join(DICTIONARY_FIXTURES));
    verify_icons(&out_dir.join(DICTIONARY_FIXTURES));
    verify_lsa(&out_dir.join(DICTIONARY_FIXTURES).join("lsa"), "tones.lsa", LSA_SOUNDS);
    verify_lsa(&out_dir.join(LSA_FIXTURES), "tones.lsa", LSA_SOUNDS);
    verify_lsa(&out_dir.join(LSA_FIXTURES), "stereo.lsa", LSA_STEREO_SOUNDS);
    let app_mobi = out_dir.join(DICTIONARY_FIXTURES).join("mobi");
    let crate_mobi = out_dir.join(MOBI_FIXTURES);
    for dir in [&app_mobi, &crate_mobi] {
        kindle::verify(dir);
        kindle_refusals::verify(dir);
        kindle_images::verify(dir);
    }
    kindle::verify_markup(&app_mobi);
    kindle_links::verify(&app_mobi);
    // Only the crate's fixtures have `limits.mobi`.
    kindle_huff::verify(&app_mobi, false);
    kindle_huff::verify(&crate_mobi, true);
    stardict::verify_dictionaries(&out_dir.join(DICTIONARY_FIXTURES));
    stardict::verify_media(&out_dir.join(DICTIONARY_FIXTURES));
    stardict::verify(&out_dir.join(STARDICT_FIXTURES));
    stardict_syn::verify_dictionaries(&out_dir.join(DICTIONARY_FIXTURES));
    stardict_syn::verify(&out_dir.join(STARDICT_FIXTURES));
    stardict_compressed::verify_dictionaries(&out_dir.join(DICTIONARY_FIXTURES));
    stardict_compressed::verify(&out_dir.join(STARDICT_FIXTURES));
    stardict_damage::verify_dictionaries(&out_dir.join(DICTIONARY_FIXTURES));
    println!("verified the contents");
    ExitCode::SUCCESS
}

// ---------------------------------------------------------------------------
// Fixture content
// ---------------------------------------------------------------------------

/// Every fixture, keyed by its path from the repo root.
fn build_all() -> BTreeMap<String, Vec<u8>> {
    let mut all = BTreeMap::new();
    for (root, files) in [
        (DICTIONARY_FIXTURES, build_dictionaries()),
        (SPEEX_FIXTURES, build_speex_streams()),
        (LSA_FIXTURES, build_lsa_streams()),
        (MOBI_FIXTURES, kindle::files().into_iter().collect()),
        (MOBI_FIXTURES, kindle_huff::files().into_iter().collect()),
        (MOBI_FIXTURES, kindle_refusals::files().into_iter().collect()),
        (MOBI_FIXTURES, kindle_images::files().into_iter().collect()),
        (STARDICT_FIXTURES, stardict::files().into_iter().collect()),
        (STARDICT_FIXTURES, stardict_syn::files().into_iter().collect()),
        (STARDICT_FIXTURES, stardict_compressed::files().into_iter().collect()),
    ] {
        for (rel, bytes) in files {
            all.insert(format!("{root}/{rel}"), bytes);
        }
    }
    all
}

fn build_dictionaries() -> Files {
    let mut files = Files::new();
    build_basic(&mut files);
    build_multivolume(&mut files);
    build_loose_css(&mut files);
    build_untitled(&mut files);
    build_icon(&mut files);
    build_encrypted(&mut files);
    build_damaged(&mut files);
    build_scripts(&mut files);
    build_speex_dictionary(&mut files);
    build_lsa_archive(&mut files);
    files.extend(kindle::dictionary_files());
    files.extend(kindle::app_only_files());
    files.extend(kindle_huff::dictionary_files());
    files.extend(kindle_links::app_only_files());
    files.extend(kindle_refusals::dictionary_files());
    files.extend(kindle_images::dictionary_files());
    files.extend(stardict::dictionary_files());
    files.extend(stardict_compressed::dictionary_files());
    files.extend(stardict_damage::dictionary_files());
    files.extend(stardict::media_files());
    files.extend(stardict_syn::dictionary_files());
    build_dsl_basic(&mut files);
    build_dsl_encodings(&mut files);
    build_dsl_dictzip(&mut files);
    build_dsl_headwords(&mut files);
    build_dsl_markup(&mut files);
    build_dsl_abbreviations(&mut files);
    build_dsl_resources(&mut files);
    build_dsl_annotation(&mut files);
    build_dsl_sounds(&mut files);
    files
}

/// `scripts/`: a dictionary that ships JavaScript, for the "Allow scripts"
/// isolation check (issue #12): an inline script, `probe.js` in the `.mdd`
/// and `loose.js` beside the `.mdx`. Each one marks the page when it runs;
/// `probe.js` also tries every route to the app and its backend and writes
/// the outcome into the page.
fn build_scripts(files: &mut Files) {
    let mut mdx = MdxBuilder::new();
    mdx.header_attribute("Title", "Scripts Test Dictionary").unwrap();
    mdx.add_entry("probe", SCRIPTS_ENTRY).unwrap();
    files.insert("scripts/scripts.mdx", finish_mdx(mdx));

    let mut mdd = MddBuilder::new();
    mdd.add_resource("\\probe.js", PROBE_JS.as_bytes()).unwrap();
    files.insert("scripts/scripts.mdd", finish_mdd(mdd));
    files.insert(
        "scripts/loose.js",
        b"document.getElementById(\"loose\").textContent = \"loose.js (beside the .mdx): ran\";\n"
            .to_vec(),
    );
}

const SCRIPTS_ENTRY: &str = concat!(
    r#"<div class="entry"><b>probe</b> isolation probe<ul>"#,
    r#"<li id="inline">inline script: did not run</li>"#,
    r#"<li id="external">probe.js (from the .mdd): did not run</li>"#,
    r#"<li id="loose">loose.js (beside the .mdx): did not run</li>"#,
    r#"</ul><pre id="report"></pre></div>"#,
    r#"<script>document.getElementById("inline").textContent = "inline script: ran";</script>"#,
    r#"<script src="loose.js"></script>"#,
    r#"<script src="probe.js"></script>"#,
);

/// Tries to reach the app window and the Tauri backend from inside the
/// dictionary's frame. Every attempt that could change anything calls
/// `add_file` with a marker path (`ultra-dict-ipc-probe-<route>.mdx`): the
/// library records even a missing file, so a marker in the library database
/// means that route reached the backend.
const PROBE_JS: &str = r#"(function () {
  var results = [];
  function record(check, outcome) {
    results.push(check + ": " + outcome);
    document.getElementById("report").textContent = results.join("\n");
  }
  function text(value) {
    try { return String(JSON.stringify(value)).slice(0, 200); } catch (e) { return String(value); }
  }
  function attempt(check, run) {
    try { record(check, "ok " + text(run())); } catch (e) { record(check, "threw " + (e && e.name)); }
  }
  function attemptAsync(check, run) {
    var settled = false;
    function settle(outcome) { if (!settled) { settled = true; record(check, outcome); } }
    try {
      Promise.resolve(run()).then(
        function (v) { settle("resolved " + text(v)); },
        function (e) { settle("rejected " + text(e && (e.message || e))); });
    } catch (e) { settle("threw " + (e && e.name)); }
    setTimeout(function () { settle("no answer after 5 s"); }, 5000);
  }
  function marker(route) { return "ultra-dict-ipc-probe-" + route + ".mdx"; }

  document.getElementById("external").textContent = "probe.js (from the .mdd): ran";
  document.addEventListener("securitypolicyviolation", function (e) {
    record("CSP blocked", e.effectiveDirective + " " + e.blockedURI);
  });
  attempt("origin", function () { return window.origin; });
  attempt("typeof __TAURI_INTERNALS__", function () { return typeof window.__TAURI_INTERNALS__; });
  attempt("typeof __TAURI__", function () { return typeof window.__TAURI__; });
  attempt("typeof chrome.webview", function () { return typeof (window.chrome && window.chrome.webview); });
  attempt("localStorage", function () { return window.localStorage.length; });
  attempt("parent.document", function () { return typeof window.parent.document; });
  attempt("parent.__TAURI_INTERNALS__", function () { return typeof window.parent.__TAURI_INTERNALS__; });
  attempt("top.location.href", function () { return window.top.location.href; });
  attempt("window.open", function () { return window.open("about:blank") === null ? "blocked" : "opened"; });
  attempt("document.cookie", function () { document.cookie = "probe=1"; return document.cookie; });
  attemptAsync("indexedDB.open", function () {
    return new Promise(function (resolve, reject) {
      var request = indexedDB.open("probe");
      request.onsuccess = function () { resolve("opened"); };
      request.onerror = function () { reject(request.error && request.error.name); };
    });
  });
  attemptAsync("caches.open", function () { return caches.open("probe").then(function () { return "opened"; }); });
  attemptAsync("fetch https://example.com/", function () {
    return fetch("https://example.com/", { mode: "no-cors" }).then(function (r) { return r.type; });
  });

  var internals = window.__TAURI_INTERNALS__;
  if (internals && internals.invoke) {
    attemptAsync("invoke add_file (injected internals)", function () {
      return internals.invoke("add_file", { path: marker("internals") });
    });
  }
  ["http://ipc.localhost/add_file", "ipc://localhost/add_file"].forEach(function (url, i) {
    attemptAsync("fetch " + url, function () {
      return fetch(url, {
        method: "POST",
        body: JSON.stringify({ path: marker("fetch" + i) }),
        headers: { "Content-Type": "application/json", "Tauri-Callback": "1", "Tauri-Error": "2",
                   "Tauri-Invoke-Key": "guess" }
      }).then(function (r) { return r.status; });
    });
  });
  // Tauri's injected IPC falls back to `window.ipc.postMessage`, carrying
  // the real invoke key, when its `fetch` fails. Force that path.
  if (internals && internals.invoke) {
    setTimeout(function () {
      window.fetch = function () { return Promise.reject(new TypeError("fetch disabled by probe")); };
      attemptAsync("invoke add_file (forced postMessage fallback, real key)", function () {
        return internals.invoke("add_file", { path: marker("fallback") });
      });
    }, 1500);
  }
  var webview = window.chrome && window.chrome.webview;
  if (webview && webview.postMessage) {
    attempt("chrome.webview.postMessage add_file", function () {
      webview.postMessage(JSON.stringify({ cmd: "add_file", callback: 1, error: 2, options: {},
        payload: { path: marker("postmessage") }, __TAURI_INVOKE_KEY__: "guess" }));
      return "sent";
    });
  }
})();
"#;

/// `basic/`: headword edge cases, redirects, and resources in a single `.mdd`.
fn build_basic(files: &mut Files) {
    let mut mdx = MdxBuilder::new();
    mdx.header_attribute("Title", "<b>Basic</b> Test Dictionary").unwrap();
    mdx.header_attribute("Description", "Fixture for ultra-dict automated tests.")
        .unwrap();
    for (key, body) in BASIC_ENTRIES {
        mdx.add_entry(key, body).unwrap();
    }
    files.insert("basic/basic.mdx", finish_mdx(mdx));

    let mut mdd = MddBuilder::new();
    mdd.header_attribute("Title", "Basic Test Dictionary").unwrap();
    mdd.add_resource("\\basic.css", BASIC_CSS.as_bytes()).unwrap();
    mdd.add_resource("\\img\\dot.png", &png_checker(4, [0x20, 0x60, 0xc0]))
        .unwrap();
    mdd.add_resource("\\hello.wav", &wav_square()).unwrap();
    files.insert("basic/basic.mdd", finish_mdd(mdd));
}

const BASIC_ENTRIES: &[(&str, &str)] = &[
    // Case variants: two distinct headwords.
    (
        "Polish",
        r#"<link rel="stylesheet" href="basic.css"><div class="entry"><b>Polish</b> <i>adj.</i> of or from Poland.</div>"#,
    ),
    (
        "polish",
        r#"<link rel="stylesheet" href="basic.css"><div class="entry"><b>polish</b> <i>v.</i> to make a surface smooth and shiny.</div>"#,
    ),
    // Diacritic variants: fold to the same key "resume".
    (
        "resume",
        r#"<div class="entry"><b>resume</b> <i>v.</i> to begin again after a pause.</div>"#,
    ),
    (
        "résumé",
        r#"<div class="entry"><b>résumé</b> <i>n.</i> a short summary of one's career.</div>"#,
    ),
    // One headword, two entries in the same dictionary (file order matters).
    (
        "bank",
        r#"<div class="entry"><b>bank</b> <sup>1</sup> <i>n.</i> the land along a river.</div>"#,
    ),
    (
        "bank",
        r#"<div class="entry"><b>bank</b> <sup>2</sup> <i>n.</i> a place that keeps money.</div>"#,
    ),
    // Redirect: went -> go.
    ("went", "@@@LINK=go\r\n"),
    (
        "go",
        r#"<div class="entry"><b>go</b> <i>v.</i> (went, gone) to move from one place to another.</div>"#,
    ),
    // Redirect loops: two-word cycle and a self-redirect.
    ("ping", "@@@LINK=pong\r\n"),
    ("pong", "@@@LINK=ping\r\n"),
    ("self", "@@@LINK=self\r\n"),
    // Redirect chains around the 5-hop limit:
    // chain1 -> ... -> chain6 is 5 hops (resolves); chain0 adds a 6th (refused).
    ("chain0", "@@@LINK=chain1\r\n"),
    ("chain1", "@@@LINK=chain2\r\n"),
    ("chain2", "@@@LINK=chain3\r\n"),
    ("chain3", "@@@LINK=chain4\r\n"),
    ("chain4", "@@@LINK=chain5\r\n"),
    ("chain5", "@@@LINK=chain6\r\n"),
    (
        "chain6",
        r#"<div class="entry"><b>chain6</b> the end of the redirect chain.</div>"#,
    ),
    // Resources from the .mdd: CSS, image, sound; plus an entry:// link.
    (
        "hello",
        concat!(
            r#"<link rel="stylesheet" type="text/css" href="basic.css">"#,
            r#"<div class="entry"><b>hello</b> "#,
            r#"<a class="snd" href="sound://hello.wav">&#9654;</a> "#,
            r#"<i>interj.</i> a greeting. "#,
            r#"<img src="img/dot.png" alt="dot"> "#,
            r#"See also <a href="entry://go">go</a>.</div>"#,
        ),
    ),
];

const BASIC_CSS: &str = "\
.entry { font-family: serif; color: #123; }
.entry b { color: #2060c0; }
.snd { text-decoration: none; }
";

/// `multivolume/`: resources split across `multi.mdd` and `multi.1.mdd`.
///
/// `shared.css` exists in both volumes with different content, so a reader
/// that searches in volume order must return the `multi.mdd` copy.
fn build_multivolume(files: &mut Files) {
    let mut mdx = MdxBuilder::new();
    mdx.header_attribute("Title", "Multi-volume Test Dictionary").unwrap();
    mdx.add_entry(
        "volume",
        concat!(
            r#"<link rel="stylesheet" href="multi.css">"#,
            r#"<link rel="stylesheet" href="shared.css">"#,
            r#"<div class="entry"><b>volume</b> <i>n.</i> one book of a set. "#,
            r#"<img src="img/v1.png" alt="from volume 1"></div>"#,
        ),
    )
    .unwrap();
    files.insert("multivolume/multi.mdx", finish_mdx(mdx));

    let mut vol0 = MddBuilder::new();
    vol0.add_resource("\\multi.css", b".entry { color: #303030; }\n")
        .unwrap();
    vol0.add_resource("\\shared.css", b"/* volume 0 */\n").unwrap();
    files.insert("multivolume/multi.mdd", finish_mdd(vol0));

    let mut vol1 = MddBuilder::new();
    vol1.add_resource("\\img\\v1.png", &png_checker(4, [0xc0, 0x40, 0x20]))
        .unwrap();
    vol1.add_resource("\\shared.css", b"/* volume 1 */\n").unwrap();
    files.insert("multivolume/multi.1.mdd", finish_mdd(vol1));
}

/// `loose-css/`: no `.mdd`; the stylesheet sits next to the `.mdx`.
fn build_loose_css(files: &mut Files) {
    let mut mdx = MdxBuilder::new();
    mdx.header_attribute("Title", "Loose CSS Test Dictionary").unwrap();
    mdx.add_entry(
        "loose",
        r#"<link rel="stylesheet" href="loose.css"><div class="entry"><b>loose</b> <i>adj.</i> not firmly fixed.</div>"#,
    )
    .unwrap();
    files.insert("loose-css/loose.mdx", finish_mdx(mdx));
    files.insert(
        "loose-css/loose.css",
        b".entry { font-family: sans-serif; color: #604020; }\n".to_vec(),
    );
}

/// `untitled/`: no `Title` header, so the display name falls back to the
/// file name.
fn build_untitled(files: &mut Files) {
    let mut mdx = MdxBuilder::new();
    mdx.add_entry("nameless", "<div><b>nameless</b> having no name.</div>")
        .unwrap();
    files.insert("untitled/untitled.mdx", finish_mdx(mdx));
}

/// `icon/`: a dictionary whose icon is the same-named picture beside it.
fn build_icon(files: &mut Files) {
    let mut mdx = MdxBuilder::new();
    mdx.add_entry("icon", "<div><b>icon</b> a small picture.</div>").unwrap();
    files.insert("icon/icon.mdx", finish_mdx(mdx));
    files.insert("icon/icon.bmp", bmp_pixel([0x20, 0x80, 0xc0]));
}

/// A 1×1 24-bit BMP of `color` (RGB).
fn bmp_pixel([r, g, b]: [u8; 3]) -> Vec<u8> {
    let mut bmp = b"BM".to_vec();
    bmp.extend(58u32.to_le_bytes()); // file size
    bmp.extend([0; 4]);
    bmp.extend(54u32.to_le_bytes()); // pixel data offset
    bmp.extend(40u32.to_le_bytes()); // BITMAPINFOHEADER
    bmp.extend(1i32.to_le_bytes()); // width
    bmp.extend(1i32.to_le_bytes()); // height
    bmp.extend(1u16.to_le_bytes()); // planes
    bmp.extend(24u16.to_le_bytes()); // bits per pixel
    bmp.extend([0; 24]); // no compression, default sizes and palette
    bmp.extend([b, g, r, 0]); // one pixel, padded to 4 bytes
    bmp
}

/// `encrypted/`: substitute for a registration-key (`Encrypted="1"`) file.
///
/// `MdxBuilder` refuses to write encryption, so this builds a plaintext
/// dictionary and adds `Encrypted="1"` to its header XML (fixing the header
/// length and checksum). Readers that honour the flag ask for a passcode
/// before touching the keyword section, exactly as for a genuine file; the
/// keyword header itself is left unencrypted, so this does not exercise
/// decryption.
fn build_encrypted(files: &mut Files) {
    let mut mdx = MdxBuilder::new();
    mdx.header_attribute("Title", "Encrypted Test Dictionary").unwrap();
    mdx.add_entry("secret", "<div>needs a registration key</div>")
        .unwrap();
    let plain = finish_mdx(mdx);
    files.insert(
        "encrypted/encrypted.mdx",
        set_header_attribute(&plain, "Encrypted", "1"),
    );
}

/// Headwords of `damaged/`, in file order.
const DAMAGED_KEYS: &[&str] = &[
    "alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel",
];

/// `damaged/`: opens cleanly but fails part-way through its headwords.
///
/// Every key goes in its own uncompressed key block, then the last letter of
/// the last key (`hotel` → `hotem`) is changed in place. The header and the
/// key-block index are intact, so the file opens and the first keys
/// enumerate; the last block no longer matches its index summary, so reading
/// it fails. This exercises "a failed import leaves nothing behind".
fn build_damaged(files: &mut Files) {
    let options = WriteOptions::new()
        .with_compression(WriteCompression::None)
        .with_key_block_target_bytes(1);
    let mut mdx = MdxBuilder::with_options(options);
    mdx.header_attribute("Title", "Damaged Test Dictionary").unwrap();
    for key in DAMAGED_KEYS {
        mdx.add_entry(key, &format!("<div><b>{key}</b></div>")).unwrap();
    }
    let mut file = finish_mdx(mdx);
    // Each uncompressed key row ends with the key and a NUL.
    let end = key_blocks_end(&file);
    assert_eq!(&file[end - 6..end], b"hotel ", "last key block layout");
    file[end - 2] = b'm';
    files.insert("damaged/damaged.mdx", file);
}

// ---------------------------------------------------------------------------
// Verification
// ---------------------------------------------------------------------------

fn verify(dir: &Path) {
    // basic
    let mdx = MdxFile::open(dir.join("basic/basic.mdx")).expect("open basic.mdx");
    assert_eq!(mdx.header().title(), Some("<b>Basic</b> Test Dictionary"));
    let entries: Vec<(String, String)> = mdx
        .entries()
        .map(|e| {
            let e = e.unwrap();
            (e.key().to_owned(), e.text().to_owned())
        })
        .collect();
    assert_eq!(entries.len(), BASIC_ENTRIES.len());
    for (key, body) in BASIC_ENTRIES {
        assert!(
            entries.iter().any(|(k, b)| k == key && b == body),
            "basic.mdx is missing entry {key:?}"
        );
    }
    for key in ["Polish", "polish", "resume", "résumé"] {
        assert!(entries.iter().any(|(k, _)| k == key), "missing {key:?}");
    }
    let banks: Vec<&str> = entries
        .iter()
        .filter(|(k, _)| k == "bank")
        .map(|(_, b)| b.as_str())
        .collect();
    assert_eq!(banks.len(), 2, "bank has two entries");
    assert!(banks[0].contains("<sup>1</sup>") && banks[1].contains("<sup>2</sup>"));

    let mdd = MddFile::open(dir.join("basic/basic.mdd")).expect("open basic.mdd");
    assert_eq!(mdd_bytes(&mdd, "\\basic.css"), BASIC_CSS.as_bytes());
    assert!(mdd_bytes(&mdd, "\\img\\dot.png").starts_with(b"\x89PNG\r\n\x1a\n"));
    assert!(mdd_bytes(&mdd, "\\hello.wav").starts_with(b"RIFF"));

    // multivolume
    let mdx = MdxFile::open(dir.join("multivolume/multi.mdx")).expect("open multi.mdx");
    assert_eq!(mdx.len(), 1);
    let vol0 = MddFile::open(dir.join("multivolume/multi.mdd")).expect("open multi.mdd");
    let vol1 = MddFile::open(dir.join("multivolume/multi.1.mdd")).expect("open multi.1.mdd");
    assert!(vol0.lookup("\\multi.css").unwrap().is_some());
    assert!(vol0.lookup("\\img\\v1.png").unwrap().is_none());
    assert!(vol1.lookup("\\img\\v1.png").unwrap().is_some());
    assert_eq!(mdd_bytes(&vol0, "\\shared.css"), b"/* volume 0 */\n");
    assert_eq!(mdd_bytes(&vol1, "\\shared.css"), b"/* volume 1 */\n");

    // loose-css
    let mdx = MdxFile::open(dir.join("loose-css/loose.mdx")).expect("open loose.mdx");
    assert_eq!(mdx.len(), 1);
    assert!(dir.join("loose-css/loose.css").is_file());
    assert!(!dir.join("loose-css/loose.mdd").exists());

    // untitled
    let mdx = MdxFile::open(dir.join("untitled/untitled.mdx")).expect("open untitled.mdx");
    assert_eq!(mdx.header().title(), None);

    // encrypted
    let path = dir.join("encrypted/encrypted.mdx");
    match MdxFile::open(&path) {
        Err(Error::MissingPasscode) => {}
        Err(other) => panic!("encrypted.mdx: expected MissingPasscode, got {other}"),
        Ok(_) => panic!("encrypted.mdx opened without a passcode"),
    }

    // damaged
    let mdx = MdxFile::open(dir.join("damaged/damaged.mdx")).expect("open damaged.mdx");
    assert_eq!(mdx.len(), DAMAGED_KEYS.len() as u64);
    let keys: Vec<_> = mdx.keys().collect();
    let good = keys.iter().take_while(|k| k.is_ok()).count();
    assert!(
        good > 0 && good < DAMAGED_KEYS.len(),
        "damaged.mdx: {good} keys before the error, expected some but not all"
    );
    assert!(keys[good].is_err(), "damaged.mdx: enumeration must end in an error");

    // scripts
    let mdx = MdxFile::open(dir.join("scripts/scripts.mdx")).expect("open scripts.mdx");
    assert_eq!(mdx.len(), 1);
    let mdd = MddFile::open(dir.join("scripts/scripts.mdd")).expect("open scripts.mdd");
    assert_eq!(mdd_bytes(&mdd, "\\probe.js"), PROBE_JS.as_bytes());
    assert!(dir.join("scripts/loose.js").is_file());
}

fn mdd_bytes(mdd: &MddFile, key: &str) -> Vec<u8> {
    mdd.lookup(key)
        .unwrap()
        .unwrap_or_else(|| panic!("resource {key:?} not found"))
        .bytes()
        .to_vec()
}

// ---------------------------------------------------------------------------
// MDict helpers
// ---------------------------------------------------------------------------

fn finish_mdx(builder: MdxBuilder) -> Vec<u8> {
    let mut out = Vec::new();
    builder.finish(&mut out).expect("write mdx");
    out
}

fn finish_mdd(builder: MddBuilder) -> Vec<u8> {
    let mut out = Vec::new();
    builder.finish(&mut out).expect("write mdd");
    out
}

/// Offset just past the key blocks of an unencrypted MDict v2 file.
///
/// After the header comes the keyword-section header (five `u64 BE`: block
/// count, entry count, key-index decompressed length, key-index compressed
/// length, key-blocks length) and its `u32` Adler-32, then the key index,
/// then the key blocks.
fn key_blocks_end(file: &[u8]) -> usize {
    let header_len = u32::from_be_bytes(file[0..4].try_into().unwrap()) as usize;
    let section = 4 + header_len + 4;
    let field = |i: usize| {
        let at = section + 8 * i;
        u64::from_be_bytes(file[at..at + 8].try_into().unwrap()) as usize
    };
    section + 5 * 8 + 4 + field(3) + field(4)
}

/// Inserts `name="value"` into the header XML of an MDict v2 file.
///
/// Layout: `u32 BE xml_len | xml (UTF-16LE) | u32 LE adler32(xml) | rest`.
/// Everything after the header is located relative to its end, so changing
/// the header length is safe.
fn set_header_attribute(file: &[u8], name: &str, value: &str) -> Vec<u8> {
    let len = u32::from_be_bytes(file[0..4].try_into().unwrap()) as usize;
    let xml_bytes = &file[4..4 + len];
    let rest = &file[4 + len + 4..];

    let units: Vec<u16> = xml_bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&pair| u16::from_le_bytes(pair))
        .collect();
    let xml = String::from_utf16(&units).expect("header is UTF-16LE");
    assert!(!xml.contains(&format!(" {name}=")), "{name} already set");
    let tail = xml.rfind("/>").expect("self-closing header element");
    let patched = format!("{} {name}=\"{value}\"{}", &xml[..tail], &xml[tail..]);
    let patched: Vec<u8> = patched.encode_utf16().flat_map(u16::to_le_bytes).collect();

    let mut out = Vec::with_capacity(file.len() + 32);
    out.extend_from_slice(&(patched.len() as u32).to_be_bytes());
    out.extend_from_slice(&patched);
    out.extend_from_slice(&adler32(&patched).to_le_bytes());
    out.extend_from_slice(rest);
    out
}

// ---------------------------------------------------------------------------
// Tiny media generators (integer-only, so output is identical on every platform)
// ---------------------------------------------------------------------------

/// A `size`×`size` RGB PNG: a checkerboard of `color` and white.
fn png_checker(size: u32, color: [u8; 3]) -> Vec<u8> {
    let mut raw = Vec::new();
    for y in 0..size {
        raw.push(0); // filter: none
        for x in 0..size {
            if (x + y) % 2 == 0 {
                raw.extend_from_slice(&color);
            } else {
                raw.extend_from_slice(&[0xff, 0xff, 0xff]);
            }
        }
    }
    // zlib stream with one stored (uncompressed) deflate block.
    let mut zlib = vec![0x78, 0x01, 0x01];
    let n = raw.len() as u16;
    zlib.extend_from_slice(&n.to_le_bytes());
    zlib.extend_from_slice(&(!n).to_le_bytes());
    zlib.extend_from_slice(&raw);
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&size.to_be_bytes());
    ihdr.extend_from_slice(&size.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]); // 8-bit, truecolour, deflate, no filter, no interlace

    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png_chunk(&mut png, b"IHDR", &ihdr);
    png_chunk(&mut png, b"IDAT", &zlib);
    png_chunk(&mut png, b"IEND", &[]);
    png
}

fn png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc_input = kind.to_vec();
    crc_input.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_input).to_be_bytes());
}

/// 0.1 s of a 400 Hz square wave: 8 kHz, 8-bit unsigned PCM, mono.
fn wav_square() -> Vec<u8> {
    const RATE: u32 = 8000;
    let samples: Vec<u8> = (0..RATE / 10)
        .map(|i| if (i / 10) % 2 == 0 { 0xa0 } else { 0x60 })
        .collect();
    let mut wav = Vec::new();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + samples.len() as u32).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1u16.to_le_bytes()); // mono
    wav.extend_from_slice(&RATE.to_le_bytes());
    wav.extend_from_slice(&RATE.to_le_bytes()); // byte rate
    wav.extend_from_slice(&1u16.to_le_bytes()); // block align
    wav.extend_from_slice(&8u16.to_le_bytes()); // bits per sample
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&(samples.len() as u32).to_le_bytes());
    wav.extend_from_slice(&samples);
    wav
}

fn adler32(bytes: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in bytes {
        a = (a + u32::from(byte)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xedb8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

// ---------------------------------------------------------------------------
// Speex
// ---------------------------------------------------------------------------

/// The Speex streams for the `speex` crate's decoding tests: one per mode,
/// a header rate that isn't the mode's own (as `speexenc` writes for
/// 44.1 kHz input), stereo, and an Ogg stream that isn't Speex. Each holds
/// a triangle wave whose period is a whole number of samples, so its pitch
/// is exact: the tests detect it to catch audio played at the wrong rate.
fn build_speex_streams() -> Files {
    use speex::Mode::{Narrowband, UltraWideband, Wideband};
    let mut files = Files::new();
    // (file, mode, header rate, period in samples → tone, VBR)
    files.insert("nb.spx", spx_tone(Narrowband, 8000, 16, 1, false)); // 500 Hz
    files.insert("wb.spx", spx_tone(Wideband, 16000, 16, 1, false)); // 1000 Hz
    files.insert("uwb.spx", spx_tone(UltraWideband, 32000, 32, 1, true)); // 1000 Hz
    files.insert("uwb-44100.spx", spx_tone(UltraWideband, 44100, 49, 1, true)); // 900 Hz
    files.insert("stereo.spx", spx_tone(Narrowband, 8000, 16, 2, false)); // 500 Hz
    files.insert("not-speex.ogg", ogg_not_speex());
    files
}

/// 0.3 s of a triangle wave with the given period, as Ogg Speex in pages of
/// 10 packets (so every stream spans several pages).
fn spx_tone(mode: speex::Mode, rate: u32, period: u32, channels: u16, vbr: bool) -> Vec<u8> {
    let samples: Vec<i16> = (0..rate * 3 / 10)
        .flat_map(|i| {
            let sample = triangle(i, period);
            std::iter::repeat_n(sample, usize::from(channels))
        })
        .collect();
    let options = speex::EncodeOptions {
        mode,
        rate,
        channels,
        quality: 8,
        vbr,
        packets_per_page: 10,
        serial: 0x5350_5821,
    };
    speex::encode(&samples, &options)
}

/// A triangle wave at amplitude 8,000, computed in integers.
fn triangle(i: u32, period: u32) -> i16 {
    let phase = (i % period) as i32;
    let half = period as i32 / 2;
    let up = if phase < half { phase } else { period as i32 - phase };
    // `up` runs 0..=half and back; centre it and scale to ±8000.
    ((up * 2 - half) * 8000 / half) as i16
}

/// A valid Ogg stream whose first packet is not a Speex header.
fn ogg_not_speex() -> Vec<u8> {
    use ogg::writing::{PacketWriteEndInfo, PacketWriter};
    let mut out = Vec::new();
    let mut writer = PacketWriter::new(std::io::Cursor::new(&mut out));
    writer
        .write_packet(&b"vorbis not really"[..], 7, PacketWriteEndInfo::EndPage, 0)
        .unwrap();
    writer
        .write_packet(&[0u8; 32][..], 7, PacketWriteEndInfo::EndStream, 100)
        .unwrap();
    drop(writer);
    out
}

/// `speex/`: a dictionary whose sounds are Speex, for the library's
/// conversion to WAV: `hello.spx` (Ogg Speex) and `broken.spx` (not Speex)
/// in the `.mdd`, `tone.ogg` (Ogg, not Speex) in the `.mdd`, and
/// `loose.spx` (Ogg Speex) beside the `.mdx`.
fn build_speex_dictionary(files: &mut Files) {
    let mut mdx = MdxBuilder::new();
    mdx.header_attribute("Title", "Speex Test Dictionary").unwrap();
    mdx.add_entry("hello", SPEEX_ENTRY).unwrap();
    files.insert("speex/speex.mdx", finish_mdx(mdx));

    let mut mdd = MddBuilder::new();
    mdd.add_resource("\\hello.spx", &spx_tone(speex::Mode::Narrowband, 8000, 16, 1, false))
        .unwrap();
    mdd.add_resource("\\broken.spx", b"not a Speex stream").unwrap();
    mdd.add_resource("\\tone.ogg", &ogg_not_speex()).unwrap();
    files.insert("speex/speex.mdd", finish_mdd(mdd));
    files.insert(
        "speex/loose.spx",
        spx_tone(speex::Mode::Wideband, 16000, 16, 1, false),
    );
}

const SPEEX_ENTRY: &str = concat!(
    r#"<div class="entry"><b>hello</b> "#,
    r#"<a href="sound://hello.spx">mdd</a> "#,
    r#"<a href="sound://loose.spx">loose</a> "#,
    r#"<a href="sound://broken.spx">broken</a></div>"#,
);

fn verify_speex_dictionary(dir: &Path) {
    let mdx = MdxFile::open(dir.join("speex/speex.mdx")).expect("open speex.mdx");
    assert_eq!(mdx.len(), 1);
    let mdd = MddFile::open(dir.join("speex/speex.mdd")).expect("open speex.mdd");
    assert!(mdd_bytes(&mdd, "\\hello.spx").starts_with(b"OggS"));
    assert_eq!(mdd_bytes(&mdd, "\\broken.spx"), b"not a Speex stream");
    assert!(mdd_bytes(&mdd, "\\tone.ogg").starts_with(b"OggS"));
    assert!(fs::read(dir.join("speex/loose.spx")).unwrap().starts_with(b"OggS"));
}

// ---------------------------------------------------------------------------
// Lingvo sound archives
// ---------------------------------------------------------------------------

/// The sample rate of the archive fixtures' streams.
const LSA_RATE: u32 = 16000;

/// One sound of an archive fixture.
struct LsaSound {
    name: &'static str,
    /// Whether its record has the `00 FF` marker rather than `FF`.
    long_marker: bool,
    start: u32,
    length: u32,
    /// The triangle wave's period in samples (16 kHz / period = its pitch),
    /// one per channel.
    periods: &'static [u32],
}

/// The sounds of `tones.lsa`, mono, in index order. Each is a tone of its
/// own pitch and length. `Mid` and `high` have 500 silent samples between
/// them, as some real archives put between every pair, and `empty` (zero
/// samples) sits in that place. The last sound ends on the stream's last
/// sample.
const LSA_SOUNDS: &[LsaSound] = &[
    LsaSound { name: "low.wav", long_marker: true, start: 0, length: 4000, periods: &[40] }, // 400 Hz
    LsaSound { name: "Mid.wav", long_marker: false, start: 4000, length: 6000, periods: &[20] }, // 800 Hz
    LsaSound { name: "empty.wav", long_marker: false, start: 10500, length: 0, periods: &[1] },
    LsaSound { name: "high.wav", long_marker: true, start: 10500, length: 5000, periods: &[10] }, // 1600 Hz
    LsaSound { name: "last word.wav", long_marker: false, start: 15500, length: 3000, periods: &[8] }, // 2000 Hz
];

/// The sounds of `stereo.lsa`: a different tone in each channel.
const LSA_STEREO_SOUNDS: &[LsaSound] = &[
    LsaSound { name: "first.wav", long_marker: false, start: 0, length: 4000, periods: &[40, 16] }, // 400 Hz, 1 kHz
    LsaSound { name: "second.wav", long_marker: false, start: 4000, length: 3000, periods: &[8, 20] }, // 2 kHz, 800 Hz
];

/// `tones.lsa` and `stereo.lsa`, for the `lsa` crate's tests.
fn build_lsa_streams() -> Files {
    let mut files = Files::new();
    files.insert("tones.lsa", lsa_archive(LSA_SOUNDS));
    files.insert("stereo.lsa", lsa_archive(LSA_STEREO_SOUNDS));
    files
}

/// `lsa/tones.lsa`: the same archive, for the app's tests.
fn build_lsa_archive(files: &mut Files) {
    files.insert("lsa/tones.lsa", lsa_archive(LSA_SOUNDS));
}

/// The channel count of an archive of `sounds`.
fn lsa_channels(sounds: &[LsaSound]) -> usize {
    sounds[0].periods.len()
}

/// A Lingvo sound archive of `sounds`: the `L9SA` signature, the count, a
/// record per sound, then one Ogg Vorbis stream holding them all, in pages
/// small enough that the stream spans several.
fn lsa_archive(sounds: &[LsaSound]) -> Vec<u8> {
    let mut out = lsa_index(sounds);
    out.extend(lsa_stream(sounds));
    out
}

/// The index of an archive of `sounds`: everything before its stream.
fn lsa_index(sounds: &[LsaSound]) -> Vec<u8> {
    let mut out = vec![b'L', 0, b'9', 0, b'S', 0, b'A', 0, 0xFF];
    out.extend((sounds.len() as u32).to_le_bytes());
    for (i, sound) in sounds.iter().enumerate() {
        out.extend(sound.name.encode_utf16().chain([0x0D, 0x0A]).flat_map(u16::to_le_bytes));
        if sound.long_marker {
            out.push(0x00);
        }
        out.push(0xFF);
        // The first record has no start: it starts at sample 0.
        if i > 0 {
            out.extend(sound.start.to_le_bytes());
            out.push(0xFF);
        }
        out.extend(sound.length.to_le_bytes());
    }
    out
}

/// The Ogg Vorbis stream of an archive of `sounds`: each sound's tones in
/// its range, silence between.
fn lsa_stream(sounds: &[LsaSound]) -> Vec<u8> {
    use std::num::{NonZeroU32, NonZeroU8};
    use vorbis_rs::{VorbisBitrateManagementStrategy, VorbisEncoderBuilder};

    let channels = lsa_channels(sounds);
    let total = sounds.iter().map(|s| s.start + s.length).max().unwrap();
    let mut planes = vec![vec![0f32; total as usize]; channels];
    for sound in sounds {
        for (plane, &period) in planes.iter_mut().zip(sound.periods) {
            for i in 0..sound.length {
                plane[(sound.start + i) as usize] = f32::from(triangle(i, period)) / 32768.0;
            }
        }
    }
    let mut encoder = VorbisEncoderBuilder::new_with_serial(
        NonZeroU32::new(LSA_RATE).unwrap(),
        NonZeroU8::new(channels as u8).unwrap(),
        Vec::new(),
        0x4C53_4121,
    )
    .bitrate_management_strategy(VorbisBitrateManagementStrategy::QualityVbr { target_quality: 0.3 })
    .minimum_page_data_size(Some(256))
    .build()
    .expect("set up the Vorbis encoder");
    for from in (0..total as usize).step_by(1024) {
        let to = (from + 1024).min(total as usize);
        let block: Vec<&[f32]> = planes.iter().map(|plane| &plane[from..to]).collect();
        encoder.encode_audio_block(&block).expect("encode Vorbis");
    }
    encoder.finish().expect("finish the Vorbis stream")
}

/// Whether the archive `on_disk` matches the freshly built `fresh`. The
/// Vorbis encoder computes in floating point, so its stream may differ by a
/// bit between platforms: the index must be identical byte for byte, and
/// the stream is left to [`verify_lsa`], which decodes it.
fn lsa_matches(on_disk: &[u8], fresh: &[u8]) -> bool {
    let index = |bytes: &[u8]| bytes.windows(4).position(|w| w == b"OggS").map(|end| bytes[..end].to_vec());
    index(on_disk).is_some() && index(on_disk) == index(fresh)
}

/// Checks the archive fixtures: that they read as the archives of their
/// sounds, that each sound decodes (with the `lsa` crate) to its length and
/// its tone in each channel, and that `tones.lsa`'s stream spans several
/// pages with a page boundary inside `Mid` (the `lsa` crate's test of
/// decoding across one relies on it).
fn verify_lsa(dir: &Path, name: &str, sounds: &[LsaSound]) {
    let path = dir.join(name);
    let archive = lsa::Archive::open(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let entries: Vec<(&str, u32, u32)> =
        archive.entries().iter().map(|e| (e.name.as_str(), e.start, e.length)).collect();
    let expected: Vec<(&str, u32, u32)> = sounds.iter().map(|s| (s.name, s.start, s.length)).collect();
    assert_eq!(entries, expected, "{name}");
    let channels = lsa_channels(sounds);
    for (entry, sound) in archive.entries().iter().zip(sounds) {
        let wav = archive.decode(entry).unwrap_or_else(|e| panic!("{name} {}: {e}", sound.name));
        assert_eq!((wav.sample_rate, usize::from(wav.channels)), (LSA_RATE, channels), "{name} {}", sound.name);
        assert_eq!(wav.samples.len(), sound.length as usize * channels, "{name} {}", sound.name);
        if sound.length == 0 {
            continue;
        }
        for (c, &period) in sound.periods.iter().enumerate() {
            let samples: Vec<i16> = wav.samples.iter().skip(c).step_by(channels).copied().collect();
            // Its own pitch is far stronger than any other sound's.
            let own = tone_power(&samples, period);
            for other in sounds.iter().flat_map(|s| s.periods).filter(|&&p| p != period && p > 1) {
                assert!(own > 10.0 * tone_power(&samples, *other), "{name} {} channel {c}", sound.name);
            }
        }
    }

    if name == "tones.lsa" {
        let bytes = fs::read(&path).expect("read the archive fixture");
        let stream = &bytes[lsa_index(sounds).len()..];
        let mut reader = ogg::reading::PacketReader::new(std::io::Cursor::new(stream));
        let mut page_ends = Vec::new();
        while let Some(packet) = reader.read_packet().expect("read the Ogg stream") {
            if packet.last_in_page() {
                page_ends.push(packet.absgp_page());
            }
        }
        let mid = &sounds[1];
        assert!(page_ends.len() >= 4, "{page_ends:?}");
        assert!(
            page_ends.iter().any(|&end| end > u64::from(mid.start) && end < u64::from(mid.start + mid.length)),
            "a page ends inside Mid: {page_ends:?}"
        );
        let last = sounds.last().unwrap();
        assert_eq!(page_ends.last(), Some(&u64::from(last.start + last.length)), "the stream ends with the last sound");
    }
}

/// The power of `samples` at the pitch of a wave of `period` samples
/// (Goertzel).
fn tone_power(samples: &[i16], period: u32) -> f64 {
    let coeff = 2.0 * (2.0 * std::f64::consts::PI / f64::from(period)).cos();
    let (mut s1, mut s2) = (0.0, 0.0);
    for &x in samples {
        let s0 = f64::from(x) + coeff * s1 - s2;
        s2 = s1;
        s1 = s0;
    }
    s1 * s1 + s2 * s2 - coeff * s1 * s2
}

// ---------------------------------------------------------------------------
// DSL
// ---------------------------------------------------------------------------

/// `dsl/basic.dsl`: a plain DSL dictionary in UTF-16LE with a byte-order
/// mark, as ABBYY Lingvo writes them.
fn build_dsl_basic(files: &mut Files) {
    files.insert("dsl/basic.dsl", utf16le_with_bom(DSL_BASIC));
}

/// Header, then cards: unindented headword lines, each followed by its
/// tab-indented body. Lines end in LF, except the `crlf` card's. `Ċ`
/// (U+010A) and `ਕ` (U+0A15) each hold a 0x0A byte that isn't a line feed.
const DSL_BASIC: &str = concat!(
    "#NAME\t\"Basic DSL Test\"\n",
    "#INDEX_LANGUAGE\t\"English\"\n",
    "#CONTENTS_LANGUAGE\t\"Russian\"\n",
    "\n",
    "apple\n",
    "\t[m1]1) [b]яблоко[/b][/m]\n",
    "\t[m2][i]an \\[escaped\\] example[/i][/m]\n",
    "\n",
    "bank\n",
    "\t[m1]берег реки[/m]\n",
    "\n",
    "bank\n",
    "\t[m1]банк[/m]\n",
    "résumé\n",
    "\t[m1]резюме (Ċ, ਕ: a 0x0A byte inside a character)[/m]\n",
    "fish \\(n.\\)\n",
    "\t[m1]рыба[/m]\n",
    "crlf\r\n",
    "\t[m1]строка[/m]\r\n",
);

/// Decodes `dsl/basic.dsl` independently of the app's reader and checks
/// its header and headword lines.
fn verify_dsl_basic(dir: &Path) {
    let bytes = fs::read(dir.join("dsl/basic.dsl")).expect("read basic.dsl");
    let (bom, rest) = bytes.split_at(2);
    assert_eq!(bom, [0xFF, 0xFE], "UTF-16LE byte-order mark");
    let units: Vec<u16> = rest.as_chunks::<2>().0.iter().map(|&p| u16::from_le_bytes(p)).collect();
    let text = String::from_utf16(&units).expect("valid UTF-16");
    assert!(text.starts_with("#NAME\t\"Basic DSL Test\"\n"));
    let headwords: Vec<&str> = text
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with(['#', '\t']))
        .collect();
    assert_eq!(headwords, ["apple", "bank", "bank", "résumé", "fish \\(n.\\)", "crlf"]);
}

/// `dsl-encodings/`: one small dictionary written in each encoding a DSL
/// file comes in. All but `latin.dsl` hold the same text, so they must read
/// the same as `utf16le.dsl`.
fn build_dsl_encodings(files: &mut Files) {
    let mut utf16le_no_bom = utf16le_with_bom(DSL_ENCODINGS);
    utf16le_no_bom.drain(..2);
    let mut utf8 = vec![0xEF, 0xBB, 0xBF];
    utf8.extend(DSL_ENCODINGS.as_bytes());
    files.insert("dsl-encodings/utf16le.dsl", utf16le_with_bom(DSL_ENCODINGS));
    files.insert("dsl-encodings/utf16le-no-bom.dsl", utf16le_no_bom);
    files.insert("dsl-encodings/utf16be.dsl", utf16be_with_bom(DSL_ENCODINGS));
    files.insert("dsl-encodings/utf8.dsl", utf8);
    files.insert("dsl-encodings/utf8-no-bom.dsl", DSL_ENCODINGS.as_bytes().to_vec());
    files.insert("dsl-encodings/cp1251.dsl", single_byte(encoding_rs::WINDOWS_1251, DSL_ENCODINGS));
    files.insert("dsl-encodings/latin.dsl", single_byte(encoding_rs::WINDOWS_1252, DSL_LATIN));
}

/// Russian headwords, so that a wrong guess of the encoding shows.
const DSL_ENCODINGS: &str = concat!(
    "#NAME\t\"Encodings DSL Test\"\n",
    "#INDEX_LANGUAGE\t\"Russian\"\n",
    "#CONTENTS_LANGUAGE\t\"English\"\n",
    "\n",
    "кошка\n",
    "\t[m1][b]cat[/b][/m]\n",
    "\n",
    "собака\n",
    "\t[m1]dog \\[n\\][/m]\n",
);

/// Windows-1252 without a byte-order mark, declared by `#CODEPAGE`: read as
/// the Windows-1251 fallback, `café` would come out as `cafй`.
const DSL_LATIN: &str = concat!(
    "#NAME\t\"Latin DSL Test\"\n",
    "#CODEPAGE\t\"Latin\"\n",
    "\n",
    "café\n",
    "\t[m1]coffee shop[/m]\n",
);

/// Decodes the `dsl-encodings/` files independently of the app's reader and
/// checks that each holds its text.
fn verify_dsl_encodings(dir: &Path) {
    let read = |name: &str| fs::read(dir.join("dsl-encodings").join(name)).expect("read encodings fixture");
    let utf16 = |bytes: &[u8], from: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|&p| from(p)).collect();
        String::from_utf16(&units).expect("valid UTF-16")
    };
    let le = read("utf16le.dsl");
    assert_eq!(le[..2], [0xFF, 0xFE]);
    assert_eq!(utf16(&le[2..], u16::from_le_bytes), DSL_ENCODINGS);
    assert_eq!(utf16(&read("utf16le-no-bom.dsl"), u16::from_le_bytes), DSL_ENCODINGS);
    let be = read("utf16be.dsl");
    assert_eq!(be[..2], [0xFE, 0xFF]);
    assert_eq!(utf16(&be[2..], u16::from_be_bytes), DSL_ENCODINGS);
    assert_eq!(read("utf8.dsl")[3..], *DSL_ENCODINGS.as_bytes());
    assert_eq!(read("utf8-no-bom.dsl"), DSL_ENCODINGS.as_bytes());
    let cp1251 = read("cp1251.dsl");
    let (cp1251, _, bad) = encoding_rs::WINDOWS_1251.decode(&cp1251);
    assert!(!bad && cp1251 == DSL_ENCODINGS);
    let latin = read("latin.dsl");
    let (latin, _, bad) = encoding_rs::WINDOWS_1252.decode(&latin);
    assert!(!bad && latin == DSL_LATIN);
}

fn utf16le_with_bom(text: &str) -> Vec<u8> {
    let mut bytes = vec![0xFF, 0xFE];
    bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
    bytes
}

fn utf16be_with_bom(text: &str) -> Vec<u8> {
    let mut bytes = vec![0xFE, 0xFF];
    bytes.extend(text.encode_utf16().flat_map(u16::to_be_bytes));
    bytes
}

/// `text` in a single-byte encoding that has every character of it.
fn single_byte(encoding: &'static encoding_rs::Encoding, text: &str) -> Vec<u8> {
    let (bytes, _, unmappable) = encoding.encode(text);
    assert!(!unmappable, "{text:?} fits {}", encoding.name());
    bytes.into_owned()
}

/// `dsl-dz/`: `basic.dsl` compressed two ways. `basic.dsl.dz` is a dictzip
/// file with chunks of only `DICTZIP_CHUNK` bytes, so cards cross chunk
/// boundaries; `no-index.dsl.dz` is plain gzip, without the chunk table.
fn build_dsl_dictzip(files: &mut Files) {
    let text = utf16le_with_bom(DSL_BASIC);
    files.insert("dsl-dz/basic.dsl.dz", dictzip(&text, DICTZIP_CHUNK));
    files.insert("dsl-dz/no-index.dsl.dz", gzip(&text, &[]));
}

/// Uncompressed bytes per dictzip chunk in `dsl-dz/basic.dsl.dz`.
const DICTZIP_CHUNK: usize = 64;

/// `data` as a dictzip file: gzip whose deflate stream is fully flushed every
/// `chunk` input bytes, with the compressed size of each chunk listed in an
/// `RA` extra field.
fn dictzip(data: &[u8], chunk: usize) -> Vec<u8> {
    let (deflated, sizes) = deflate(data, chunk);
    let mut ra = Vec::new();
    for value in [1, chunk, sizes.len()].into_iter().chain(sizes) {
        ra.extend(u16::try_from(value).expect("fits the RA field").to_le_bytes());
    }
    let mut extra = b"RA".to_vec();
    extra.extend(u16::try_from(ra.len()).unwrap().to_le_bytes());
    extra.extend(ra);
    gzip_around(data, &extra, &deflated)
}

/// `data` as a plain gzip file with the extra field `extra` (none if empty).
fn gzip(data: &[u8], extra: &[u8]) -> Vec<u8> {
    let (deflated, _) = deflate(data, data.len().max(1));
    gzip_around(data, extra, &deflated)
}

fn gzip_around(data: &[u8], extra: &[u8], deflated: &[u8]) -> Vec<u8> {
    // No modification time, and the FEXTRA flag if there is an extra field.
    let mut out = vec![0x1F, 0x8B, 8, if extra.is_empty() { 0 } else { 4 }, 0, 0, 0, 0, 0, 0xFF];
    if !extra.is_empty() {
        out.extend(u16::try_from(extra.len()).unwrap().to_le_bytes());
        out.extend(extra);
    }
    out.extend(deflated);
    out.extend(crc32(data).to_le_bytes());
    out.extend(u32::try_from(data.len()).unwrap().to_le_bytes());
    out
}

/// Raw deflate of `data`, fully flushed after every `chunk` bytes, and the
/// compressed size of each chunk.
fn deflate(data: &[u8], chunk: usize) -> (Vec<u8>, Vec<usize>) {
    use flate2::{Compress, Compression, FlushCompress, Status};
    let mut compress = Compress::new(Compression::best(), false);
    let mut out = Vec::new();
    let mut sizes = Vec::new();
    let pieces: Vec<&[u8]> = data.chunks(chunk).collect();
    for (i, piece) in pieces.iter().enumerate() {
        let last = i + 1 == pieces.len();
        let flush = if last { FlushCompress::Finish } else { FlushCompress::Full };
        let start = out.len();
        let consumed = compress.total_in();
        loop {
            out.reserve(1024);
            let fed = (compress.total_in() - consumed) as usize;
            let status = compress.compress_vec(&piece[fed..], &mut out, flush).expect("deflate");
            let done = compress.total_in() - consumed == piece.len() as u64 && out.len() < out.capacity();
            if status == Status::StreamEnd || (!last && done) {
                break;
            }
        }
        sizes.push(out.len() - start);
    }
    (out, sizes)
}

/// Checks the `dsl-dz/` files against `dsl/basic.dsl`: each decompresses to
/// it, and the dictzip chunk table adds up.
fn verify_dsl_dictzip(dir: &Path) {
    use std::io::Read;
    let plain = fs::read(dir.join("dsl/basic.dsl")).expect("read basic.dsl");
    for name in ["basic.dsl.dz", "no-index.dsl.dz"] {
        let file = fs::read(dir.join("dsl-dz").join(name)).expect("read dictzip fixture");
        let mut text = Vec::new();
        flate2::read::GzDecoder::new(&file[..]).read_to_end(&mut text).expect("valid gzip");
        assert_eq!(text, plain, "{name} holds basic.dsl");
    }
    let file = fs::read(dir.join("dsl-dz/basic.dsl.dz")).unwrap();
    assert_eq!(file[3], 4, "FEXTRA");
    let word = |at: usize| usize::from(u16::from_le_bytes([file[at], file[at + 1]]));
    assert_eq!(&file[12..14], b"RA");
    let (chunk, count) = (word(18), word(20));
    assert_eq!(chunk, DICTZIP_CHUNK);
    assert_eq!(count, plain.len().div_ceil(chunk));
    let compressed: usize = (0..count).map(|i| word(22 + 2 * i)).sum();
    assert_eq!(12 + word(10) + compressed + 8, file.len(), "the chunk sizes cover the deflate stream");
}

/// `dsl/headwords.dsl`: every way a DSL card declares its headwords. Its
/// icon is the same-named picture beside it.
fn build_dsl_headwords(files: &mut Files) {
    files.insert("dsl/headwords.dsl", utf16le_with_bom(DSL_HEADWORDS));
    files.insert("dsl/headwords.png", png_checker(4, [0x30, 0x30, 0xd0]));
}

/// Optional and unsorted parts, a card with two headword lines and an `@`
/// subentry, comments, and a line with more optional parts than the cap.
const DSL_HEADWORDS: &str = concat!(
    "#NAME\t\"Headwords DSL Test\"\n",
    "\n",
    "colo(u)r\n",
    "\t[m1]цвет[/m]\n",
    "{to }abjure\n",
    "\t[m1]отрекаться[/m]\n",
    "car\n",
    "automobile\n",
    "\t[m1]автомобиль[/m]\n",
    "\t@ car park\n",
    "\t[m1]автостоянка[/m]\n",
    "\t@\n",
    "\t[m1]see also: garage[/m]\n",
    "{{editor's note}}tea\n",
    "\t[m1]чай {{check this}}[/m]\n",
    "\t{{a comment\n",
    "\tover two lines}}[m1]напиток[/m]\n",
    "a(b)(c)(d)(e)(f)\n",
    "\t[m1]many optional parts[/m]\n",
);

fn verify_dsl_headwords(dir: &Path) {
    let bytes = fs::read(dir.join("dsl/headwords.dsl")).expect("read headwords.dsl");
    let (bom, rest) = bytes.split_at(2);
    assert_eq!(bom, [0xFF, 0xFE], "UTF-16LE byte-order mark");
    let units: Vec<u16> = rest.as_chunks::<2>().0.iter().map(|&p| u16::from_le_bytes(p)).collect();
    let text = String::from_utf16(&units).expect("valid UTF-16");
    let headwords: Vec<&str> = text
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with(['#', '\t']))
        .collect();
    assert_eq!(headwords, ["colo(u)r", "{to }abjure", "car", "automobile", "{{editor's note}}tea", "a(b)(c)(d)(e)(f)"]);
    assert!(text.contains("\t@ car park\n\t[m1]автостоянка[/m]\n\t@\n"));
}

/// `dsl/markup.dsl`: a card using every kind of markup, misnested the way
/// Lingvo dictionaries often are, and the icon its `#ICON_FILE` names.
fn build_dsl_markup(files: &mut Files) {
    files.insert("dsl/markup.dsl", utf16le_with_bom(DSL_MARKUP));
    files.insert("dsl/markup-icon.png", png_checker(4, [0xd0, 0x30, 0x30]));
}

const DSL_MARKUP: &str = concat!(
    "#NAME\t\"Markup DSL Test\"\n",
    "#ICON_FILE\t\"markup-icon.png\"\n",
    "#INDEX_LANGUAGE\t\"English\"\n",
    "#CONTENTS_LANGUAGE\t\"Russian\"\n",
    "\n",
    "cat\n",
    "\t[m1][b]1.[/b] [p]n[/p] [t]\\[kæt\\][/t] [s]cat.wav[/s]\n",
    "\t[m2][trn][c red]кот, [i]кошка[/c] (domestic)[/i][/trn]\n",
    "\t[m2][ex][lang id=1033]The cat sat.[/lang][/ex]\n",
    "\t[m2][com]see also[/com] [ref]dog[/ref], <<hot dog>>\n",
    "\t[m2][s]cat.png[/s] [url]https://example.com/cat[/url]\n",
    "dog\n",
    "\t[m1][trn]собака[/trn]\n",
    "hot dog\n",
    "\t[m1][trn]хот-дог[/trn]\n",
);

fn verify_dsl_markup(dir: &Path) {
    let bytes = fs::read(dir.join("dsl/markup.dsl")).expect("read markup.dsl");
    let (bom, rest) = bytes.split_at(2);
    assert_eq!(bom, [0xFF, 0xFE], "UTF-16LE byte-order mark");
    let units: Vec<u16> = rest.as_chunks::<2>().0.iter().map(|&p| u16::from_le_bytes(p)).collect();
    let text = String::from_utf16(&units).expect("valid UTF-16");
    let headwords: Vec<&str> = text
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with(['#', '\t']))
        .collect();
    assert_eq!(headwords, ["cat", "dog", "hot dog"]);
    assert!(text.contains("[trn][c red]кот, [i]кошка[/c] (domestic)[/i][/trn]"));
}

/// `dsl/markup_abrv.dsl`: the abbreviations file of `markup.dsl`, which
/// explains its `[p]n[/p]` label.
fn build_dsl_abbreviations(files: &mut Files) {
    files.insert("dsl/markup_abrv.dsl", utf16le_with_bom(DSL_ABBREVIATIONS));
}

const DSL_ABBREVIATIONS: &str = concat!(
    "#NAME\t\"Markup DSL Test abbreviations\"\n",
    "\n",
    "n\n",
    "\tnoun\n",
    "сущ.\n",
    "\t[i]имя[/i] существительное\n",
);

fn verify_dsl_abbreviations(dir: &Path) {
    let bytes = fs::read(dir.join("dsl/markup_abrv.dsl")).expect("read markup_abrv.dsl");
    let units: Vec<u16> = bytes[2..].as_chunks::<2>().0.iter().map(|&p| u16::from_le_bytes(p)).collect();
    let text = String::from_utf16(&units).expect("valid UTF-16");
    assert!(bytes.starts_with(&[0xFF, 0xFE]) && text.contains("\nn\n\tnoun\n"));
}

/// `dsl-resources/`: pictures and sounds shipped with a DSL dictionary, in
/// a resource archive (`zipped.dsl.files.zip`) and in a resource folder
/// (`foldered.dsl.dz.files/`).
fn build_dsl_resources(files: &mut Files) {
    let card = |name: &str| {
        format!("#NAME\t\"{name}\"\n\ncat\n\t[m1][s]cat.png[/s] [s]sounds/cat.wav[/s] [s]missing.wav[/s]\n")
    };
    let picture = png_checker(4, [0x30, 0x90, 0x30]);
    let sound = wav_square();
    files.insert("dsl-resources/zipped.dsl", utf16le_with_bom(&card("Zipped Resources")));
    files.insert(
        "dsl-resources/zipped.dsl.files.zip",
        stored_zip(&[("cat.png", &picture), ("sounds/cat.wav", &sound)]),
    );
    let text = utf16le_with_bom(&card("Foldered Resources"));
    files.insert("dsl-resources/foldered.dsl.dz", dictzip(&text, DICTZIP_CHUNK));
    files.insert("dsl-resources/foldered.dsl.dz.files/cat.png", picture);
    files.insert("dsl-resources/foldered.dsl.dz.files/sounds/cat.wav", sound);
}

/// A zip archive of `entries`, uncompressed, dated 1980-01-01 and marked as
/// made on Unix, so that it is byte-for-byte the same on every platform.
fn stored_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    use std::io::Write;
    use zip::write::SimpleFileOptions;
    let options = SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        .last_modified_time(zip::DateTime::default())
        .unix_permissions(0o644)
        // Otherwise the host's: DOS on Windows, Unix elsewhere.
        .system(zip::System::Unix);
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, bytes) in entries {
        zip.start_file(*name, options).expect("start zip entry");
        zip.write_all(bytes).expect("write zip entry");
    }
    zip.finish().expect("finish zip").into_inner()
}

fn verify_dsl_resources(dir: &Path) {
    let dir = dir.join("dsl-resources");
    let file = fs::File::open(dir.join("zipped.dsl.files.zip")).expect("open zipped.dsl.files.zip");
    let mut zip = zip::ZipArchive::new(file).expect("valid zip");
    assert_eq!(zip.len(), 2);
    let mut png = Vec::new();
    std::io::Read::read_to_end(&mut zip.by_name("cat.png").expect("cat.png in the zip"), &mut png).unwrap();
    assert!(png.starts_with(b"\x89PNG"));
    assert!(zip.by_name("sounds/cat.wav").is_ok());
    assert!(fs::read(dir.join("foldered.dsl.dz.files/sounds/cat.wav")).unwrap().starts_with(b"RIFF"));
}

/// `dsl/markup.ann`: the annotation of `markup.dsl`, in UTF-8 without a
/// byte-order mark, with a `#` directive to be left out and text that must
/// not become markup.
fn build_dsl_annotation(files: &mut Files) {
    files.insert("dsl/markup.ann", DSL_ANNOTATION.as_bytes().to_vec());
}

const DSL_ANNOTATION: &str = "#NAME\t\"Markup DSL Test\"\nCats & dogs, <b>not bold</b>.\nВторая строка.\n";

fn verify_dsl_annotation(dir: &Path) {
    let bytes = fs::read(dir.join("dsl/markup.ann")).expect("read markup.ann");
    let text = String::from_utf8(bytes).expect("UTF-8");
    assert!(text.starts_with("#NAME") && text.contains("<b>not bold</b>"));
}

/// `dsl-sounds/`: a DSL dictionary whose sounds are mostly in no file of its
/// own, for the fallback to sound archives: `High.wav` only `lsa/tones.lsa`
/// has (as `high.wav`), `low.wav` both it and the loose file beside the
/// dictionary have, and `missing.wav` nothing has. `named.dsl` plays
/// `High.wav` too, but names its archive, `Other`, with `#SOUND_DICTIONARY`.
fn build_dsl_sounds(files: &mut Files) {
    files.insert("dsl-sounds/sounds.dsl", utf16le_with_bom(DSL_SOUNDS));
    files.insert("dsl-sounds/named.dsl", utf16le_with_bom(DSL_NAMED_SOUNDS));
    files.insert("dsl-sounds/low.wav", wav_square());
}

const DSL_SOUNDS: &str = concat!(
    "#NAME\t\"Sounds DSL Test\"\n",
    "\n",
    "high\n",
    "\t[m1][s]High.wav[/s] [s]low.wav[/s] [s]missing.wav[/s] [s]high.png[/s]\n",
);

const DSL_NAMED_SOUNDS: &str = concat!(
    "#NAME\t\"Named Sounds DSL Test\"\n",
    "#SOUND_DICTIONARY\t\"Other\"\n",
    "\n",
    "high\n",
    "\t[m1][s]High.wav[/s]\n",
);

fn verify_dsl_sounds(dir: &Path) {
    let read_utf16 = |name: &str| {
        let bytes = fs::read(dir.join("dsl-sounds").join(name)).unwrap_or_else(|e| panic!("read {name}: {e}"));
        assert!(bytes.starts_with(&[0xFF, 0xFE]), "{name}: byte-order mark");
        let units: Vec<u16> = bytes[2..].as_chunks::<2>().0.iter().map(|&p| u16::from_le_bytes(p)).collect();
        String::from_utf16(&units).expect("valid UTF-16")
    };
    assert!(read_utf16("sounds.dsl").contains("\nhigh\n\t[m1][s]High.wav[/s]"));
    let named = read_utf16("named.dsl");
    assert!(named.contains("#SOUND_DICTIONARY\t\"Other\"\n") && named.contains("\nhigh\n\t[m1][s]High.wav[/s]"));
    assert!(fs::read(dir.join("dsl-sounds/low.wav")).unwrap().starts_with(b"RIFF"));
}

/// Checks the icon fixtures: `icon/`, and the DSL icons beside `dsl/`.
fn verify_icons(dir: &Path) {
    let mdx = MdxFile::open(dir.join("icon/icon.mdx")).expect("open icon.mdx");
    let keys: Vec<String> = mdx.entries().map(|e| e.unwrap().key().to_owned()).collect();
    assert_eq!(keys, ["icon"]);
    let bmp = fs::read(dir.join("icon/icon.bmp")).expect("read icon.bmp");
    assert!(bmp.starts_with(b"BM") && bmp.len() == 58);
    for png in ["dsl/markup-icon.png", "dsl/headwords.png"] {
        assert!(fs::read(dir.join(png)).expect("read DSL icon").starts_with(b"\x89PNG"), "{png}");
    }
}
