//! The rewriting pass over a Kindle article's HTML (docs/spec-v2.md,
//! "Kindle dictionaries", "Rendering").
//!
//! [`clean`] walks the article's tags in one pass, keeping the text as it
//! is. [`rewrite`] decides each start tag's fate ([`Action`]): keep it
//! (possibly with its attributes changed), unwrap it (drop the tag, keep its
//! content) or drop it with its content. An end tag follows its start tag's
//! fate, through a stack of open elements, so an element may be unwrapped
//! for its attributes alone (an `<a>` whose link leads nowhere) without its
//! `</a>` closing another. Formatting elements left open at the end are
//! closed, so they don't run on into the next entry.
//!
//! Rewriting `<img recindex>` and `<a filepos>` plugs in here: an arm of
//! [`rewrite`] for the element, with whatever it needs passed to [`clean`].
//! Images need the file extension of the record an index names
//! ([`ImageExtension`]). A `filepos` link becomes an `entry://` link to the
//! headword [`clean`]'s caller names for its position, or plain text if it
//! names none.

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};

/// Elements unwrapped: the tag goes, the content stays. Every `mbp:` element
/// too (`<mbp:pagebreak/>` is empty, so it simply goes).
const UNWRAPPED: &[&str] = &["vr", "tts", "frontmatterhead", "defanghtml", "html", "body"];

/// Elements dropped with their content, whatever "Allow scripts" says:
/// scripts, forms and their controls, the Mobipocket search guide, the
/// document head, and anything that would embed another document or
/// redirect this one.
const DROPPED: &[&str] = &[
    "script", "form", "input", "button", "select", "textarea", "guide", "head", "iframe", "frame", "frameset",
    "object", "embed", "applet", "meta", "base",
];

/// Elements whose content is raw text, so their end is found by name alone.
const RAW_TEXT: &[&str] = &["script", "style", "textarea"];

/// Elements that never have content or an end tag.
const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr",
];

/// Formatting elements: left open, the HTML parser would carry them on into
/// what follows the entry.
const FORMATTING: &[&str] =
    &["a", "b", "big", "code", "em", "font", "i", "nobr", "s", "small", "strike", "strong", "tt", "u"];

/// Block elements whose Kindle `width` and `height` become CSS. Tables,
/// their cells, images and rules keep theirs as HTML attributes.
const BLOCKS: &[&str] = &[
    "p", "div", "blockquote", "center", "h1", "h2", "h3", "h4", "h5", "h6", "ul", "ol", "li", "dl", "dt", "dd",
    "pre", "address",
];

/// The image attributes naming a record, highest resolution first.
const IMAGE_INDEXES: &[&str] = &["hirecindex", "recindex", "lorecindex"];

/// The file extension of the image record `recindex` names, or `None` if
/// it names none.
pub(super) type ImageExtension<'a> = dyn FnMut(u32) -> Option<&'static str> + 'a;

/// What becomes of an element.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Action {
    /// The tag stays, with its attributes as [`rewrite`] left them.
    Keep,
    /// The tag goes, its content stays.
    Unwrap,
    /// The tag goes with its content.
    Drop,
}

/// A start tag.
struct Tag<'a> {
    /// Lower case.
    name: String,
    attributes: Vec<Attribute>,
    self_closing: bool,
    /// The tag as written, given back when nothing changed.
    source: &'a str,
    changed: bool,
}

struct Attribute {
    /// Lower case.
    name: String,
    /// As written, entities and all; `None` for a bare attribute.
    value: Option<String>,
}

impl Tag<'_> {
    /// The value of attribute `name`, if the tag has it with a value.
    fn get(&self, name: &str) -> Option<&str> {
        self.attributes.iter().find(|a| a.name == name)?.value.as_deref()
    }

    /// Sets attribute `name` to `value`, replacing any it had, after the
    /// others.
    fn set(&mut self, name: &str, value: String) {
        self.take(name);
        self.attributes.push(Attribute { name: name.to_owned(), value: Some(value) });
        self.changed = true;
    }

    fn retain(&mut self, mut keep: impl FnMut(&Attribute) -> bool) {
        let before = self.attributes.len();
        self.attributes.retain(|a| keep(a));
        self.changed |= self.attributes.len() != before;
    }

    /// Removes `name` and returns its value.
    fn take(&mut self, name: &str) -> Option<Option<String>> {
        let at = self.attributes.iter().position(|a| a.name == name)?;
        self.changed = true;
        Some(self.attributes.remove(at).value)
    }

    /// Puts `declarations` before the tag's own style, which wins.
    fn prepend_style(&mut self, declarations: &[String]) {
        if declarations.is_empty() {
            return;
        }
        let mut style = declarations.join("; ");
        if let Some(Some(own)) = self.take("style") {
            style.push_str("; ");
            style.push_str(&own);
        }
        self.attributes.push(Attribute { name: "style".to_owned(), value: Some(style) });
        self.changed = true;
    }

    fn write(&self, out: &mut String) {
        if !self.changed {
            out.push_str(self.source);
            return;
        }
        out.push('<');
        out.push_str(&self.name);
        for attribute in &self.attributes {
            out.push(' ');
            out.push_str(&attribute.name);
            if let Some(value) = &attribute.value {
                out.push_str("=\"");
                out.push_str(&value.replace('"', "&quot;"));
                out.push('"');
            }
        }
        if self.self_closing {
            out.push('/');
        }
        out.push('>');
    }
}

/// `html` cleaned up for display, its images pointed at their records'
/// resources through `image`. `link` names the headword a `filepos` link
/// to a text position opens, or `None` if the link leads nowhere useful.
pub(super) fn clean(html: &str, image: &mut ImageExtension, link: &dyn Fn(u64) -> Option<String>) -> String {
    let mut out = String::with_capacity(html.len());
    // The open elements: name, and whether the start tag was written.
    let mut open: Vec<(String, bool)> = Vec::new();
    let mut rest = html;
    while let Some(lt) = rest.find('<') {
        out.push_str(&rest[..lt]);
        let markup = &rest[lt..];
        let Some((token, after)) = next_token(markup) else {
            // A `<` that starts no tag is text.
            out.push('<');
            rest = &markup[1..];
            continue;
        };
        rest = after;
        match token {
            Token::Other(text) => out.push_str(text),
            Token::End(name) => {
                if let Some(at) = open.iter().rposition(|(n, _)| *n == name) {
                    let (_, written) = open.remove(at);
                    if written {
                        out.push_str(&markup[..markup.len() - after.len()]);
                    }
                } else if fate(&name) == Action::Keep {
                    out.push_str(&markup[..markup.len() - after.len()]);
                }
            }
            Token::Start(mut tag) => {
                let action = rewrite(&mut tag, image, link);
                let has_content = !tag.self_closing && !VOID.contains(&tag.name.as_str());
                match action {
                    Action::Drop if has_content => match skip_element(&tag.name, rest) {
                        Some(after) => rest = after,
                        // An unclosed script runs to the end; anything
                        // else unclosed only loses its tag.
                        None if RAW_TEXT.contains(&tag.name.as_str()) => rest = "",
                        None => {}
                    },
                    Action::Drop => {}
                    Action::Keep | Action::Unwrap => {
                        let written = action == Action::Keep;
                        if written {
                            tag.write(&mut out);
                        }
                        if has_content {
                            open.push((tag.name, written));
                        }
                    }
                }
            }
        }
    }
    out.push_str(rest);
    for (name, written) in open.iter().rev() {
        if *written && FORMATTING.contains(&name.as_str()) {
            out.push_str("</");
            out.push_str(name);
            out.push('>');
        }
    }
    out
}

/// What becomes of an element by its name alone: what a stray end tag
/// follows.
fn fate(name: &str) -> Action {
    if DROPPED.contains(&name) {
        Action::Drop
    } else if name.starts_with("mbp:") || UNWRAPPED.contains(&name) {
        Action::Unwrap
    } else {
        Action::Keep
    }
}

/// Decides a start tag's fate and rewrites its attributes.
fn rewrite(tag: &mut Tag, image: &mut ImageExtension, link: &dyn Fn(u64) -> Option<String>) -> Action {
    let action = fate(&tag.name);
    if action != Action::Keep {
        return action;
    }
    tag.retain(|a| !a.name.starts_with("on") && !a.value.as_deref().is_some_and(is_script_url));
    if tag.name == "a" && tag.attributes.iter().any(|a| a.name == "filepos") {
        // A link leading nowhere useful becomes plain text.
        let headword = tag.get("filepos").and_then(|v| v.trim().parse().ok()).and_then(link);
        tag.take("filepos");
        let Some(headword) = headword else { return Action::Unwrap };
        tag.set("href", format!("entry://{}", url_encoded(&headword)));
    }
    if BLOCKS.contains(&tag.name.as_str()) {
        let declarations = spacing(tag);
        tag.prepend_style(&declarations);
    }
    if tag.name == "img" && IMAGE_INDEXES.iter().any(|&name| tag.get(name).is_some()) {
        return image_source(tag, image);
    }
    action
}

/// Points an `<img>` naming image records at the resource of the highest
/// resolution that is an image (`img/<n>.<ext>`), in place of its own
/// `src`; with none, the image goes.
fn image_source(tag: &mut Tag, image: &mut ImageExtension) -> Action {
    let source = IMAGE_INDEXES.iter().find_map(|&name| {
        let n: u32 = tag.get(name)?.trim().parse().ok()?;
        Some(format!("img/{n}.{}", image(n)?))
    });
    for name in IMAGE_INDEXES {
        tag.take(name);
    }
    match source {
        Some(source) => {
            tag.set("src", source);
            Action::Keep
        }
        None => Action::Drop,
    }
}

/// Kindle's `height` and `width` on a block element as CSS, in the order
/// written: `height` is the space above it, a `width` of zero or more its
/// left indent, a negative `width` a hanging indent of that size. A number
/// without a unit is in pixels. A value that isn't a plain length is dropped.
fn spacing(tag: &mut Tag) -> Vec<String> {
    let mut declarations = Vec::new();
    let order: Vec<String> = tag
        .attributes
        .iter()
        .filter(|a| a.name == "height" || a.name == "width")
        .map(|a| a.name.clone())
        .collect();
    for name in order {
        let Some(Some(value)) = tag.take(&name) else { continue };
        let Some((negative, length)) = length(&value) else { continue };
        match (name.as_str(), negative) {
            ("height", false) => declarations.push(format!("margin-top: {length}")),
            ("width", false) => declarations.push(format!("margin-left: {length}")),
            ("width", true) => {
                declarations.push(format!("margin-left: {length}"));
                declarations.push(format!("text-indent: -{length}"));
            }
            _ => {}
        }
    }
    declarations
}

/// A CSS length from a Kindle attribute value: whether it is negative, and
/// its size with a unit (pixels if none).
fn length(value: &str) -> Option<(bool, String)> {
    let value = value.trim();
    let (negative, value) = match value.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, value.strip_prefix('+').unwrap_or(value)),
    };
    let number_end = value.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(value.len());
    let (number, unit) = value.split_at(number_end);
    if !number.chars().any(|c| c.is_ascii_digit()) || number.matches('.').count() > 1 {
        return None;
    }
    let unit = unit.to_ascii_lowercase();
    let unit = match unit.as_str() {
        "" => "px",
        "px" | "pt" | "pc" | "em" | "ex" | "rem" | "%" | "in" | "cm" | "mm" => unit.as_str(),
        _ => return None,
    };
    Some((negative, format!("{number}{unit}")))
}

/// What [`url_encoded`] leaves as it is: RFC 3986's unreserved characters.
const UNRESERVED: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'.').remove(b'_').remove(b'~');

/// `text` for a URL, percent-encoding all but unreserved characters.
fn url_encoded(text: &str) -> String {
    utf8_percent_encode(text, UNRESERVED).to_string()
}

/// Whether an attribute value is a `javascript:` URL, as a browser would read
/// it (ignoring leading spaces and controls, and tabs and newlines within).
fn is_script_url(value: &str) -> bool {
    let scheme: String = value
        .trim_start_matches(|c: char| c <= ' ')
        .chars()
        .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
        .take("javascript:".len())
        .collect();
    scheme.eq_ignore_ascii_case("javascript:")
}

enum Token<'a> {
    Start(Tag<'a>),
    /// Lower case.
    End(String),
    /// A comment, doctype or processing instruction, kept as written.
    Other(&'a str),
}

/// The tag at the start of `markup` (which starts with `<`), and what
/// follows it; `None` if `<` starts no tag.
fn next_token(markup: &str) -> Option<(Token<'_>, &str)> {
    let body = &markup[1..];
    if let Some(comment) = body.strip_prefix("!--") {
        let end = comment.find("-->").map_or(markup.len(), |at| 4 + at + 3);
        return Some((Token::Other(&markup[..end]), &markup[end..]));
    }
    if body.starts_with(['!', '?']) {
        let end = markup.find('>').map_or(markup.len(), |at| at + 1);
        return Some((Token::Other(&markup[..end]), &markup[end..]));
    }
    if let Some(name) = body.strip_prefix('/') {
        let name_end = name_end(name);
        if name_end == 0 {
            return None;
        }
        let end = markup.find('>').map_or(markup.len(), |at| at + 1);
        return Some((Token::End(name[..name_end].to_ascii_lowercase()), &markup[end..]));
    }
    let name_end = name_end(body);
    if name_end == 0 {
        return None;
    }
    let name = body[..name_end].to_ascii_lowercase();
    let (attributes, self_closing, end) = attributes(&body[name_end..]);
    let end = 1 + name_end + end;
    let tag = Tag { name, attributes, self_closing, source: &markup[..end], changed: false };
    Some((Token::Start(tag), &markup[end..]))
}

/// The length of the tag name at the start of `s`: a letter, then anything
/// up to a space, `/` or `>`.
fn name_end(s: &str) -> usize {
    if !s.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return 0;
    }
    s.find(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>').unwrap_or(s.len())
}

/// The attributes at the start of `s` (after the tag name), whether the tag
/// ends with `/>`, and the length up to and including its `>`.
fn attributes(s: &str) -> (Vec<Attribute>, bool, usize) {
    let mut attributes = Vec::new();
    let mut at = 0;
    let bytes = s.as_bytes();
    let mut self_closing = false;
    while at < bytes.len() {
        match bytes[at] {
            b'>' => return (attributes, self_closing, at + 1),
            b'/' => {
                self_closing = true;
                at += 1;
                continue;
            }
            c if c.is_ascii_whitespace() => {
                at += 1;
                continue;
            }
            _ => {}
        }
        self_closing = false;
        let name_len = s[at..]
            .find(|c: char| c.is_ascii_whitespace() || matches!(c, '=' | '>' | '/'))
            .unwrap_or(s.len() - at)
            .max(1);
        let name = s[at..at + name_len].to_ascii_lowercase();
        at += name_len;
        let mut after_name = at;
        while after_name < bytes.len() && bytes[after_name].is_ascii_whitespace() {
            after_name += 1;
        }
        let mut value = None;
        if bytes.get(after_name) == Some(&b'=') {
            at = after_name + 1;
            while at < bytes.len() && bytes[at].is_ascii_whitespace() {
                at += 1;
            }
            match bytes.get(at) {
                Some(&quote @ (b'"' | b'\'')) => {
                    let close = s[at + 1..].find(quote as char).map_or(s.len(), |i| at + 1 + i);
                    value = Some(s[at + 1..close].to_owned());
                    at = (close + 1).min(s.len());
                }
                _ => {
                    let end = s[at..].find(|c: char| c.is_ascii_whitespace() || c == '>').map_or(s.len(), |i| at + i);
                    value = Some(s[at..end].to_owned());
                    at = end;
                }
            }
        }
        attributes.push(Attribute { name, value });
    }
    (attributes, self_closing, s.len())
}

/// What follows the end tag closing the `name` element whose content starts
/// `rest`, counting nested elements of the same name; `None` if unclosed.
fn skip_element<'a>(name: &str, rest: &'a str) -> Option<&'a str> {
    if RAW_TEXT.contains(&name) {
        // Raw text ends at the first `</name`, whatever it holds.
        let lower = rest.to_ascii_lowercase();
        let close = lower.find(&format!("</{name}"))?;
        let end = rest[close..].find('>').map_or(rest.len(), |i| close + i + 1);
        return Some(&rest[end..]);
    }
    let mut depth = 0usize;
    let mut at = 0;
    while let Some(lt) = rest[at..].find('<') {
        let markup = &rest[at + lt..];
        let Some((token, after)) = next_token(markup) else {
            at += lt + 1;
            continue;
        };
        match token {
            Token::End(end) if end == name => {
                if depth == 0 {
                    return Some(after);
                }
                depth -= 1;
            }
            Token::Start(tag) if tag.name == name && !tag.self_closing => depth += 1,
            _ => {}
        }
        at = rest.len() - after.len();
    }
    None
}
