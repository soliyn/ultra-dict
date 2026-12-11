//! Smoke test over a local folder of real dictionaries (never committed).
//!
//! ```text
//! ULTRA_DICT_REFERENCE_DIR=/path/to/dictionaries cargo test --release --test reference_set -- --ignored --nocapture
//! ```
//!
//! Every dictionary file found (recursively) is opened through the format
//! layer, all headwords are enumerated, the first and last entries are
//! fetched, and one resource referenced by the first few articles is looked
//! up; a sound archive's last sound is decoded instead. A file the format
//! refuses with a readable reason (`FormatError::Refused`, such as a
//! DRM-protected Kindle book, or `FormatError::Missing`, a missing
//! companion file) is listed as refused, with the reason, and doesn't fail
//! the run. An empty StarDict `.ifo` (the reference set's damaged Kindle
//! En-Ru conversion) must be refused with exactly [`EMPTY_IFO`]; anything
//! else for it fails. Use it to accept a replacement reader against the
//! manual reference set.
//!
//! `indexing_benchmark` times indexing the largest file of each format
//! found (MDict, DSL, Lingvo sound archive, Kindle, StarDict) through the
//! library, and for a sound archive, decoding its last sound. A StarDict
//! dictionary's size is its `.dict` or `.dict.dz`'s, not its `.ifo`'s.

use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::time::Instant;

use ultra_dict_lib::format::{self, Dictionary, FormatError};
use ultra_dict_lib::library::{Library, Status};

/// The reason an empty `.ifo` is refused with (docs/spec-v2.md, "Files").
const EMPTY_IFO: &str = "The .ifo file is empty";

#[test]
#[ignore = "needs ULTRA_DICT_REFERENCE_DIR"]
fn reference_dictionaries_open_and_read() {
    let dir = std::env::var_os("ULTRA_DICT_REFERENCE_DIR").expect("set ULTRA_DICT_REFERENCE_DIR");
    let mut files = Vec::new();
    collect(Path::new(&dir), &mut files);
    files.sort();
    assert!(!files.is_empty(), "no dictionary files found");

    let mut failures = Vec::new();
    let mut refused = 0;
    for path in &files {
        let started = Instant::now();
        let opened = format::open(path);
        if is_empty_ifo(path) {
            match opened {
                Err(FormatError::Refused(reason)) if reason == EMPTY_IFO => {
                    println!("REFUSED {} | {EMPTY_IFO} (expected)", path.display());
                    refused += 1;
                }
                Err(e) => {
                    println!("FAIL {} | an empty .ifo refused with another reason: {e}", path.display());
                    failures.push(path.clone());
                }
                Ok(_) => {
                    println!("FAIL {} | an empty .ifo opened", path.display());
                    failures.push(path.clone());
                }
            }
            continue;
        }
        let dict = match opened {
            Ok(dict) => dict,
            Err(e @ (FormatError::Refused(_) | FormatError::Missing(_))) => {
                println!("REFUSED {} | {e}", path.display());
                refused += 1;
                continue;
            }
            Err(e) => {
                println!("FAIL {} | {e}", path.display());
                failures.push(path.clone());
                continue;
            }
        };
        match check(path, dict.as_ref()) {
            Ok(summary) => println!("ok   {} | {summary} | {:?}", path.display(), started.elapsed()),
            Err(e) => {
                println!("FAIL {} | {e}", path.display());
                failures.push(path.clone());
            }
        }
    }
    println!("{} files, {refused} refused, {} failed", files.len(), failures.len());
    assert!(failures.is_empty(), "failed: {failures:#?}");
}

/// Whether `path` is a StarDict `.ifo` file of no bytes.
fn is_empty_ifo(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("ifo"))
        && std::fs::metadata(path).is_ok_and(|metadata| metadata.len() == 0)
}

fn check(path: &Path, dict: &dyn Dictionary) -> Result<String, String> {
    let mut count = 0u64;
    let mut first = None;
    let mut last = None;
    let mut last_text = String::new();
    for headword in dict.headwords() {
        let headword = headword.map_err(|e| format!("headword {count}: {e}"))?;
        if first.is_none() {
            first = Some(headword.locator);
        }
        last = Some(headword.locator);
        last_text = headword.text;
        count += 1;
    }
    // Some formats only estimate the count (`Dictionary::headword_count`).
    let declared = dict.headword_count();
    let mut sampled = Vec::new();
    for locator in [first, last].into_iter().flatten() {
        sampled.push(dict.entry(locator).map_err(|e| format!("entry: {e}"))?);
    }
    let resource = if format::is_sound_archive(path) {
        last_sound(dict, &last_text)?
    } else {
        sample_resource(dict, &sampled)?
    };
    Ok(format!(
        "{:?} | {count} headwords ({declared} declared) | resource {resource}",
        dict.metadata().title
    ))
}

/// Decodes a sound archive's last sound, named `name`, which seeks to the
/// end of its stream.
fn last_sound(dict: &dyn Dictionary, name: &str) -> Result<String, String> {
    let started = Instant::now();
    let wav = dict.resource(name).map_err(|e| format!("sound {name:?}: {e}"))?;
    let wav = wav.ok_or_else(|| format!("sound {name:?} not found"))?;
    Ok(format!("last sound {name:?} decoded to {} bytes in {:.1?}", wav.len(), started.elapsed()))
}

/// Looks up the first `src="…"` / `href="….css"` reference found in the
/// sampled articles, if any.
fn sample_resource(dict: &dyn Dictionary, articles: &[String]) -> Result<String, String> {
    for article in articles {
        for attr in ["src=\"", "href=\""] {
            for (at, _) in article.match_indices(attr) {
                let rest = &article[at + attr.len()..];
                let Some(end) = rest.find('"') else { continue };
                let target = &rest[..end];
                if target.contains("://") || target.starts_with('#') || target.is_empty() {
                    continue;
                }
                if attr == "href=\"" && !target.ends_with(".css") {
                    continue;
                }
                let found = dict.resource(target).map_err(|e| format!("resource {target}: {e}"))?;
                return Ok(format!("{target:?} {}", if found.is_some() { "bundled" } else { "not bundled" }));
            }
        }
    }
    Ok("none referenced".to_owned())
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(&path, out);
        } else if format::is_dictionary_file(&path) {
            out.push(path);
        }
    }
}

/// The indexing benchmark (`docs/spec-v1.md`): indexes the largest
/// dictionary file of each format in the reference folder through the
/// library, as the app does, and reports the time.
///
/// ```text
/// ULTRA_DICT_REFERENCE_DIR=/path/to/dictionaries cargo test --release --test reference_set indexing_benchmark -- --ignored --nocapture
/// ```
#[test]
#[ignore = "needs ULTRA_DICT_REFERENCE_DIR"]
fn indexing_benchmark() {
    let dir = std::env::var_os("ULTRA_DICT_REFERENCE_DIR").expect("set ULTRA_DICT_REFERENCE_DIR");
    let mut files = Vec::new();
    collect(Path::new(&dir), &mut files);
    // The largest file of each format, by the format's name ("MDict 2.0",
    // "DSL (dictzip)" and "Lingvo sound archive" are "MDict", "DSL" and
    // "Lingvo").
    let mut largest: std::collections::BTreeMap<String, (u64, PathBuf)> = Default::default();
    for path in files {
        let Ok(dict) = format::open(&path) else { continue };
        let kind = dict.metadata().details.format.split_whitespace().next().unwrap_or("").to_owned();
        let size = data_size(&path);
        if largest.get(&kind).is_none_or(|(biggest, _)| size > *biggest) {
            largest.insert(kind, (size, path));
        }
    }
    assert!(!largest.is_empty(), "no dictionary files found");
    for (kind, (_, path)) in largest {
        benchmark(&kind, &path);
    }
}

/// The size of the file holding a dictionary's articles: a StarDict
/// `x.ifo`'s `x.dict.dz` or `x.dict`, any other dictionary's own file.
fn data_size(path: &Path) -> u64 {
    let size = |path: &Path| std::fs::metadata(path).map_or(0, |m| m.len());
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("ifo")) {
        ["dict.dz", "dict"].into_iter().map(|ext| size(&path.with_extension(ext))).find(|&n| n > 0).unwrap_or(0)
    } else {
        size(path)
    }
}

fn benchmark(kind: &str, largest: &Path) {
    let size_mb = data_size(largest) as f64 / 1e6;

    let db = tempfile::tempdir().unwrap();
    let mut library = Library::open(&db.path().join("library.sqlite3")).unwrap();
    let id = library.add_file(largest).unwrap().id;
    let mut indexer = library.indexer().unwrap();
    let started = Instant::now();
    let mut batches = 0u64;
    indexer
        .index_next(|_, _| {
            batches += 1;
            ControlFlow::Continue(())
        })
        .unwrap();
    let elapsed = started.elapsed();

    let info = library.dictionaries().unwrap().into_iter().find(|d| d.id == id).unwrap();
    assert_eq!(info.status, Status::Ready, "{}", largest.display());
    let db_mb = std::fs::read_dir(db.path())
        .unwrap()
        .flatten()
        .map(|e| e.metadata().map_or(0, |m| m.len()))
        .sum::<u64>() as f64
        / 1e6;
    let searched = Instant::now();
    let page = library.search("a", 0, 100).unwrap();
    println!(
        "{kind}: indexed {size_mb:.0} MB file: {} headwords in {elapsed:.1?} ({batches} progress reports), \
         database {db_mb:.0} MB; search \"a\" -> {} matches in {:.1?}",
        info.headword_count,
        page.total_count,
        searched.elapsed()
    );
    if format::is_sound_archive(largest) {
        // The last sound: the seek that crosses the most of the stream.
        let dict = format::open(largest).unwrap();
        let name = dict.headwords().last().unwrap().unwrap().text;
        let decoded = Instant::now();
        let sound = library.resource(id, &format!("{name}.wav")).unwrap().expect("the last sound");
        println!(
            "decoded the last sound {name:?} to {} bytes ({}) in {:.1?}",
            sound.bytes.len(),
            sound.content_type,
            decoded.elapsed()
        );
        assert_eq!(sound.content_type, "audio/wav");
    }
    // "Did you mean" scans the most candidates on a query that matches
    // nothing but shares a one-letter prefix with very many headwords.
    for query in ["recieve", "acommodate", "sxyzzy"] {
        let suggested = Instant::now();
        let page = library.search(query, 0, 100).unwrap();
        println!(
            "search {query:?} -> {} matches, suggestions {:?} in {:.1?}",
            page.total_count,
            page.suggestions,
            suggested.elapsed()
        );
    }
}
