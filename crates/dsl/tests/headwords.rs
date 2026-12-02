//! Headword lines: the forms they are looked up by, and the form shown.

use dsl::{headword_display, headword_forms};

#[test]
fn a_plain_headword_is_its_own_form() {
    assert_eq!(headword_forms("apple"), ["apple"]);
    assert_eq!(headword_display("apple"), "apple");
}

#[test]
fn an_optional_part_gives_a_form_with_it_and_one_without() {
    assert_eq!(headword_forms("colo(u)r"), ["colour", "color"]);
    assert_eq!(headword_display("colo(u)r"), "colo(u)r");
}

#[test]
fn optional_parts_expand_into_every_combination() {
    assert_eq!(headword_forms("a(b)c(d)"), ["abcd", "acd", "abc", "ac"]);
}

#[test]
fn spaces_left_by_a_dropped_part_are_collapsed_and_trimmed() {
    assert_eq!(headword_forms("get (up) on"), ["get up on", "get on"]);
    assert_eq!(headword_forms("(to) go"), ["to go", "go"]);
}

#[test]
fn a_headword_line_gives_at_most_16_forms() {
    let forms = headword_forms("a(b)(c)(d)(e)(f)");
    assert_eq!(forms.len(), 16);
    assert_eq!(forms[0], "abcdef", "the full form comes first");
    assert!(forms.iter().all(|form| form.ends_with('f')), "{forms:?}");
    let mut unique = forms.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), 16, "{forms:?}");
    assert_eq!(headword_forms(&"x(y)".repeat(70)).len(), 16, "no overflow with many parts");
}

#[test]
fn an_unsorted_part_is_shown_but_not_looked_up() {
    assert_eq!(headword_forms("{to }abjure"), ["abjure"]);
    assert_eq!(headword_display("{to }abjure"), "to abjure");
    assert_eq!(headword_display("bank{[sup]1[/sup]}"), "bank1", "tags in an unsorted part are dropped");
    assert_eq!(headword_forms("bank{[sup]1[/sup]}"), ["bank"]);
}

#[test]
fn escaped_characters_are_plain_text() {
    assert_eq!(headword_forms(r"fish \(n.\)"), ["fish (n.)"]);
    assert_eq!(headword_forms(r"\{braced\} \@ \~ a\\b"), [r"{braced} @ ~ a\b"]);
    assert_eq!(headword_display(r"fish \(n.\)"), "fish (n.)");
}

#[test]
fn comments_are_removed() {
    assert_eq!(headword_forms("{{editor's note}}tea"), ["tea"]);
    assert_eq!(headword_display("tea{{ note }}"), "tea");
}

#[test]
fn duplicate_and_empty_forms_are_dropped() {
    assert_eq!(headword_forms("a()"), ["a"]);
    assert_eq!(headword_forms("(a)"), ["a"]);
    assert_eq!(headword_forms("{only unsorted}"), [] as [&str; 0]);
}

#[test]
fn an_unclosed_bracket_is_text() {
    assert_eq!(headword_forms("a (b"), ["a (b"]);
    assert_eq!(headword_forms("a {b"), ["a {b"]);
}
