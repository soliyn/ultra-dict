//! Pango markup (a `g` field) as HTML.
//!
//! Pango wants well-formed XML; this is lenient instead: an unknown tag is
//! unwrapped, its text kept, tags left open are closed, an end tag closes
//! whatever it encloses, a stray one is ignored, and a `<` or `&` that
//! starts no tag or entity is text. Every `<span>` attribute value is
//! checked before it becomes CSS, and one that doesn't pass is dropped.

use crate::render::escape;

/// `markup` as HTML, its line breaks (LF, CRLF or CR) kept as `<br>`.
pub(crate) fn to_html(markup: &str) -> String {
    let mut html = String::with_capacity(markup.len());
    // The open tags: each Pango name and the HTML element it opened, if any.
    let mut open: Vec<(&str, Option<&'static str>)> = Vec::new();
    let mut rest = markup;
    while let Some(at) = rest.find(['<', '&', '\r', '\n']) {
        html.push_str(&escape(&rest[..at]));
        rest = &rest[at..];
        rest = match rest.as_bytes()[0] {
            b'\r' => {
                html.push_str("<br>");
                rest.strip_prefix("\r\n").unwrap_or(&rest[1..])
            }
            b'\n' => {
                html.push_str("<br>");
                &rest[1..]
            }
            b'&' => match entity(rest) {
                Some((ch, after)) => {
                    html.push_str(&escape(ch.encode_utf8(&mut [0; 4])));
                    after
                }
                None => {
                    html.push_str("&amp;");
                    &rest[1..]
                }
            },
            _ => match tag(rest) {
                Some((tag, after)) => {
                    apply(tag, &mut open, &mut html);
                    after
                }
                None => {
                    html.push_str("&lt;");
                    &rest[1..]
                }
            },
        };
    }
    html.push_str(&escape(rest));
    while let Some((_, element)) = open.pop() {
        close(element, &mut html);
    }
    html
}

/// A tag, as far as it matters here.
enum Tag<'a> {
    Start { name: &'a str, attributes: Vec<(&'a str, String)>, empty: bool },
    End(&'a str),
    /// A comment, processing instruction or declaration.
    Other,
}

/// Writes `tag`'s HTML, keeping `open` up to date.
fn apply<'a>(tag: Tag<'a>, open: &mut Vec<(&'a str, Option<&'static str>)>, html: &mut String) {
    match tag {
        Tag::Start { name, attributes, empty } => {
            if empty {
                return;
            }
            let element = start(name, &attributes, html);
            open.push((name, element));
        }
        Tag::End(name) => {
            if let Some(at) = open.iter().rposition(|&(open_name, _)| open_name == name) {
                for (_, element) in open.drain(at..).rev() {
                    close(element, html);
                }
            }
        }
        Tag::Other => {}
    }
}

/// Writes the HTML start tag for the Pango element `name`, returning the
/// HTML element it opened (none for `<markup>` and unknown tags).
fn start(name: &str, attributes: &[(&str, String)], html: &mut String) -> Option<&'static str> {
    let element = match name {
        "b" => "b",
        "i" => "i",
        "u" => "u",
        "s" => "s",
        "sub" => "sub",
        "sup" => "sup",
        "small" => "small",
        "big" => {
            html.push_str("<span style=\"font-size:larger\">");
            return Some("span");
        }
        "tt" => {
            html.push_str("<span style=\"font-family:monospace\">");
            return Some("span");
        }
        "span" => {
            span(attributes, html);
            return Some("span");
        }
        _ => return None,
    };
    html.push('<');
    html.push_str(element);
    html.push('>');
    Some(element)
}

fn close(element: Option<&str>, html: &mut String) {
    if let Some(element) = element {
        html.push_str("</");
        html.push_str(element);
        html.push('>');
    }
}

/// Writes a `<span>` start tag carrying what `attributes` say that passes
/// the checks.
fn span(attributes: &[(&str, String)], html: &mut String) {
    let mut style: Vec<String> = Vec::new();
    let mut lang = None;
    let mut lines: Vec<&str> = Vec::new();
    let mut line_style = None;
    let mut line_color = None;
    for (name, value) in attributes {
        let value = value.trim();
        match *name {
            "foreground" | "fgcolor" | "color" => style.extend(colour(value).map(|c| format!("color:{c}"))),
            "background" | "bgcolor" => style.extend(colour(value).map(|c| format!("background-color:{c}"))),
            "font_family" | "face" => style.extend(family(value).map(|f| format!("font-family:'{f}'"))),
            "font_size" | "size" => style.extend(size(value).map(|s| format!("font-size:{s}"))),
            "font_style" | "style" => {
                style.extend(one_of(value, &["normal", "oblique", "italic"]).map(|s| format!("font-style:{s}")))
            }
            "font_weight" | "weight" => style.extend(weight(value).map(|w| format!("font-weight:{w}"))),
            "font_variant" | "variant" => style.extend(variant(value).map(|v| format!("font-variant:{v}"))),
            "font_stretch" | "stretch" => style.extend(stretch(value).map(|s| format!("font-stretch:{s}"))),
            "underline" => match value {
                "single" | "low" | "error" => lines.push("underline"),
                "double" => {
                    lines.push("underline");
                    line_style = Some("double");
                }
                _ => {}
            },
            "overline" if value == "single" => lines.push("overline"),
            "strikethrough" if value == "true" => lines.push("line-through"),
            "underline_color" | "overline_color" | "strikethrough_color" => {
                line_color = line_color.or_else(|| colour(value));
            }
            "rise" => style.extend(points(value, true).map(|p| format!("vertical-align:{p}"))),
            "baseline_shift" => match value {
                "superscript" => style.push("vertical-align:super".into()),
                "subscript" => style.push("vertical-align:sub".into()),
                _ => style.extend(points(value, true).map(|p| format!("vertical-align:{p}"))),
            },
            "font_scale" => match value {
                "superscript" => style.push("vertical-align:super;font-size:smaller".into()),
                "subscript" => style.push("vertical-align:sub;font-size:smaller".into()),
                "small-caps" => style.push("font-variant:small-caps".into()),
                _ => {}
            },
            "letter_spacing" => style.extend(points(value, true).map(|p| format!("letter-spacing:{p}"))),
            "text_transform" => style.extend(
                one_of(value, &["none", "lowercase", "uppercase", "capitalize"]).map(|t| format!("text-transform:{t}")),
            ),
            "lang"
                if !value.is_empty() && value.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') =>
            {
                lang = Some(value.replace('_', "-"));
            }
            _ => {}
        }
    }
    if !lines.is_empty() {
        style.push(format!("text-decoration-line:{}", lines.join(" ")));
        style.extend(line_style.map(|s| format!("text-decoration-style:{s}")));
        style.extend(line_color.map(|c| format!("text-decoration-color:{c}")));
    }
    html.push_str("<span");
    if let Some(lang) = lang {
        html.push_str(&format!(" lang=\"{lang}\""));
    }
    if !style.is_empty() {
        html.push_str(&format!(" style=\"{}\"", style.join(";")));
    }
    html.push('>');
}

/// `value` if it is one of `allowed`.
fn one_of<'a>(value: &'a str, allowed: &[&str]) -> Option<&'a str> {
    allowed.contains(&value).then_some(value)
}

/// A colour: a name (letters only), or `#rgb`, `#rrggbb` or `#rrggbbaa`.
fn colour(value: &str) -> Option<&str> {
    let valid = match value.strip_prefix('#') {
        Some(hex) => matches!(hex.len(), 3 | 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit()),
        None => !value.is_empty() && value.bytes().all(|b| b.is_ascii_alphabetic()),
    };
    valid.then_some(value)
}

/// A font family name: letters, digits, spaces, hyphens and underscores.
fn family(value: &str) -> Option<&str> {
    let valid = !value.is_empty()
        && value.chars().all(|c| c.is_alphanumeric() || c == ' ' || c == '-' || c == '_');
    valid.then_some(value)
}

/// A font size: a keyword, Pango units (1024ths of a point), points or a
/// percentage.
fn size(value: &str) -> Option<String> {
    const KEYWORDS: [&str; 9] =
        ["xx-small", "x-small", "small", "medium", "large", "x-large", "xx-large", "smaller", "larger"];
    if KEYWORDS.contains(&value) {
        return Some(value.to_owned());
    }
    if let Some(percent) = value.strip_suffix('%') {
        return number(percent, false).map(|n| format!("{n}%"));
    }
    points(value, false)
}

/// A length in points, from Pango units (1024ths of a point) or `<n>pt`.
fn points(value: &str, signed: bool) -> Option<String> {
    if let Some(points) = value.strip_suffix("pt") {
        return number(points, signed).map(|n| format!("{n}pt"));
    }
    let units: i64 = value.parse().ok().filter(|&n: &i64| signed || n >= 0)?;
    Some(format!("{}pt", units as f64 / 1024.0))
}

/// A decimal number (digits, an optional fraction, a minus sign if
/// `signed`), formatted afresh.
fn number(value: &str, signed: bool) -> Option<f64> {
    let digits = if signed { value.strip_prefix('-').unwrap_or(value) } else { value };
    let valid = !digits.is_empty()
        && !digits.starts_with('.')
        && !digits.ends_with('.')
        && digits.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        && digits.bytes().filter(|&b| b == b'.').count() <= 1;
    if valid { value.parse().ok() } else { None }
}

fn weight(value: &str) -> Option<u16> {
    Some(match value {
        "thin" => 100,
        "ultralight" => 200,
        "light" => 300,
        "semilight" => 350,
        "book" => 380,
        "normal" => 400,
        "medium" => 500,
        "semibold" => 600,
        "bold" => 700,
        "ultrabold" => 800,
        "heavy" => 900,
        "ultraheavy" => 1000,
        _ => value.parse().ok().filter(|n| (1..=1000).contains(n))?,
    })
}

fn variant(value: &str) -> Option<&'static str> {
    Some(match value {
        "normal" => "normal",
        "smallcaps" | "small-caps" | "small_caps" => "small-caps",
        "all-small-caps" | "all_small_caps" => "all-small-caps",
        "petite-caps" | "petite_caps" => "petite-caps",
        "all-petite-caps" | "all_petite_caps" => "all-petite-caps",
        "unicase" => "unicase",
        "title-caps" | "title_caps" => "titling-caps",
        _ => return None,
    })
}

fn stretch(value: &str) -> Option<&'static str> {
    Some(match value {
        "ultracondensed" => "ultra-condensed",
        "extracondensed" => "extra-condensed",
        "condensed" => "condensed",
        "semicondensed" => "semi-condensed",
        "normal" => "normal",
        "semiexpanded" => "semi-expanded",
        "expanded" => "expanded",
        "extraexpanded" => "extra-expanded",
        "ultraexpanded" => "ultra-expanded",
        _ => return None,
    })
}

/// The entity at the start of `text` (which starts with `&`): the
/// character it stands for and what follows it.
fn entity(text: &str) -> Option<(char, &str)> {
    let (end, _) = text.char_indices().take(13).find(|&(_, c)| c == ';')?;
    let name = &text[1..end];
    let ch = match name {
        "lt" => '<',
        "gt" => '>',
        "amp" => '&',
        "quot" => '"',
        "apos" => '\'',
        _ => {
            let code = name.strip_prefix('#')?;
            let code = match code.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => code.parse().ok()?,
            };
            char::from_u32(code).filter(|&c| c != '\0')?
        }
    };
    Some((ch, &text[end + 1..]))
}

/// Decodes the entities in an attribute value, leaving any other `&`.
fn decode(value: &str) -> String {
    let mut decoded = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(at) = rest.find('&') {
        decoded.push_str(&rest[..at]);
        rest = &rest[at..];
        match entity(rest) {
            Some((ch, after)) => {
                decoded.push(ch);
                rest = after;
            }
            None => {
                decoded.push('&');
                rest = &rest[1..];
            }
        }
    }
    decoded.push_str(rest);
    decoded
}

/// The tag at the start of `text` (which starts with `<`) and what follows
/// it, or none if no `>` ends it.
fn tag(text: &str) -> Option<(Tag<'_>, &str)> {
    if let Some(comment) = text.strip_prefix("<!--") {
        let end = comment.find("-->")?;
        return Some((Tag::Other, &comment[end + 3..]));
    }
    let end = tag_end(text)?;
    let (inside, after) = (&text[1..end], &text[end + 1..]);
    if inside.starts_with(['?', '!']) {
        return Some((Tag::Other, after));
    }
    if let Some(name) = inside.strip_prefix('/') {
        return Some((Tag::End(name.trim()), after));
    }
    let (inside, empty) = match inside.strip_suffix('/') {
        Some(inside) => (inside, true),
        None => (inside, false),
    };
    let name_end = inside.find(|c: char| c.is_whitespace()).unwrap_or(inside.len());
    let name = &inside[..name_end];
    if name.is_empty() {
        return None;
    }
    Some((Tag::Start { name, attributes: attributes(&inside[name_end..]), empty }, after))
}

/// Where the `>` ending the tag at the start of `text` is, skipping any
/// inside quoted attribute values.
fn tag_end(text: &str) -> Option<usize> {
    let mut quote = None;
    for (at, ch) in text.char_indices().skip(1) {
        match (quote, ch) {
            (None, '>') => return Some(at),
            (None, '<') => return None,
            (None, '"' | '\'') => quote = Some(ch),
            (Some(q), _) if q == ch => quote = None,
            _ => {}
        }
    }
    None
}

/// The `name="value"` (or single-quoted) attributes in `text`, their
/// values' entities decoded. Anything else is skipped.
fn attributes(text: &str) -> Vec<(&str, String)> {
    let mut attributes = Vec::new();
    let mut rest = text.trim_start();
    while !rest.is_empty() {
        let name_end = rest.find(|c: char| c == '=' || c.is_whitespace()).unwrap_or(rest.len());
        let name = &rest[..name_end];
        let after = rest[name_end..].trim_start();
        let Some(after) = after.strip_prefix('=') else {
            rest = after;
            continue;
        };
        let after = after.trim_start();
        let Some(quote) = after.chars().next().filter(|&c| c == '"' || c == '\'') else {
            rest = after.split_once(char::is_whitespace).map_or("", |(_, r)| r).trim_start();
            continue;
        };
        let value = &after[1..];
        let Some(close) = value.find(quote) else { break };
        attributes.push((name, decode(&value[..close])));
        rest = value[close + 1..].trim_start();
    }
    attributes
}

#[cfg(test)]
mod tests {
    use super::to_html;

    #[test]
    fn convenience_tags_become_their_html_counterparts() {
        assert_eq!(
            to_html("<b>b</b><i>i</i><u>u</u><s>s</s><sub>2</sub><sup>3</sup><small>sm</small>"),
            "<b>b</b><i>i</i><u>u</u><s>s</s><sub>2</sub><sup>3</sup><small>sm</small>"
        );
        assert_eq!(
            to_html("<big>big</big> <tt>mono</tt>"),
            "<span style=\"font-size:larger\">big</span> <span style=\"font-family:monospace\">mono</span>"
        );
    }

    #[test]
    fn the_markup_root_is_dropped() {
        assert_eq!(to_html("<markup><b>x</b></markup>"), "<b>x</b>");
    }

    #[test]
    fn line_breaks_are_kept() {
        assert_eq!(to_html("a\nb\r\nc\rd"), "a<br>b<br>c<br>d");
    }

    #[test]
    fn entities_are_decoded_and_text_escaped_again() {
        assert_eq!(to_html("&lt;&gt;&amp;&quot;&apos;&#169;&#xA9;"), "&lt;&gt;&amp;&quot;&#39;©©");
        assert_eq!(to_html("a < b & c &bogus; &#xD800;"), "a &lt; b &amp; c &amp;bogus; &amp;#xD800;");
        assert_eq!(to_html("&ыыыыыы;"), "&amp;ыыыыыы;");
    }

    #[test]
    fn span_attributes_become_css() {
        assert_eq!(
            to_html(
                "<span foreground=\"#f00\" background='navy' weight=\"bold\" style=\"italic\" size=\"x-large\">x</span>"
            ),
            "<span style=\"color:#f00;background-color:navy;font-weight:700;font-style:italic;font-size:x-large\">x</span>"
        );
        assert_eq!(
            to_html("<span face=\"Times New Roman\" variant=\"smallcaps\" stretch=\"condensed\">x</span>"),
            "<span style=\"font-family:'Times New Roman';font-variant:small-caps;font-stretch:condensed\">x</span>"
        );
    }

    #[test]
    fn aliases_name_the_same_attributes() {
        assert_eq!(
            to_html("<span fgcolor=\"#123456\" bgcolor=\"#abcdef80\" font_weight=\"300\" font_family=\"Serif\">x</span>"),
            "<span style=\"color:#123456;background-color:#abcdef80;font-weight:300;font-family:'Serif'\">x</span>"
        );
    }

    #[test]
    fn sizes_in_pango_units_points_and_percent() {
        assert_eq!(to_html("<span size=\"12288\">x</span>"), "<span style=\"font-size:12pt\">x</span>");
        assert_eq!(to_html("<span font_size=\"12.5pt\">x</span>"), "<span style=\"font-size:12.5pt\">x</span>");
        assert_eq!(to_html("<span size=\"150%\">x</span>"), "<span style=\"font-size:150%\">x</span>");
        assert_eq!(to_html("<span size=\"smaller\">x</span>"), "<span style=\"font-size:smaller\">x</span>");
    }

    #[test]
    fn decorations_combine() {
        assert_eq!(
            to_html("<span underline=\"double\" strikethrough=\"true\" underline_color=\"blue\">x</span>"),
            "<span style=\"text-decoration-line:underline line-through;text-decoration-style:double;text-decoration-color:blue\">x</span>"
        );
        assert_eq!(to_html("<span underline=\"none\" overline=\"single\">x</span>"), "<span style=\"text-decoration-line:overline\">x</span>");
    }

    #[test]
    fn raised_and_scaled_text() {
        assert_eq!(to_html("<span rise=\"-2048\">x</span>"), "<span style=\"vertical-align:-2pt\">x</span>");
        assert_eq!(
            to_html("<span font_scale=\"superscript\">x</span>"),
            "<span style=\"vertical-align:super;font-size:smaller\">x</span>"
        );
        assert_eq!(to_html("<span baseline_shift=\"subscript\">x</span>"), "<span style=\"vertical-align:sub\">x</span>");
        assert_eq!(to_html("<span letter_spacing=\"512\">x</span>"), "<span style=\"letter-spacing:0.5pt\">x</span>");
        assert_eq!(to_html("<span text_transform=\"uppercase\">x</span>"), "<span style=\"text-transform:uppercase\">x</span>");
    }

    #[test]
    fn the_language_becomes_a_lang_attribute() {
        assert_eq!(
            to_html("<span lang=\"ru-RU\" weight=\"heavy\">x</span>"),
            "<span lang=\"ru-RU\" style=\"font-weight:900\">x</span>"
        );
        assert_eq!(to_html("<span lang=\"ru x\">x</span>"), "<span>x</span>");
    }

    #[test]
    fn invalid_values_and_unknown_attributes_are_dropped() {
        assert_eq!(
            to_html(
                "<span foreground=\"red;background:url(x)\" face=\"x';}\" size=\"big\" weight=\"2000\" onclick=\"x()\" font=\"Sans 12\">x</span>"
            ),
            "<span>x</span>"
        );
        assert_eq!(to_html("<span foreground=\"#12\" background=\"#ggg\">x</span>"), "<span>x</span>");
    }

    #[test]
    fn unknown_tags_are_unwrapped() {
        assert_eq!(to_html("<foo a=\"1\">x</foo><br/><?pi?><!-- c -->y"), "xy");
    }

    #[test]
    fn tags_left_open_are_closed_and_stray_end_tags_ignored() {
        assert_eq!(to_html("<b><i>x"), "<b><i>x</i></b>");
        assert_eq!(to_html("x</b></span>"), "x");
    }

    #[test]
    fn misnested_tags_close_what_they_enclose() {
        assert_eq!(to_html("<b><i>x</b>y</i>"), "<b><i>x</i></b>y");
    }

    #[test]
    fn a_tag_without_its_closing_bracket_is_text() {
        assert_eq!(to_html("a <b c"), "a &lt;b c");
    }
}
