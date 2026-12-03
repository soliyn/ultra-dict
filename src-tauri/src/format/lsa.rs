//! ABBYY Lingvo sound archives (`.lsa`), through the `lsa` crate.
//!
//! This is the only file that uses that crate; its types and errors stay
//! here.
//!
//! An archive is a dictionary of sounds. Its headwords are the sound names
//! without their audio extension, each entry is a play link to the sound,
//! and its resources are the sounds, decoded to WAV, found by name in any
//! letter case and with any audio extension.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::{Dictionary, EntryLocator, FileDetails, Format, FormatError, Headword, Metadata, display_title};

/// The entry stylesheet, light by default, dark when the system asks.
const STYLESHEET: &str = "\
.lsa-sound { font-size: 1.1em; margin: 0.2em 0; }
.lsa-play { text-decoration: none; }
.lsa-name { font-weight: bold; color: #1a4f8b; }
@media (prefers-color-scheme: dark) {
  .lsa-name { color: #8ab4f8; }
}
";

/// Extensions taken off a sound's name, in any letter case.
const AUDIO_EXTENSIONS: &[&str] = &["wav", "ogg", "mp3", "spx"];

pub(super) struct Lsa;

impl Format for Lsa {
    fn name(&self) -> &'static str {
        "Lingvo sound archive"
    }

    fn suffixes(&self) -> &'static [&'static str] {
        &["lsa"]
    }

    fn open(&self, path: &Path) -> Result<Box<dyn Dictionary>, FormatError> {
        let archive = lsa::Archive::open(path).map_err(convert_error)?;
        let mut by_name = HashMap::with_capacity(archive.entries().len());
        // The first of several sounds by one name answers for it.
        for (i, entry) in archive.entries().iter().enumerate() {
            by_name.entry(sound_key(&entry.name)).or_insert(i);
        }
        // Read from the stream's first header, not its audio.
        let stream = archive.stream().map_err(convert_error)?;
        let channels = match stream.channels {
            1 => "mono".to_owned(),
            2 => "stereo".to_owned(),
            n => n.to_string(),
        };
        let metadata = Metadata {
            title: display_title(None, path),
            description: None,
            details: FileDetails {
                format: "Lingvo sound archive".to_owned(),
                other: vec![
                    ("Sounds".to_owned(), archive.entries().len().to_string()),
                    ("Sample rate".to_owned(), format!("{} Hz", stream.sample_rate)),
                    ("Channels".to_owned(), channels),
                ],
                ..FileDetails::default()
            },
        };
        Ok(Box::new(LsaArchive { archive, by_name, metadata, path: path.to_owned() }))
    }
}

struct LsaArchive {
    archive: lsa::Archive,
    /// Each sound's [`sound_key`] → its index in the archive.
    by_name: HashMap<String, usize>,
    metadata: Metadata,
    path: PathBuf,
}

impl Dictionary for LsaArchive {
    fn metadata(&self) -> &Metadata {
        &self.metadata
    }

    fn icon_file(&self) -> Option<PathBuf> {
        super::icon_beside(&self.path)
    }

    fn headword_count(&self) -> u64 {
        self.archive.entries().len() as u64
    }

    fn headwords(&self) -> Box<dyn Iterator<Item = Result<Headword, FormatError>> + '_> {
        Box::new(self.archive.entries().iter().map(|entry| {
            Ok(Headword { text: without_audio_extension(&entry.name).to_owned(), locator: EntryLocator::from_raw(entry.record) })
        }))
    }

    fn entry(&self, locator: EntryLocator) -> Result<String, FormatError> {
        let entry = self.archive.entry_at(locator.to_raw()).ok_or(FormatError::NoSuchEntry(locator))?;
        let name = escape_html(&entry.name);
        Ok(format!(
            concat!(
                "<style>{style}</style>",
                r#"<div class="lsa-sound"><a class="lsa-play" href="sound://{href}" title="{name}">🔊</a> "#,
                r#"<span class="lsa-name">{word}</span></div>"#,
            ),
            style = STYLESHEET,
            href = escape_html(&link_path(&entry.name)),
            name = name,
            word = escape_html(without_audio_extension(&entry.name)),
        ))
    }

    /// The sound named `path`, in any letter case and with or without an
    /// audio extension, as a WAV. A sound that doesn't decode is an error.
    fn resource(&self, path: &str) -> Result<Option<Vec<u8>>, FormatError> {
        let name = path.trim_start_matches(['/', '\\']);
        let Some(&i) = self.by_name.get(&sound_key(name)) else {
            return Ok(None);
        };
        let wav = self.archive.decode(&self.archive.entries()[i]).map_err(convert_error)?;
        Ok(Some(wav.to_bytes()))
    }
}

/// `name` without an audio extension, if it has one.
fn without_audio_extension(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && AUDIO_EXTENSIONS.iter().any(|a| ext.eq_ignore_ascii_case(a)) => stem,
        _ => name,
    }
}

/// What a sound is found by: its name without an audio extension, in lower
/// case.
fn sound_key(name: &str) -> String {
    without_audio_extension(name).to_lowercase()
}

/// `name` as the path of a `sound://` link: the characters that would end a
/// URL path, or start an escape, percent-encoded.
fn link_path(name: &str) -> String {
    let mut path = String::with_capacity(name.len());
    for ch in name.chars() {
        match ch {
            '%' => path.push_str("%25"),
            '#' => path.push_str("%23"),
            '?' => path.push_str("%3F"),
            _ => path.push(ch),
        }
    }
    path
}

fn escape_html(text: &str) -> String {
    let mut html = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => html.push_str("&amp;"),
            '<' => html.push_str("&lt;"),
            '>' => html.push_str("&gt;"),
            '"' => html.push_str("&quot;"),
            '\'' => html.push_str("&#39;"),
            _ => html.push(ch),
        }
    }
    html
}

fn convert_error(error: lsa::Error) -> FormatError {
    match error {
        lsa::Error::Io(e) => FormatError::Io(e),
        lsa::Error::Corrupt(what) => FormatError::Corrupt(what),
    }
}
