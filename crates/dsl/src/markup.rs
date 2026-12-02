//! DSL card markup to HTML.
//!
//! Text is always escaped, so nothing in a dictionary ever reaches the page
//! as markup of its own. Tags are tolerated the way Lingvo authors write
//! them: a close tag that doesn't match the innermost open one closes back
//! to its match and reopens the tags in between, a close tag with no match
//! is dropped, and an unknown tag is dropped with its text kept.

/// Renders a card body (its indented lines, as in the file) as HTML.
///
/// Every line becomes one block of its own; a tag left open at the end of
/// a line is closed there. `{{comments}}` are removed.
pub fn body_to_html(body: &str) -> String {
    body_to_html_with(body, &|_| None)
}

/// [`body_to_html`], with `[p]` labels getting a tooltip from
/// `abbreviation`, which gives the meaning of a label's text if it has one.
pub fn body_to_html_with(body: &str, abbreviation: &dyn Fn(&str) -> Option<String>) -> String {
    let mut html = String::new();
    for line in strip_comments(body).lines() {
        Line { html: &mut html, open: Vec::new(), abbreviation }.render(line.trim());
    }
    html
}

/// `body` without its `{{comments}}`, which may span lines. An unclosed
/// `{{` and an escaped `\{` are text.
pub(crate) fn strip_comments(body: &str) -> String {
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

/// A tag that is open: its DSL name, and the HTML that opens and closes it.
struct Open {
    name: String,
    start: String,
    end: &'static str,
}

/// One line being rendered.
struct Line<'a> {
    html: &'a mut String,
    open: Vec<Open>,
    abbreviation: &'a dyn Fn(&str) -> Option<String>,
}

impl Line<'_> {
    fn render(mut self, line: &str) {
        let (level, mut rest) = margin(line);
        match level {
            Some(level) => self.html.push_str(&format!(r#"<div class="dsl-m{level}">"#)),
            None => self.html.push_str(r#"<div class="dsl-line">"#),
        }
        while let Some(ch) = rest.chars().next() {
            rest = match ch {
                '\\' => {
                    let (escaped, after) = escaped(rest);
                    push_escaped(self.html, escaped);
                    after
                }
                '<' if rest.starts_with("<<") => match rest[2..].find(">>") {
                    Some(end) => {
                        self.reference(&rest[2..2 + end]);
                        &rest[2 + end + 2..]
                    }
                    None => {
                        self.html.push_str("&lt;&lt;");
                        &rest[2..]
                    }
                },
                '[' => match rest.find(']') {
                    Some(end) => self.tag(&rest[1..end], &rest[end + 1..]),
                    None => {
                        self.html.push('[');
                        &rest[1..]
                    }
                },
                _ => {
                    push_escaped(self.html, ch);
                    &rest[ch.len_utf8()..]
                }
            };
        }
        while let Some(open) = self.open.pop() {
            self.html.push_str(open.end);
        }
        self.html.push_str("</div>");
    }

    /// Handles one tag, `inner` being what stands between its brackets, and
    /// returns the rest of the line after what it consumed.
    fn tag<'s>(&mut self, inner: &str, after: &'s str) -> &'s str {
        if let Some(name) = inner.strip_prefix('/') {
            self.close(name.trim());
            return after;
        }
        let (name, args) = inner.split_once(char::is_whitespace).unwrap_or((inner, ""));
        match name {
            // Their content is a target, not text to style.
            "ref" | "s" => {
                let close = format!("[/{name}]");
                let (content, rest) = match after.find(&close) {
                    Some(end) => (&after[..end], &after[end + close.len()..]),
                    None => (after, ""),
                };
                let target = plain_text(content);
                if name == "ref" {
                    self.reference_to(&target);
                } else {
                    self.media(&target);
                }
                rest
            }
            "p" => {
                let label = after.find("[/p]").map(|end| plain_text(&after[..end]));
                let start = match label.and_then(|label| (self.abbreviation)(label.trim())) {
                    Some(meaning) => format!(r#"<span class="dsl-p" title="{}">"#, escape(&meaning)),
                    None => r#"<span class="dsl-p">"#.to_owned(),
                };
                self.push_open(name, start, "</span>");
                after
            }
            _ => {
                if let Some((start, end)) = element(name, args) {
                    self.push_open(name, start, end);
                }
                after
            }
        }
    }

    fn push_open(&mut self, name: &str, start: String, end: &'static str) {
        self.html.push_str(&start);
        self.open.push(Open { name: name.to_owned(), start, end });
    }

    /// Closes tag `name`: back to the innermost one open by that name,
    /// reopening those opened inside it. Nothing if none is open.
    fn close(&mut self, name: &str) {
        let Some(at) = self.open.iter().rposition(|open| open.name == name) else {
            return;
        };
        let inside = self.open.split_off(at + 1);
        for open in inside.iter().rev() {
            self.html.push_str(open.end);
        }
        self.html.push_str(self.open.pop().unwrap().end);
        for open in inside {
            self.html.push_str(&open.start);
            self.open.push(open);
        }
    }

    /// A `<<…>>` reference, `inner` as written.
    fn reference(&mut self, inner: &str) {
        self.reference_to(&plain_text(inner));
    }

    fn reference_to(&mut self, word: &str) {
        let word = word.trim();
        self.html.push_str(r#"<a class="dsl-ref" href="entry://"#);
        push_url(self.html, word, false);
        self.html.push_str(r#"">"#);
        push_text(self.html, word);
        self.html.push_str("</a>");
    }

    /// An `[s]` reference to a sound, picture or other media file.
    fn media(&mut self, file: &str) {
        let file = file.trim();
        let extension = file.rsplit_once('.').map(|(_, ext)| ext.to_ascii_lowercase()).unwrap_or_default();
        match extension.as_str() {
            "wav" | "mp3" | "ogg" | "oga" | "spx" | "opus" | "flac" | "m4a" | "aac" | "wma" => {
                self.html.push_str(r#"<a class="dsl-sound" href="sound://"#);
                push_url(self.html, file, true);
                self.html.push_str(r#"" title=""#);
                push_text(self.html, file);
                self.html.push_str(r#"">🔊</a>"#);
            }
            "bmp" | "jpg" | "jpeg" | "png" | "gif" | "svg" | "webp" | "ico" | "tif" | "tiff" => {
                self.html.push_str(r#"<img class="dsl-picture" src=""#);
                push_url(self.html, file, true);
                self.html.push_str(r#"" alt="">"#);
            }
            _ => {
                self.html.push_str(r#"<span class="dsl-media">"#);
                push_text(self.html, file);
                self.html.push_str("</span>");
            }
        }
    }
}

/// The HTML that opens and closes the DSL tag `name` with arguments `args`,
/// or `None` for tags that are dropped.
fn element(name: &str, args: &str) -> Option<(String, &'static str)> {
    let span = |class: &str| Some((format!(r#"<span class="{class}">"#), "</span>"));
    match name {
        "b" | "i" | "u" | "sup" | "sub" => Some((format!("<{name}>"), closing(name))),
        "c" => match colour(args) {
            Some(colour) => Some((format!(r#"<span style="color:{colour}">"#), "</span>")),
            None => span("dsl-c"),
        },
        "lang" => Some((
            match language(args) {
                Some(code) => format!(r#"<span lang="{code}">"#),
                None => "<span>".to_owned(),
            },
            "</span>",
        )),
        "trn" => span("dsl-trn"),
        "ex" => span("dsl-ex"),
        "com" => span("dsl-com"),
        "t" => span("dsl-t"),
        "*" => span("dsl-secondary"),
        "'" => span("dsl-stress"),
        "url" => span("dsl-url"),
        _ => None,
    }
}

fn closing(name: &str) -> &'static str {
    match name {
        "b" => "</b>",
        "i" => "</i>",
        "u" => "</u>",
        "sup" => "</sup>",
        _ => "</sub>",
    }
}

/// The colour `[c …]` names, if it is a plain colour name or hex value.
/// Without one, the `dsl-c` class gives Lingvo's dark green.
fn colour(args: &str) -> Option<&str> {
    let name = args.trim();
    let hex = name.strip_prefix('#').is_some_and(|hex| {
        matches!(hex.len(), 3 | 4 | 6 | 8) && hex.chars().all(|ch| ch.is_ascii_hexdigit())
    });
    let word = !name.is_empty() && name.len() <= 32 && name.chars().all(|ch| ch.is_ascii_alphabetic());
    (hex || word).then_some(name)
}

/// The BCP 47 code for `[lang id=N]` (a Windows language id) or
/// `[lang name="…"]` (an English language name).
fn language(args: &str) -> Option<&'static str> {
    let (key, value) = args.trim().split_once('=')?;
    let value = value.trim().trim_matches('"');
    match key.trim() {
        "id" => language_by_id(value.parse().ok()?),
        "name" => language_by_name(value),
        _ => None,
    }
}

/// By the primary language of a Windows language id (LCID).
fn language_by_id(id: u32) -> Option<&'static str> {
    if id < 0x400 {
        return None;
    }
    Some(match id & 0x3FF {
        0x01 => "ar",
        0x02 => "bg",
        0x03 => "ca",
        0x04 => "zh",
        0x05 => "cs",
        0x06 => "da",
        0x07 => "de",
        0x08 => "el",
        0x09 => "en",
        0x0A => "es",
        0x0B => "fi",
        0x0C => "fr",
        0x0D => "he",
        0x0E => "hu",
        0x0F => "is",
        0x10 => "it",
        0x11 => "ja",
        0x12 => "ko",
        0x13 => "nl",
        0x14 => "no",
        0x15 => "pl",
        0x16 => "pt",
        0x18 => "ro",
        0x19 => "ru",
        0x1A => "hr",
        0x1B => "sk",
        0x1C => "sq",
        0x1D => "sv",
        0x1E => "th",
        0x1F => "tr",
        0x22 => "uk",
        0x23 => "be",
        0x24 => "sl",
        0x25 => "et",
        0x26 => "lv",
        0x27 => "lt",
        0x29 => "fa",
        0x2A => "vi",
        0x2B => "hy",
        0x2C => "az",
        0x2D => "eu",
        0x37 => "ka",
        0x3F => "kk",
        0x40 => "ky",
        0x43 => "uz",
        0x44 => "tt",
        0x50 => "mn",
        _ => return None,
    })
}

fn language_by_name(name: &str) -> Option<&'static str> {
    const NAMES: &[(&str, &str)] = &[
        ("arabic", "ar"),
        ("belarusian", "be"),
        ("bulgarian", "bg"),
        ("catalan", "ca"),
        ("chinese", "zh"),
        ("czech", "cs"),
        ("danish", "da"),
        ("dutch", "nl"),
        ("english", "en"),
        ("estonian", "et"),
        ("finnish", "fi"),
        ("french", "fr"),
        ("german", "de"),
        ("greek", "el"),
        ("hebrew", "he"),
        ("hungarian", "hu"),
        ("italian", "it"),
        ("japanese", "ja"),
        ("kazakh", "kk"),
        ("korean", "ko"),
        ("latin", "la"),
        ("latvian", "lv"),
        ("lithuanian", "lt"),
        ("norwegian", "no"),
        ("polish", "pl"),
        ("portuguese", "pt"),
        ("romanian", "ro"),
        ("russian", "ru"),
        ("serbian", "sr"),
        ("slovak", "sk"),
        ("slovenian", "sl"),
        ("spanish", "es"),
        ("swedish", "sv"),
        ("tatar", "tt"),
        ("turkish", "tr"),
        ("ukrainian", "uk"),
    ];
    let name = name.to_ascii_lowercase();
    NAMES.iter().find(|(known, _)| name.starts_with(known)).map(|(_, code)| *code)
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
        (Some(digit @ '0'..='9'), Some(']')) => (digit.to_digit(10), &rest[2..]),
        _ => (None, line),
    }
}

/// The character a `\` at the start of `text` escapes, and the text after it.
fn escaped(text: &str) -> (char, &str) {
    let rest = &text[1..];
    match rest.chars().next() {
        Some(ch) => (ch, &rest[ch.len_utf8()..]),
        None => ('\\', rest),
    }
}

/// Markup as plain text: tags dropped, escapes resolved.
pub(crate) fn plain_text(markup: &str) -> String {
    let mut text = String::new();
    let mut rest = markup;
    while let Some(ch) = rest.chars().next() {
        rest = match ch {
            '\\' => {
                let (escaped, after) = escaped(rest);
                text.push(escaped);
                after
            }
            '[' => match rest.find(']') {
                Some(end) => &rest[end + 1..],
                None => {
                    text.push('[');
                    &rest[1..]
                }
            },
            _ => {
                text.push(ch);
                &rest[ch.len_utf8()..]
            }
        };
    }
    text
}

/// Appends `text` to a URL, percent-encoding all but unreserved characters
/// (and `/` in a path).
fn push_url(html: &mut String, text: &str, path: bool) {
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => html.push(byte as char),
            b'/' if path => html.push('/'),
            _ => html.push_str(&format!("%{byte:02X}")),
        }
    }
}

fn escape(text: &str) -> String {
    let mut html = String::new();
    push_text(&mut html, text);
    html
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
