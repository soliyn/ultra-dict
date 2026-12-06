//! The word under the pointer, by our rules (docs/spec-v2.md, "The word and
//! its article"), whatever app the text came from.

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use super::{Point, Reading, Rect};
use crate::lookup::trim_edges;

/// The word at the point between `before` and `after`, the text on either
/// side of it: Unicode word boundaries, keeping an apostrophe or hyphen
/// inside a word (`don't`, `well-known`), then trimmed of punctuation and
/// quotes as a clipboard query is. The word holding the character after the
/// point, else the one ending at the point; `None` if the point is between
/// words or on punctuation.
pub fn word_at(before: &str, after: &str) -> Option<String> {
    let text = format!("{before}{after}");
    let point = before.len();
    let segments: Vec<(usize, &str)> = text.split_word_bound_indices().collect();

    // Words, each joined with the next across a hyphen between them.
    let mut words: Vec<Range<usize>> = Vec::new();
    let mut i = 0;
    while i < segments.len() {
        let (start, segment) = segments[i];
        i += 1;
        if !is_word(segment) {
            continue;
        }
        let mut end = start + segment.len();
        while let [(_, hyphen), (next, word), ..] = segments[i..] {
            if !(is_hyphen(hyphen) && is_word(word)) {
                break;
            }
            end = next + word.len();
            i += 2;
        }
        words.push(start..end);
    }

    let word = words
        .iter()
        .find(|word| word.contains(&point))
        .or_else(|| words.iter().find(|word| word.end == point))?;
    let word = trim_edges(&text[word.clone()]);
    (!word.is_empty()).then(|| word.to_owned())
}

/// Whether a word-boundary segment is a word rather than spaces or
/// punctuation. Apostrophes inside a word (`don't`) are already part of it.
fn is_word(segment: &str) -> bool {
    segment.chars().any(char::is_alphanumeric)
}

/// Whether a segment is a hyphen that keeps the words on either side one
/// (`well-known`): hyphen-minus, hyphen or non-breaking hyphen.
fn is_hyphen(segment: &str) -> bool {
    matches!(segment, "-" | "\u{2010}" | "\u{2011}")
}

/// What UI Automation's answer at `at` comes to: the rectangles of its word
/// range there (`word`) and of the characters either side of its range at
/// the point (`caret`), and the text before and after that range.
///
/// UI Automation answers with the text *nearest* the point, so it counts
/// only if both its word and the characters at its range cover the point.
/// The word alone isn't enough: while Chromium warms up, the range at the
/// point may sit at the start of the text with a word range spanning the
/// whole element, point and all. An app that gives no rectangles for the
/// characters is judged by the word alone.
pub fn reading(at: Point, word: &[Rect], caret: &[Rect], before: &str, after: &str) -> Reading {
    let Some(rect) = word.iter().find(|r| r.contains(at)) else {
        return Reading::Nothing;
    };
    if !caret.is_empty() && !caret.iter().any(|r| r.contains(at)) {
        return Reading::Nothing;
    }
    match word_at(before, after) {
        Some(word) => Reading::Word { word, rect: *rect },
        None => Reading::Nothing,
    }
}

#[cfg(test)]
mod reading_tests {
    use super::reading;
    use crate::hover::{Point, Reading, Rect};

    const AT: Point = Point { x: 1329, y: 768 };

    fn rect(left: i32, top: i32, width: i32, height: i32) -> Rect {
        Rect { left, top, width, height }
    }

    #[test]
    fn the_word_under_the_point() {
        // "See also go." with the pointer on "go".
        let go = rect(1311, 753, 29, 32);
        let caret = [rect(1311, 753, 29, 32)];
        assert_eq!(
            reading(AT, &[go], &caret, "greeting. See also g", "o."),
            Reading::Word { word: "go".into(), rect: go }
        );
    }

    #[test]
    fn nothing_if_the_word_range_misses_the_point() {
        // The end of a line, answered with the line's last word.
        let dog = rect(900, 753, 60, 32);
        assert_eq!(reading(AT, &[dog], &[dog], "the lazy dog.", "\r\n"), Reading::Nothing);
    }

    #[test]
    fn nothing_if_the_range_at_the_point_is_elsewhere() {
        // Chromium warming up: the range "at the point" is at the start of
        // the text, and its word range covers the whole entry, point and all.
        let entry = rect(888, 734, 756, 66);
        let start = [rect(896, 753, 34, 32)];
        assert_eq!(reading(AT, &[entry], &start, "", "hello ▶ interj. a greeting."), Reading::Nothing);
    }

    #[test]
    fn without_rectangles_for_the_characters_the_word_decides() {
        let go = rect(1311, 753, 29, 32);
        assert_eq!(
            reading(AT, &[go], &[], "See also g", "o."),
            Reading::Word { word: "go".into(), rect: go }
        );
    }
}

#[cfg(test)]
mod tests {
    use super::word_at;

    /// The word at `|` in `text`.
    fn at(text: &str) -> Option<String> {
        let (before, after) = text.split_once('|').expect("a point");
        word_at(before, after)
    }

    #[test]
    fn the_word_around_the_point() {
        assert_eq!(at("The quick bro|wn fox").as_deref(), Some("brown"));
        assert_eq!(at("|brown fox").as_deref(), Some("brown"));
        assert_eq!(at("brown |fox").as_deref(), Some("fox"));
        assert_eq!(at("brown fo|x").as_deref(), Some("fox"));
    }

    #[test]
    fn the_word_ending_at_the_point() {
        assert_eq!(at("brown| fox").as_deref(), Some("brown"));
        assert_eq!(at("the end|.").as_deref(), Some("end"));
        assert_eq!(at("brown fox|").as_deref(), Some("fox"));
    }

    #[test]
    fn nothing_between_words_or_on_punctuation() {
        assert_eq!(at("brown  |  fox"), None);
        assert_eq!(at("a -|- b"), None);
        assert_eq!(at("|"), None);
        assert_eq!(at("  |  "), None);
    }

    #[test]
    fn an_apostrophe_or_hyphen_inside_a_word_keeps_it_whole() {
        assert_eq!(at("I don|'t know").as_deref(), Some("don't"));
        assert_eq!(at("I don’|t know").as_deref(), Some("don’t"));
        assert_eq!(at("a well-kn|own word").as_deref(), Some("well-known"));
        assert_eq!(at("a we|ll-known word").as_deref(), Some("well-known"));
        assert_eq!(at("a well|-known word").as_deref(), Some("well-known"));
        assert_eq!(at("mother-in-l|aw").as_deref(), Some("mother-in-law"));
        assert_eq!(at("non\u{2011}st|op").as_deref(), Some("non\u{2011}stop"));
    }

    #[test]
    fn a_hyphen_or_apostrophe_at_a_word_s_edge_is_left_out() {
        assert_eq!(at("well|- known").as_deref(), Some("well"));
        assert_eq!(at("the dog|s' bones").as_deref(), Some("dogs"));
        assert_eq!(at("‘qu|ote’").as_deref(), Some("quote"));
        assert_eq!(at("“Hel|lo,” she said").as_deref(), Some("Hello"));
    }

    #[test]
    fn letters_of_any_script_and_diacritics() {
        assert_eq!(at("говорити українсь|кою мовою").as_deref(), Some("українською"));
        assert_eq!(at("my résu|mé.").as_deref(), Some("résumé"));
    }

    #[test]
    fn line_breaks_end_words() {
        assert_eq!(at("line one\r\n|next").as_deref(), Some("next"));
        assert_eq!(at("one|\r\nnext").as_deref(), Some("one"));
    }
}
