//! DSL card markup to HTML.

/// Renders a card body (its indented lines, as in the file) as HTML.
///
/// Every line becomes one block of its own; a tag left open at the end of
/// a line is closed there. Text is always escaped, so no HTML in the
/// dictionary ever reaches the page as markup.
pub fn body_to_html(body: &str) -> String {
    let mut html = String::new();
    for line in strip_comments(body).lines() {
        render_line(&mut html, line.trim());
    }
    html
}

/// `body` without its `{{comments}}`, which may span lines. An unclosed
/// `{{` and an escaped `\{` are text.
fn strip_comments(body: &str) -> String {
    let mut out = String::with_capacity(body.len());
    let mut rest = body;
    while let Some(at) = find_unescaped(rest, "{{") {
        match rest[at + 2..].find("}}") {
            Some(end) => {
                out.push_str(&rest[..at]);
                rest = &rest[at + 2 + end + 2..];
            }
            None => break,
        }
    }
    out.push_str(rest);
    out
}

/// Where `pattern` first starts in `text` other than right after a `\`.
fn find_unescaped(text: &str, pattern: &str) -> Option<usize> {
    let mut i = 0;
    while i < text.len() {
        if text[i..].starts_with('\\') {
            i += 1 + text[i + 1..].chars().next().map_or(0, char::len_utf8);
        } else if text[i..].starts_with(pattern) {
            return Some(i);
        } else {
            i += text[i..].chars().next().map_or(1, char::len_utf8);
        }
    }
    None
}

fn render_line(html: &mut String, line: &str) {
    let (level, mut rest) = margin(line);
    match level {
        Some(level) => html.push_str(&format!(r#"<div class="dsl-m{level}">"#)),
        None => html.push_str(r#"<div class="dsl-line">"#),
    }
    let mut open: Vec<&str> = Vec::new();
    while let Some(ch) = rest.chars().next() {
        match ch {
            '\\' => {
                rest = &rest[1..];
                let escaped = rest.chars().next().unwrap_or('\\');
                push_escaped(html, escaped);
                rest = &rest[escaped.len_utf8().min(rest.len())..];
            }
            '[' => match rest.find(']') {
                Some(end) => {
                    tag(html, &mut open, &rest[1..end]);
                    rest = &rest[end + 1..];
                }
                None => {
                    push_escaped(html, '[');
                    rest = &rest[1..];
                }
            },
            _ => {
                push_escaped(html, ch);
                rest = &rest[ch.len_utf8()..];
            }
        }
    }
    while let Some(name) = open.pop() {
        close(html, name);
    }
    html.push_str("</div>");
}

/// The indentation level (0 to 9) a line's leading `[m]` or `[m1]`…`[m9]`
/// sets, and the rest of the line. Its `[/m]` is left to be dropped as a
/// stray close.
fn margin(line: &str) -> (Option<u32>, &str) {
    let Some(rest) = line.strip_prefix("[m") else {
        return (None, line);
    };
    if let Some(rest) = rest.strip_prefix(']') {
        return (Some(0), rest);
    }
    let mut chars = rest.chars();
    match (chars.next(), chars.next()) {
        (Some(digit @ '1'..='9'), Some(']')) => (digit.to_digit(10), &rest[2..]),
        _ => (None, line),
    }
}

/// Handles one tag, `inner` being what stands between its brackets.
/// Unknown tags are dropped, keeping the text around them.
fn tag<'a>(html: &mut String, open: &mut Vec<&'a str>, inner: &'a str) {
    if let Some(name) = inner.strip_prefix('/') {
        if open.last() == Some(&name.trim()) {
            close(html, open.pop().unwrap());
        }
        return;
    }
    let name = inner.split_whitespace().next().unwrap_or("");
    if let Some(element) = element(name) {
        html.push('<');
        html.push_str(element);
        html.push('>');
        open.push(name);
    }
}

fn close(html: &mut String, name: &str) {
    if let Some(element) = element(name) {
        html.push_str("</");
        html.push_str(element);
        html.push('>');
    }
}

/// The HTML element a DSL tag becomes.
fn element(name: &str) -> Option<&'static str> {
    match name {
        "b" => Some("b"),
        "i" => Some("i"),
        _ => None,
    }
}

/// Appends `text`, HTML-escaped.
pub(crate) fn push_text(html: &mut String, text: &str) {
    for ch in text.chars() {
        push_escaped(html, ch);
    }
}

fn push_escaped(html: &mut String, ch: char) {
    match ch {
        '&' => html.push_str("&amp;"),
        '<' => html.push_str("&lt;"),
        '>' => html.push_str("&gt;"),
        '"' => html.push_str("&quot;"),
        '\'' => html.push_str("&#39;"),
        _ => html.push(ch),
    }
}
