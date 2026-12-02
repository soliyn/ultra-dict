//! Headword lines: the forms they are looked up by, and the form shown.
//!
//! A headword line may hold `(optional)` parts, each of which the headword
//! is found with and without; `{unsorted}` parts, shown but not looked up;
//! `{{comments}}`, dropped; and `\` escapes, which make the next character
//! plain text.

/// The most forms one headword line yields, however many optional parts it
/// has.
pub const MAX_FORMS: usize = 16;

#[derive(Debug)]
enum Piece {
    Text(String),
    Optional(String),
    Unsorted(String),
}

/// The forms a headword line is looked up by: every combination of its
/// optional parts (the full form first, at most [`MAX_FORMS`]), without its
/// unsorted parts and comments, escapes resolved, spaces collapsed and
/// trimmed. Empty and repeated forms are left out.
pub fn headword_forms(line: &str) -> Vec<String> {
    let pieces = pieces(line);
    let optional = pieces.iter().filter(|p| matches!(p, Piece::Optional(_))).count();
    // Bit i of a mask leaves out optional part i. Varying only the first
    // few parts keeps to MAX_FORMS however many there are.
    let varied = optional.min(MAX_FORMS.ilog2() as usize);
    let mut forms: Vec<String> = Vec::new();
    for mask in 0u32..(1 << varied) {
        let mut form = String::new();
        let mut index = 0;
        for piece in &pieces {
            match piece {
                Piece::Text(text) => form.push_str(text),
                Piece::Optional(text) => {
                    if index >= 32 || mask & (1 << index) == 0 {
                        form.push_str(text);
                    }
                    index += 1;
                }
                Piece::Unsorted(_) => {}
            }
        }
        let form = collapse_spaces(&form);
        if !form.is_empty() && !forms.contains(&form) {
            forms.push(form);
        }
    }
    forms
}

/// A headword line as an article shows it: optional parts kept in their
/// parentheses, unsorted parts kept (without any tags in them), comments
/// dropped, escapes resolved.
pub fn headword_display(line: &str) -> String {
    let mut shown = String::new();
    for piece in pieces(line) {
        match piece {
            Piece::Text(text) => shown.push_str(&text),
            Piece::Optional(text) => {
                shown.push('(');
                shown.push_str(&text);
                shown.push(')');
            }
            Piece::Unsorted(text) => shown.push_str(&strip_tags(&text)),
        }
    }
    collapse_spaces(&shown)
}

fn pieces(line: &str) -> Vec<Piece> {
    let chars: Vec<char> = line.chars().collect();
    let mut pieces = Vec::new();
    let mut text = String::new();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '\\' => {
                text.push(chars.get(i + 1).copied().unwrap_or('\\'));
                i += 2;
            }
            '{' if chars.get(i + 1) == Some(&'{') => match find_comment_end(&chars, i + 2) {
                Some(end) => i = end,
                None => {
                    text.push_str("{{");
                    i += 2;
                }
            },
            open @ ('(' | '{') => {
                let close = if open == '(' { ')' } else { '}' };
                match group(&chars, i + 1, close) {
                    Some((inner, end)) => {
                        pieces.push(Piece::Text(std::mem::take(&mut text)));
                        pieces.push(if open == '(' { Piece::Optional(inner) } else { Piece::Unsorted(inner) });
                        i = end;
                    }
                    None => {
                        text.push(open);
                        i += 1;
                    }
                }
            }
            ch => {
                text.push(ch);
                i += 1;
            }
        }
    }
    pieces.push(Piece::Text(text));
    pieces
}

/// The text from `start` to the unescaped `close`, escapes resolved, and
/// the index after `close`; `None` if it never closes.
fn group(chars: &[char], start: usize, close: char) -> Option<(String, usize)> {
    let mut inner = String::new();
    let mut i = start;
    while i < chars.len() {
        match chars[i] {
            '\\' => {
                inner.push(chars.get(i + 1).copied().unwrap_or('\\'));
                i += 2;
            }
            ch if ch == close => return Some((inner, i + 1)),
            ch => {
                inner.push(ch);
                i += 1;
            }
        }
    }
    None
}

/// The index after the `}}` that closes a comment opened before `start`.
fn find_comment_end(chars: &[char], start: usize) -> Option<usize> {
    (start..chars.len().saturating_sub(1)).find(|&i| chars[i] == '}' && chars[i + 1] == '}').map(|i| i + 2)
}

/// `text` without `[…]` tags.
fn strip_tags(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        out.push_str(&rest[..open]);
        match rest[open..].find(']') {
            Some(close) => rest = &rest[open + close + 1..],
            None => {
                rest = &rest[open..];
                break;
            }
        }
    }
    out.push_str(rest);
    out
}

fn collapse_spaces(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
