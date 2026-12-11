//! An article's fields as HTML, each by its content type.

use crate::entry::Field;
use crate::media::{self, Place};
use crate::pango;

/// The stylesheet for rendered articles, which callers put before each.
pub const STYLESHEET: &str = include_str!("stardict.css");

/// `fields`, of the article at `place`, as HTML, one after another.
pub(crate) fn article(fields: &[Field], place: Place) -> String {
    let html = |(n, field): (usize, &Field)| match field.kind {
        // Inline data is served by a path naming its article and field.
        b'W' | b'P' => media::inline(place, n, field.kind, field.data),
        _ => self::field(field),
    };
    fields.iter().enumerate().map(html).collect()
}

/// One field as HTML, by its content type.
fn field(field: &Field) -> String {
    match field.kind {
        b'm' | b'l' | b't' | b'y' => text(field.data),
        b'h' => String::from_utf8_lossy(field.data).into_owned(),
        b'g' => format!("<div class=\"stardict-pango\">{}</div>", pango::to_html(&String::from_utf8_lossy(field.data))),
        b'r' => media::resource_list(field.data),
        b'x' => crate::xdxf::render(field.data),
        _ => unsupported(field.kind),
    }
}

/// Plain text, escaped, its line breaks (LF, CRLF or CR) kept as `<br>`.
fn text(data: &[u8]) -> String {
    let text = String::from_utf8_lossy(data);
    let lines: Vec<String> = text.split("\r\n").flat_map(|l| l.split(['\r', '\n'])).map(escape).collect();
    format!("<div class=\"stardict-text\">{}</div>", lines.join("<br>"))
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

/// `text` escaped for HTML text and attribute values.
pub(crate) fn escape(text: &str) -> String {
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
