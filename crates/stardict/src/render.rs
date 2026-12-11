//! An article's fields as HTML, each by its content type.

use crate::entry::{Content, Field};
use crate::markup::{escape, join_lines};
use crate::media::{self, Place};
use crate::pango;

/// The stylesheet for rendered articles, which callers put before each.
pub const STYLESHEET: &str = include_str!("stardict.css");

/// `fields`, of the article at `place`, as HTML, one after another.
/// Inline data is served by a path naming its article and field.
pub(crate) fn article(fields: &[Field], place: Place) -> String {
    let html = |(n, field): (usize, &Field)| media::inline(place, n, field).unwrap_or_else(|| self::field(field));
    fields.iter().enumerate().map(html).collect()
}

/// One field as HTML, by its content type.
fn field(field: &Field) -> String {
    match field.content {
        Content::Text => text(field.data),
        Content::Html => String::from_utf8_lossy(field.data).into_owned(),
        Content::Pango => {
            format!("<div class=\"stardict-pango\">{}</div>", pango::to_html(&String::from_utf8_lossy(field.data)))
        }
        Content::ResourceList => media::resource_list(field.data),
        Content::Xdxf => crate::xdxf::render(field.data),
        // Inline data is rendered by `article`, which knows its place.
        Content::Sound => unsupported(b'W'),
        Content::Picture => unsupported(b'P'),
        Content::Other(kind) => unsupported(kind),
    }
}

/// Plain text, escaped, its line breaks (LF, CRLF or CR) kept as `<br>`.
fn text(data: &[u8]) -> String {
    let text = String::from_utf8_lossy(data);
    format!("<div class=\"stardict-text\">{}</div>", join_lines(&text, escape))
}

/// A note in place of a field whose content type isn't rendered, naming
/// the type: what it holds if known, and its character (or its byte's
/// value, for one that isn't a visible ASCII character).
fn unsupported(kind: u8) -> String {
    let label = if kind.is_ascii_graphic() { escape(&char::from(kind).to_string()) } else { format!("0x{kind:02X}") };
    let name = match kind {
        b'k' => format!(": KingSoft PowerWord ({label})"),
        b'w' => format!(": MediaWiki ({label})"),
        b'n' => format!(": WordNet ({label})"),
        _ => format!(" ({label})"),
    };
    format!("<div class=\"stardict-unsupported\">Unsupported content type{name}</div>")
}
