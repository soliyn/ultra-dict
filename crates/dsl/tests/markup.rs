//! The card-body converter, string in, HTML out.

use dsl::body_to_html;

#[test]
fn plain_text_is_escaped_into_one_block_per_line() {
    assert_eq!(
        body_to_html("\tfish & <chips>\n\t\"x\" 'y'"),
        r#"<div class="dsl-line">fish &amp; &lt;chips&gt;</div><div class="dsl-line">&quot;x&quot; &#39;y&#39;</div>"#
    );
}

#[test]
fn bold_and_italic_become_html() {
    assert_eq!(
        body_to_html("\t[b]bold[/b] and [i]italic [b]both[/b][/i]"),
        r#"<div class="dsl-line"><b>bold</b> and <i>italic <b>both</b></i></div>"#
    );
}

#[test]
fn a_margin_tag_sets_the_lines_indentation_level() {
    assert_eq!(
        body_to_html("\t[m1]1) one[/m]\n\t[m2][b]two[/b][/m]\n\t[m]zero[/m]\n\t[m9]nine"),
        concat!(
            r#"<div class="dsl-m1">1) one</div>"#,
            r#"<div class="dsl-m2"><b>two</b></div>"#,
            r#"<div class="dsl-m0">zero</div>"#,
            r#"<div class="dsl-m9">nine</div>"#,
        )
    );
}

#[test]
fn unknown_tags_are_dropped_and_their_text_kept() {
    assert_eq!(
        body_to_html("\t[zz]a[/zz] [lang id=1033]b[/lang] [b]c[/b]"),
        r#"<div class="dsl-line">a b <b>c</b></div>"#
    );
}

#[test]
fn tags_left_open_close_at_the_end_of_the_line_and_stray_closes_are_dropped() {
    assert_eq!(
        body_to_html("\t[b]open [i]both\n\tx[/b] y[/i]"),
        concat!(
            r#"<div class="dsl-line"><b>open <i>both</i></b></div>"#,
            r#"<div class="dsl-line">x y</div>"#,
        )
    );
}

#[test]
fn a_bracket_without_its_closing_bracket_is_text() {
    assert_eq!(body_to_html("\ta [b"), r#"<div class="dsl-line">a [b</div>"#);
}

#[test]
fn a_backslash_makes_the_next_character_plain_text() {
    assert_eq!(
        body_to_html(r"	\[[b]t[/b]\] \[b\] a\\b \{x\} \@ \~ end\"),
        r#"<div class="dsl-line">[<b>t</b>] [b] a\b {x} @ ~ end\</div>"#
    );
}

#[test]
fn comments_are_removed_even_across_lines() {
    assert_eq!(
        body_to_html("\tкот {{a note}}[b]cat[/b]\n\t{{over\n\ttwo lines}}dog\n\t\\{{not a comment\\}}"),
        concat!(
            r#"<div class="dsl-line">кот <b>cat</b></div>"#,
            r#"<div class="dsl-line">dog</div>"#,
            r#"<div class="dsl-line">{{not a comment}}</div>"#,
        )
    );
}

#[test]
fn an_unclosed_comment_is_text() {
    assert_eq!(body_to_html("\ta {{b"), r#"<div class="dsl-line">a {{b</div>"#);
}
