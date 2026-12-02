//! The card-body converter, string in, HTML out.

use dsl::{body_to_html, body_to_html_with};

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
        body_to_html("\t[zz]a[/zz] [video]b[/video] [b]c[/b]"),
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

/// One line's HTML, without the block around it.
fn line(body: &str) -> String {
    let html = body_to_html(body);
    let inner = html.strip_prefix(r#"<div class="dsl-line">"#).expect(&html);
    inner.strip_suffix("</div>").expect(&html).to_owned()
}

#[test]
fn semantic_tags_get_classes() {
    assert_eq!(line("[trn]cat[/trn]"), r#"<span class="dsl-trn">cat</span>"#);
    assert_eq!(line("[ex]an example[/ex]"), r#"<span class="dsl-ex">an example</span>"#);
    assert_eq!(line("[com]a comment[/com]"), r#"<span class="dsl-com">a comment</span>"#);
    assert_eq!(line("[p]n[/p]"), r#"<span class="dsl-p">n</span>"#);
    assert_eq!(line("[t]kæt[/t]"), r#"<span class="dsl-t">kæt</span>"#);
    assert_eq!(line("[*]more[/*]"), r#"<span class="dsl-secondary">more</span>"#);
    assert_eq!(line("ca[']t[/']"), r#"ca<span class="dsl-stress">t</span>"#);
}

#[test]
fn formatting_tags_become_html() {
    assert_eq!(line("[u]u[/u][sup]2[/sup][sub]3[/sub]"), "<u>u</u><sup>2</sup><sub>3</sub>");
}

#[test]
fn colour_is_kept_and_defaults_to_dark_green() {
    assert_eq!(line("[c red]r[/c]"), r#"<span style="color:red">r</span>"#);
    assert_eq!(line("[c #1A2b3c]h[/c]"), r#"<span style="color:#1A2b3c">h</span>"#);
    assert_eq!(line("[c]g[/c]"), r#"<span class="dsl-c">g</span>"#, "dark green, by the stylesheet");
    assert_eq!(
        line(r#"[c red;background:url(x)]x[/c]"#),
        r#"<span class="dsl-c">x</span>"#,
        "anything but a colour name or hex value is ignored"
    );
}

#[test]
fn lang_tags_mark_their_language() {
    assert_eq!(line("[lang id=1033]cat[/lang]"), r#"<span lang="en">cat</span>"#);
    assert_eq!(line("[lang id=1049]кот[/lang]"), r#"<span lang="ru">кот</span>"#);
    assert_eq!(line(r#"[lang name="German"]Katze[/lang]"#), r#"<span lang="de">Katze</span>"#);
    assert_eq!(line("[lang id=99999]?[/lang]"), "<span>?</span>", "an unknown language is left unmarked");
}

#[test]
fn trs_and_url_render_as_plain_text() {
    assert_eq!(line("[!trs]as is[/!trs]"), "as is");
    assert_eq!(
        line("[url]https://example.com/?a=1&b=2[/url]"),
        r#"<span class="dsl-url">https://example.com/?a=1&amp;b=2</span>"#
    );
}

#[test]
fn references_link_to_the_entry() {
    assert_eq!(line("see [ref]dog[/ref]"), r#"see <a class="dsl-ref" href="entry://dog">dog</a>"#);
    assert_eq!(line("see <<hot dog>>"), r#"see <a class="dsl-ref" href="entry://hot%20dog">hot dog</a>"#);
    assert_eq!(
        line(r#"[ref dict="Other"]C#[/ref]"#),
        r#"<a class="dsl-ref" href="entry://C%23">C#</a>"#
    );
    assert_eq!(
        line(r"[ref][i]x\[1\][/i][/ref]"),
        r#"<a class="dsl-ref" href="entry://x%5B1%5D">x[1]</a>"#,
        "the target is the plain text"
    );
    assert_eq!(line("a << b"), "a &lt;&lt; b", "an unclosed << is text");
}

#[test]
fn sound_references_play_and_picture_references_show() {
    assert_eq!(
        line("[s]cat 1.wav[/s]"),
        r#"<a class="dsl-sound" href="sound://cat%201.wav" title="cat 1.wav">🔊</a>"#
    );
    assert_eq!(line("[s]cat.spx[/s]"), r#"<a class="dsl-sound" href="sound://cat.spx" title="cat.spx">🔊</a>"#);
    assert_eq!(line("[s]pics/cat.JPG[/s]"), r#"<img class="dsl-picture" src="pics/cat.JPG" alt="">"#);
    assert_eq!(line(r#"[s]a"b.png[/s]"#), r#"<img class="dsl-picture" src="a%22b.png" alt="">"#);
    assert_eq!(line("[s]film.avi[/s]"), r#"<span class="dsl-media">film.avi</span>"#);
}

#[test]
fn a_misnested_close_closes_and_reopens_the_tags_inside_it() {
    assert_eq!(line("[b]bold [i]both[/b] italic[/i]"), "<b>bold <i>both</i></b><i> italic</i>");
    assert_eq!(
        line("[c red][trn]x [b]y[/c] z[/b][/trn]"),
        r#"<span style="color:red"><span class="dsl-trn">x <b>y</b></span></span><span class="dsl-trn"><b> z</b></span>"#
    );
}

#[test]
fn a_close_with_no_open_tag_is_dropped() {
    assert_eq!(line("a[/b] [/i]b [/zz]c"), "a b c");
}

#[test]
fn every_escape_is_plain_text() {
    assert_eq!(
        line(r"\[ \] \( \) \{ \} \< \> \@ \~ \^ \# \\ \*"),
        r"[ ] ( ) { } &lt; &gt; @ ~ ^ # \ *"
    );
    assert_eq!(line(r"\<<not a ref>>"), "&lt;&lt;not a ref&gt;&gt;");
}

#[test]
fn a_label_gets_its_meaning_as_a_tooltip() {
    let meaning = |label: &str| match label {
        "n" => Some("noun".to_owned()),
        "q" => Some(r#"say "x" & <y>"#.to_owned()),
        _ => None,
    };
    assert_eq!(
        body_to_html_with("\t[p]n[/p] [p] q [/p] [p]adj[/p]", &meaning),
        concat!(
            r#"<div class="dsl-line"><span class="dsl-p" title="noun">n</span> "#,
            r#"<span class="dsl-p" title="say &quot;x&quot; &amp; &lt;y&gt;"> q </span> "#,
            r#"<span class="dsl-p">adj</span></div>"#,
        )
    );
}
