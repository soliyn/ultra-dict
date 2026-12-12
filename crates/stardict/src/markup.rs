//! What the renderers share: escaping, character references, line breaks,
//! colours and URLs.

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

/// The longest reference name read, between `&` and `;`.
const REFERENCE_MAX: usize = 10;

/// The character reference at the start of `text` (which starts with
/// `&`): the character it stands for and what follows it. The XML ones,
/// `&nbsp;` and numeric ones count; a numeric one naming no character (or
/// NUL) stands for U+FFFD.
pub(crate) fn reference(text: &str) -> Option<(char, &str)> {
    let semi = text.get(1..)?.char_indices().take(REFERENCE_MAX + 1).find(|&(_, c)| c == ';')?.0 + 1;
    let name = &text[1..semi];
    let ch = match name {
        "lt" => '<',
        "gt" => '>',
        "amp" => '&',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        _ => {
            let number = name.strip_prefix('#')?;
            let code = match number.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => number.parse().ok()?,
            };
            char::from_u32(code).filter(|&c| c != '\0').unwrap_or('\u{fffd}')
        }
    };
    Some((ch, &text[semi + 1..]))
}

/// `text` with its character references ([`reference`]) decoded. Any other
/// `&` is text.
pub(crate) fn decode(text: &str) -> String {
    let mut decoded = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(amp) = rest.find('&') {
        decoded.push_str(&rest[..amp]);
        rest = &rest[amp..];
        match reference(rest) {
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

/// The lines of `text`, split at each LF, CRLF or CR.
pub(crate) fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.split("\r\n").flat_map(|line| line.split(['\r', '\n']))
}

/// `text`'s lines, each as `line_html` makes it, joined by `<br>`.
pub(crate) fn join_lines(text: &str, line_html: impl FnMut(&str) -> String) -> String {
    lines(text).map(line_html).collect::<Vec<_>>().join("<br>")
}

/// `value` if it is safe to put in CSS as a colour as it is: a colour name
/// (letters only), or `#rgb`, `#rrggbb` or `#rrggbbaa`.
pub(crate) fn colour(value: &str) -> Option<&str> {
    let valid = match value.strip_prefix('#') {
        Some(hex) => matches!(hex.len(), 3 | 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit()),
        None => !value.is_empty() && value.bytes().all(|b| b.is_ascii_alphabetic()),
    };
    valid.then_some(value)
}

/// `text` for a URL, percent-encoding all but unreserved characters; in a
/// `path`, `/` is kept and `\` becomes `/`.
pub(crate) fn url(text: &str, path: bool) -> String {
    let mut url = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => url.push(byte as char),
            b'/' | b'\\' if path => url.push('/'),
            _ => url.push_str(&format!("%{byte:02X}")),
        }
    }
    url
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn references_decode_and_others_stay_text() {
        assert_eq!(decode("&lt;&gt;&amp;&quot;&apos;&nbsp;&#169;&#xA9;"), "<>&\"'\u{a0}©©");
        assert_eq!(decode("&bogus; R&D &ыыыыыы; &#0; &#xD800; &"), "&bogus; R&D &ыыыыыы; \u{fffd} \u{fffd} &");
    }

    #[test]
    fn colours_are_names_or_hex() {
        for valid in ["red", "MediumBlue", "#f0A", "#00ff7F", "#abcdef80"] {
            assert_eq!(colour(valid), Some(valid));
        }
        for invalid in ["", "#", "#12", "#1234", "#12345", "#ggg", "red;x", "red blue", "rgb(1,2,3)"] {
            assert_eq!(colour(invalid), None, "{invalid}");
        }
    }

    #[test]
    fn lines_split_at_every_kind_of_break() {
        assert_eq!(lines("a\nb\r\nc\rd\n").collect::<Vec<_>>(), ["a", "b", "c", "d", ""]);
    }

    #[test]
    fn urls_encode_all_but_unreserved_characters() {
        assert_eq!(url("pic/a b#?%\"é.png", true), "pic/a%20b%23%3F%25%22%C3%A9.png");
        assert_eq!(url("pic\\a.png", true), "pic/a.png");
        assert_eq!(url("a/b", false), "a%2Fb");
    }
}
