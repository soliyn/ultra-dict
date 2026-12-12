//! Pictures and sounds: resource lists (`r`), inline WAV (`W`) and picture
//! (`P`) data, and the resources they name.
//!
//! A resource list names files in the `res` folder beside the `.ifo`, by
//! paths relative to it. Inline data has no name, so its field gets a
//! made-up one, [`INLINE`]`/<offset>-<size>/<field>.<extension>`, which
//! says where the article is and which of its fields holds the data.

use std::fs;
use std::path::Path;

use crate::entry::{Content, Field};
use crate::markup::{escape, url};

/// The first segment of the made-up path of inline data.
const INLINE: &str = "stardict-inline";

/// Where an article is in the `.dict` file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Place {
    pub(crate) offset: u64,
    pub(crate) size: u32,
}

/// What a resource shows as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Picture,
    Sound,
    Video,
}

impl Kind {
    /// The kind of the file `name`, by its extension, in any letter case.
    pub(crate) fn of_file(name: &str) -> Option<Self> {
        let (_, extension) = name.rsplit_once('.')?;
        match extension.to_ascii_lowercase().as_str() {
            "jpg" | "jpeg" | "png" | "bmp" | "gif" | "svg" | "webp" | "ico" | "tif" | "tiff" => Some(Self::Picture),
            "wav" | "mp3" | "ogg" | "oga" | "spx" | "opus" | "flac" | "m4a" | "aac" | "wma" => Some(Self::Sound),
            "avi" | "mpeg" | "mpg" | "mp4" | "webm" => Some(Self::Video),
            _ => None,
        }
    }
}

/// The resource at `path` (relative to the `res` folder, as an article
/// names it) as HTML: a picture, a sound's play link (titled `title`, if
/// given), a video player or, of no `kind`, the path as text.
pub(crate) fn resource(kind: Option<Kind>, path: &str, title: Option<&str>) -> String {
    let url = url(path, true);
    match kind {
        Some(Kind::Picture) => format!(r#"<img class="stardict-picture" src="{url}" alt="">"#),
        Some(Kind::Sound) => {
            let title = title.map(|title| format!(r#" title="{}""#, escape(title))).unwrap_or_default();
            format!(r#"<a class="stardict-sound" href="sound://{url}"{title}>🔊</a>"#)
        }
        Some(Kind::Video) => format!(r#"<video class="stardict-video" src="{url}" controls></video>"#),
        None => format!(r#"<span class="stardict-file">{}</span>"#, escape(path)),
    }
}

/// A resource list (`r`): one item per line, `img:`, `snd:`, `vdo:` or
/// `att:` and a path. Pictures show, sounds get a play link, videos a
/// player; attachments and lines without a known prefix show their path.
pub(crate) fn resource_list(data: &[u8]) -> String {
    let text = String::from_utf8_lossy(data);
    let mut html = String::new();
    for line in text.split(['\n', '\r']).map(str::trim).filter(|line| !line.is_empty()) {
        let item = match line.split_at_checked(4) {
            Some(("img:", path)) => resource(Some(Kind::Picture), path, None),
            Some(("snd:", path)) => resource(Some(Kind::Sound), path, Some(path)),
            Some(("vdo:", path)) => resource(Some(Kind::Video), path, None),
            Some(("att:", path)) => resource(None, path, None),
            _ => resource(None, line, None),
        };
        html.push_str(&format!(r#"<div class="stardict-resource">{item}</div>"#));
    }
    html
}

/// Field number `n` of the article at `place`, if it is inline data (a
/// `W` sound or `P` picture), as a play link or an image of its made-up
/// path.
pub(crate) fn inline(place: Place, n: usize, field: &Field) -> Option<String> {
    let kind = if field.content == Content::Sound { Kind::Sound } else { Kind::Picture };
    let path = inline_path(place, n, inline_extension(field)?);
    let item = resource(Some(kind), &path, None);
    Some(format!(r#"<div class="stardict-resource">{item}</div>"#))
}

fn inline_path(place: Place, n: usize, extension: &str) -> String {
    format!("{INLINE}/{}-{}/{n}.{extension}", place.offset, place.size)
}

/// The extension `field` is served under if it is inline data: `wav` for
/// a sound, a picture's by its first bytes.
fn inline_extension(field: &Field) -> Option<&'static str> {
    let data = field.data;
    Some(match field.content {
        Content::Sound => "wav",
        Content::Picture if data.starts_with(b"\x89PNG") => "png",
        Content::Picture if data.starts_with(&[0xff, 0xd8, 0xff]) => "jpg",
        Content::Picture if data.starts_with(b"GIF8") => "gif",
        Content::Picture if data.starts_with(b"BM") => "bmp",
        Content::Picture if data.len() >= 12 && data.starts_with(b"RIFF") && &data[8..12] == b"WEBP" => "webp",
        Content::Picture => "bin",
        _ => return None,
    })
}

/// What a resource path names: inline data, or a file in the `res` folder.
pub(crate) enum Resource {
    /// Field number `field` of the article at `place`, if it is inline data
    /// served under `extension`.
    Inline { place: Place, field: usize, extension: String },
    /// The file at these segments under the `res` folder.
    File(Vec<String>),
}

/// What `path` (relative, `/` or `\` separated) names, or `None` for a path
/// that could leave the `res` folder.
pub(crate) fn parse(path: &str) -> Option<Resource> {
    let segments: Vec<&str> = path.split(['/', '\\']).filter(|s| !s.is_empty() && *s != ".").collect();
    if segments.is_empty() || segments.iter().any(|s| *s == ".." || s.contains(':')) {
        return None;
    }
    if let [INLINE, place, name] = segments[..]
        && let Some((offset, size)) = place.split_once('-')
        && let (Ok(offset), Ok(size)) = (offset.parse(), size.parse())
        && let Some((field, extension)) = name.split_once('.')
        && let Ok(field) = field.parse()
    {
        return Some(Resource::Inline { place: Place { offset, size }, field, extension: extension.to_owned() });
    }
    Some(Resource::File(segments.into_iter().map(str::to_owned).collect()))
}

/// The data of inline field `n` among `fields`, if it is one and its
/// made-up path has `extension`.
pub(crate) fn inline_data(fields: &[Field], n: usize, extension: &str) -> Option<Vec<u8>> {
    let field = fields.get(n)?;
    (inline_extension(field)? == extension).then(|| field.data.to_vec())
}

/// The file at `segments` under `folder`, if it is really inside it (no
/// link leading out of it).
pub(crate) fn read_file(folder: &Path, segments: &[String]) -> std::io::Result<Option<Vec<u8>>> {
    let file = segments.iter().fold(folder.to_owned(), |path, segment| path.join(segment));
    let inside = match (file.canonicalize(), folder.canonicalize()) {
        (Ok(file), Ok(folder)) => file.starts_with(folder) && file.is_file(),
        _ => false,
    };
    if !inside {
        return Ok(None);
    }
    fs::read(file).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_that_could_leave_the_res_folder_name_nothing() {
        for path in ["", "/", "..", "../x.png", "pic/../../x.png", "C:/x.png", "c:x.png"] {
            assert!(parse(path).is_none(), "{path:?}");
        }
    }

    #[test]
    fn inline_paths_name_an_article_and_a_field_and_others_a_file() {
        let Some(Resource::Inline { place, field, extension }) = parse("stardict-inline/12-930/1.png") else { panic!() };
        assert_eq!((place, field, extension.as_str()), (Place { offset: 12, size: 930 }, 1, "png"));
        let Some(Resource::File(segments)) = parse("\\pic\\.\\apple.png") else { panic!() };
        assert_eq!(segments, ["pic", "apple.png"]);
        // Not a well-formed inline path: a file of that name, if any.
        assert!(matches!(parse("stardict-inline/x-930/1.png"), Some(Resource::File(_))));
    }
}
