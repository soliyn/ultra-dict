//! XDXF (`x`) articles as HTML.
//!
//! An `x` field is an XDXF article body, usually in the old "visual" format
//! and not always well-formed, so this reads it leniently: a `<` that
//! doesn't start a tag is text, an unknown tag is unwrapped with its text
//! kept, an end tag closes the elements opened since its start tag, a stray
//! one is dropped, and whatever is left open is closed at the end. The tags
//! and their rendering are in `docs/spec-v2.md`, "StarDict dictionaries",
//! "XDXF".

use crate::markup::{colour, decode, escape, lines, url};
use crate::media::{self, Kind};

/// An XDXF article body as HTML.
pub(crate) fn render(data: &[u8]) -> String {
    let text = String::from_utf8_lossy(data);
    let mut renderer = Renderer { html: String::with_capacity(text.len() * 2), open: Vec::new(), after_block: true };
    renderer.html.push_str(r#"<div class="stardict-xdxf">"#);
    renderer.run(&text);
    renderer.html.push_str("</div>");
    renderer.html
}

/// An element left open, waiting for its end tag.
struct Open {
    /// The XDXF tag name, lower-case.
    name: String,
    /// The HTML that opened it.
    open: String,
    /// The HTML that closes it.
    close: &'static str,
    /// Whether it is a block, after whose boundaries a line break is
    /// dropped.
    block: bool,
}

struct Renderer {
    html: String,
    open: Vec<Open>,
    /// Whether a block started or ended with no text written since (only
    /// tags), so a line break here would only add an empty line.
    after_block: bool,
}

impl Renderer {
    fn run(&mut self, mut rest: &str) {
        while let Some(lt) = rest.find('<') {
            self.text(&rest[..lt]);
            rest = &rest[lt..];
            if let Some(comment) = rest.strip_prefix("<!--") {
                rest = comment.find("-->").map_or("", |end| &comment[end + 3..]);
                continue;
            }
            match Tag::parse(rest) {
                Some((tag, after)) => {
                    rest = after;
                    if tag.name == "br" {
                        self.html.push_str("<br>");
                        self.after_block = false;
                    } else if tag.self_closing {
                        // An empty element shows nothing.
                    } else if tag.end {
                        self.end(&tag.name);
                    } else {
                        rest = self.start(&tag, rest);
                    }
                }
                None => {
                    self.text("<");
                    rest = &rest[1..];
                }
            }
        }
        self.text(rest);
        while let Some(open) = self.open.pop() {
            self.html.push_str(open.close);
        }
    }

    /// Text, escaped, its line breaks as `<br>`, except one right after a
    /// block's start or end.
    fn text(&mut self, text: &str) {
        for (n, line) in lines(text).enumerate() {
            if n > 0 {
                if !self.after_block {
                    self.html.push_str("<br>");
                }
                self.after_block = false;
            }
            if !line.is_empty() {
                self.html.push_str(&escape(&decode(line)));
                self.after_block = false;
            }
        }
    }

    /// Opens the element `tag` starts, followed by `rest`, and returns what
    /// follows what it took (an `rref` takes its content).
    fn start<'a>(&mut self, tag: &Tag, rest: &'a str) -> &'a str {
        let element = match tag.name.as_str() {
            "rref" => {
                let (content, after) = content(rest, "rref");
                self.resource(tag, &plain_text(content));
                return after;
            }
            "kref" | "iref" if self.open.iter().any(|open| open.name == "kref" || open.name == "iref") => None,
            "kref" => {
                let word = match tag.attribute("k") {
                    Some(word) => word.trim().to_owned(),
                    None => plain_text(content(rest, "kref").0),
                };
                Some(Element { open: format!(r#"<a class="xdxf-kref" href="entry://{}">"#, url(&word, false)), close: "</a>", block: false })
            }
            "iref" => {
                let address = match tag.attribute("href") {
                    Some(address) => address.trim().to_owned(),
                    None => plain_text(content(rest, "iref").0),
                };
                Some(if is_web_address(&address) {
                    Element { open: format!(r#"<a class="xdxf-iref" href="{}">"#, escape(&address)), close: "</a>", block: false }
                } else {
                    Element { open: r#"<span class="xdxf-iref">"#.to_owned(), close: "</span>", block: false }
                })
            }
            _ => element(tag),
        };
        let Some(element) = element else { return rest };
        self.html.push_str(&element.open);
        self.after_block |= element.block;
        self.open.push(Open { name: tag.name.clone(), open: element.open, close: element.close, block: element.block });
        rest
    }

    /// A resource: a picture, a sound's play link, a video or the file's
    /// name, by the `type` attribute or else the file's extension, shown as
    /// a resource list's are.
    fn resource(&mut self, tag: &Tag, file: &str) {
        let kind = match tag.attribute("type").map(str::to_ascii_lowercase).as_deref() {
            Some("image") => Some(Kind::Picture),
            Some("sound") => Some(Kind::Sound),
            Some("video") => Some(Kind::Video),
            Some(_) => None,
            None => Kind::of_file(file),
        };
        self.html.push_str(&media::resource(kind, file, Some(file)));
        self.after_block = false;
    }

    /// Closes the elements opened since `name`'s start tag, if it has one,
    /// then reopens the inline ones among them but links, so misnested
    /// formatting carries on.
    fn end(&mut self, name: &str) {
        let Some(at) = self.open.iter().rposition(|open| open.name == name) else { return };
        let closed: Vec<Open> = self.open.drain(at..).rev().collect();
        for open in &closed {
            self.html.push_str(open.close);
        }
        self.after_block |= closed.iter().any(|open| open.block);
        for open in closed.into_iter().rev().skip(1) {
            if !open.block && open.close != "</a>" {
                self.html.push_str(&open.open);
                self.open.push(open);
            }
        }
    }
}

/// The content of an element `name` starting `text`, up to its end tag
/// (in any letter case), and what follows the end tag; all of `text` if it
/// has none.
fn content<'a>(text: &'a str, name: &str) -> (&'a str, &'a str) {
    for (at, _) in text.match_indices("</") {
        if let Some((_, after)) = Tag::parse(&text[at..]).filter(|(tag, _)| tag.end && tag.name == name) {
            return (&text[..at], after);
        }
    }
    (text, "")
}

/// The text of XDXF markup: its tags dropped, its references decoded, runs
/// of whitespace as one space, trimmed.
fn plain_text(markup: &str) -> String {
    let mut text = String::new();
    let mut rest = markup;
    while let Some(lt) = rest.find('<') {
        text.push_str(&rest[..lt]);
        rest = match Tag::parse(&rest[lt..]) {
            Some((_, after)) => after,
            None => {
                text.push('<');
                &rest[lt + 1..]
            }
        };
    }
    text.push_str(rest);
    decode(&text).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whether `address` is a web or mail address, the only links an `iref`
/// makes.
fn is_web_address(address: &str) -> bool {
    let lower = address.to_ascii_lowercase();
    ["http://", "https://", "ftp://", "mailto:"].iter().any(|scheme| lower.starts_with(scheme))
}

/// How an XDXF element renders.
struct Element {
    open: String,
    close: &'static str,
    block: bool,
}

/// How the element `tag` starts renders, or `None` to unwrap it.
fn element(tag: &Tag) -> Option<Element> {
    let block = |open: &str, close| Some(Element { open: open.to_owned(), close, block: true });
    let inline = |open: &str, close| Some(Element { open: open.to_owned(), close, block: false });
    match tag.name.as_str() {
        "c" => Some(Element {
            open: match tag.attribute("c").and_then(colour) {
                Some(colour) => format!(r#"<span class="xdxf-c" style="color:{colour}">"#),
                None => r#"<span class="xdxf-c">"#.to_owned(),
            },
            close: "</span>",
            block: false,
        }),
        "k" => block(r#"<div class="xdxf-k">"#, "</div>"),
        "blockquote" => block(r#"<blockquote class="xdxf-blockquote">"#, "</blockquote>"),
        "tr" => inline(r#"<span class="xdxf-tr">["#, "]</span>"),
        "opt" => inline(r#"<span class="xdxf-opt">"#, "</span>"),
        "dtrn" => inline(r#"<span class="xdxf-dtrn">"#, "</span>"),
        "abr" | "abbr" => inline(r#"<span class="xdxf-abr">"#, "</span>"),
        "ex" => inline(r#"<span class="xdxf-ex">"#, "</span>"),
        "co" => inline(r#"<span class="xdxf-co">"#, "</span>"),
        name @ ("def" | "deftext" | "gr" | "sr" | "etm" | "categ" | "mrkd" | "ex_orig" | "ex_tran" | "di" | "pos"
        | "tense" | "abr_def" | "abbr_def" | "phr") => Some(Element {
            open: format!(r#"<span class="xdxf-{name}">"#),
            close: "</span>",
            block: false,
        }),
        "b" => inline("<b>", "</b>"),
        "i" => inline("<i>", "</i>"),
        "u" => inline("<u>", "</u>"),
        "sub" => inline("<sub>", "</sub>"),
        "sup" => inline("<sup>", "</sup>"),
        _ => None,
    }
}

/// A start or end tag.
struct Tag {
    /// Its name, lower-case.
    name: String,
    end: bool,
    /// Whether it ends with `/>`.
    self_closing: bool,
    /// Its attributes' names, lower-case, and values, decoded.
    attributes: Vec<(String, String)>,
}

impl Tag {
    /// The tag at the start of `text` (which starts with `<`) and what
    /// follows it, or `None` if `text` doesn't start with a tag.
    fn parse(text: &str) -> Option<(Tag, &str)> {
        let rest = &text[1..];
        let (end, rest) = match rest.strip_prefix('/') {
            Some(rest) => (true, rest),
            None => (false, rest),
        };
        if !rest.starts_with(|c: char| c.is_ascii_alphabetic()) {
            return None;
        }
        let (name, mut rest) = split_name(rest);
        let name = name.to_ascii_lowercase();
        let mut attributes = Vec::new();
        let mut self_closing = false;
        loop {
            rest = rest.trim_start();
            if let Some(after) = rest.strip_prefix('>') {
                return Some((Tag { name, end, self_closing, attributes }, after));
            }
            if let Some(after) = rest.strip_prefix('/') {
                self_closing = true;
                rest = after;
                continue;
            }
            self_closing = false;
            let (attribute, after) = split_name(rest);
            if attribute.is_empty() {
                // Neither a name nor the tag's end, such as a stray quote.
                rest = &rest[rest.chars().next()?.len_utf8()..];
                continue;
            }
            rest = after.trim_start();
            let value = match rest.strip_prefix('=') {
                Some(after) => {
                    let after = after.trim_start();
                    let (value, after) = match after.chars().next() {
                        Some(quote @ ('"' | '\'')) => {
                            let close = after[1..].find(quote)?;
                            (&after[1..close + 1], &after[close + 2..])
                        }
                        _ => {
                            let len = after.find(|c: char| c.is_whitespace() || c == '>').unwrap_or(after.len());
                            after.split_at(len)
                        }
                    };
                    rest = after;
                    decode(value)
                }
                None => String::new(),
            };
            attributes.push((attribute.to_ascii_lowercase(), value));
        }
    }

    /// The value of the attribute `name`, the first if repeated.
    fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes.iter().find(|(n, _)| n == name).map(|(_, value)| value.as_str())
    }
}

/// The name at the start of `text` (letters, digits, `_`, `-`, `:` and
/// `.`) and what follows it.
fn split_name(text: &str) -> (&str, &str) {
    let len = text.find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ':' | '.'))).unwrap_or(text.len());
    text.split_at(len)
}

#[cfg(test)]
mod tests {
    use super::render;

    /// `xdxf` rendered, without the wrapper every article gets.
    fn html(xdxf: &str) -> String {
        let html = render(xdxf.as_bytes());
        let inner = html.strip_prefix(r#"<div class="stardict-xdxf">"#).unwrap_or_else(|| panic!("no wrapper: {html}"));
        inner.strip_suffix("</div>").unwrap_or_else(|| panic!("no wrapper end: {html}")).to_owned()
    }

    #[test]
    fn the_key_is_a_headword_line_and_the_line_break_after_it_is_dropped() {
        assert_eq!(html("<k>cat</k>\na pet"), r#"<div class="xdxf-k">cat</div>a pet"#);
    }

    #[test]
    fn line_breaks_are_kept_as_br() {
        assert_eq!(html("one\ntwo\r\nthree\rfour"), "one<br>two<br>three<br>four");
    }

    #[test]
    fn entities_are_decoded_and_stray_markup_characters_escaped() {
        assert_eq!(
            html("&quot;a&quot; &amp; &lt;b&gt; &apos;&#1082;&#x43E;&#x0442; &nbsp;| &bogus; R&D 1 < 2 &#0; &#xD800;"),
            "&quot;a&quot; &amp; &lt;b&gt; &#39;кот \u{a0}| &amp;bogus; R&amp;D 1 &lt; 2 \u{fffd} \u{fffd}"
        );
    }

    #[test]
    fn formatting_tags_are_kept() {
        assert_eq!(
            html("<b>b</b><i>i</i><u>u</u>H<sub>2</sub>O x<sup>2</sup> <B>caps</B>"),
            "<b>b</b><i>i</i><u>u</u>H<sub>2</sub>O x<sup>2</sup> <b>caps</b>"
        );
    }

    #[test]
    fn a_blockquote_is_an_indented_block_and_line_breaks_at_its_boundaries_are_dropped() {
        assert_eq!(
            html("<blockquote>one</blockquote>\n<blockquote>\ntwo\nthree</blockquote>"),
            r#"<blockquote class="xdxf-blockquote">one</blockquote><blockquote class="xdxf-blockquote">two<br>three</blockquote>"#
        );
    }

    #[test]
    fn a_line_break_after_a_block_and_only_tags_is_dropped() {
        assert_eq!(
            html("<blockquote>a</blockquote><dtrn>\n<blockquote>b</blockquote></dtrn>"),
            r#"<blockquote class="xdxf-blockquote">a</blockquote><span class="xdxf-dtrn"><blockquote class="xdxf-blockquote">b</blockquote></span>"#
        );
        assert_eq!(html("<k>a</k><b></b> \nb"), r#"<div class="xdxf-k">a</div><b></b> <br>b"#);
    }

    #[test]
    fn br_is_a_line_break_in_any_spelling() {
        assert_eq!(html("a<br>b<br/>c<br />d</br>e"), "a<br>b<br>c<br>d<br>e");
    }

    #[test]
    fn a_transcription_is_in_brackets() {
        assert_eq!(html("<tr>kæt</tr>"), r#"<span class="xdxf-tr">[kæt]</span>"#);
    }

    #[test]
    fn the_visual_xdxf_tags_are_classed_spans() {
        assert_eq!(
            html("<k>colo<opt>u</opt>r</k><dtrn>цвет</dtrn> <abr>n.</abr> <ex>a red colour</ex> <co>rare</co>"),
            concat!(
                r#"<div class="xdxf-k">colo<span class="xdxf-opt">u</span>r</div>"#,
                r#"<span class="xdxf-dtrn">цвет</span> <span class="xdxf-abr">n.</span> "#,
                r#"<span class="xdxf-ex">a red colour</span> <span class="xdxf-co">rare</span>"#,
            )
        );
    }

    #[test]
    fn the_newer_abbreviation_tag_is_styled_as_the_old_one() {
        assert_eq!(html("<abbr>adj.</abbr>"), r#"<span class="xdxf-abr">adj.</span>"#);
    }

    #[test]
    fn a_colour_without_a_valid_colour_name_is_green() {
        assert_eq!(html("<c>plain</c>"), r#"<span class="xdxf-c">plain</span>"#);
        assert_eq!(html(r#"<c c="">empty</c>"#), r#"<span class="xdxf-c">empty</span>"#);
        assert_eq!(html(r##"<c c="#12345">short</c>"##), r##"<span class="xdxf-c">short</span>"##);
        assert_eq!(html(r##"<c c="#ggg">not hex</c>"##), r##"<span class="xdxf-c">not hex</span>"##);
        assert_eq!(html(r##"<c c="#1234567">seven</c>"##), r##"<span class="xdxf-c">seven</span>"##);
    }

    #[test]
    fn a_colour_name_or_hex_colour_becomes_the_colour() {
        assert_eq!(html(r#"<c c="mediumblue">a</c>"#), r#"<span class="xdxf-c" style="color:mediumblue">a</span>"#);
        assert_eq!(html("<c c='#F0a'>b</c>"), r##"<span class="xdxf-c" style="color:#F0a">b</span>"##);
        assert_eq!(html(r##"<c c = "#00ff7F">c</c>"##), r##"<span class="xdxf-c" style="color:#00ff7F">c</span>"##);
        assert_eq!(html("<c c=red>d</c>"), r#"<span class="xdxf-c" style="color:red">d</span>"#);
        // With an alpha channel, as Pango's colours may be.
        assert_eq!(html(r##"<c c="#00ff7f80">e</c>"##), r##"<span class="xdxf-c" style="color:#00ff7f80">e</span>"##);
    }

    #[test]
    fn a_colour_that_tries_to_inject_styles_or_markup_is_green() {
        for attempt in [
            r#"<c c="red;background:url(x)">x</c>"#,
            r#"<c c="red&quot; onclick=&quot;alert(1)">x</c>"#,
            r#"<c c="red" style="x">x</c>"#,
            r#"<c c="expression(alert(1))">x</c>"#,
            r#"<c c="red>">x</c>"#,
        ] {
            let html = html(attempt);
            assert!(html.starts_with(r#"<span class="xdxf-c">"#) || html.starts_with(r#"<span class="xdxf-c" style="color:red">"#), "{attempt}: {html}");
            assert!(!html.contains("background") && !html.contains("onclick") && !html.contains("style=\"x"), "{attempt}: {html}");
        }
        assert_eq!(html(r#"<c c="red;background:url(x)">x</c>"#), r#"<span class="xdxf-c">x</span>"#);
        assert_eq!(html(r#"<c c="red&quot; onclick=&quot;alert(1)">x</c>"#), r#"<span class="xdxf-c">x</span>"#);
    }

    #[test]
    fn a_kref_links_to_the_word_it_holds() {
        assert_eq!(html("see <kref>сам-</kref>."), r#"see <a class="xdxf-kref" href="entry://%D1%81%D0%B0%D0%BC-">сам-</a>."#);
        assert_eq!(
            html("<kref> ice <i>cream</i>&amp;co\n</kref>"),
            r#"<a class="xdxf-kref" href="entry://ice%20cream%26co"> ice <i>cream</i>&amp;co<br></a>"#
        );
    }

    #[test]
    fn a_krefs_k_attribute_names_the_word_it_links_to() {
        assert_eq!(html(r#"<kref k="go">went</kref>"#), r#"<a class="xdxf-kref" href="entry://go">went</a>"#);
    }

    #[test]
    fn a_link_inside_a_link_is_unwrapped() {
        assert_eq!(
            html("<kref>a <kref>b</kref></kref>"),
            r#"<a class="xdxf-kref" href="entry://a%20b">a b</a>"#
        );
    }

    #[test]
    fn an_iref_is_a_plain_link_to_a_web_address() {
        assert_eq!(
            html(r#"<iref href="https://example.org/a?b=1&amp;c">site</iref>"#),
            r#"<a class="xdxf-iref" href="https://example.org/a?b=1&amp;c">site</a>"#
        );
        assert_eq!(html("<iref>http://example.org/</iref>"), r#"<a class="xdxf-iref" href="http://example.org/">http://example.org/</a>"#);
    }

    #[test]
    fn an_iref_to_anything_but_a_web_or_mail_address_is_no_link() {
        assert_eq!(html(r#"<iref href="javascript:alert(1)">x</iref>"#), r#"<span class="xdxf-iref">x</span>"#);
        assert_eq!(html("<iref>entry://word</iref>"), r#"<span class="xdxf-iref">entry://word</span>"#);
    }

    #[test]
    fn an_rref_is_a_resource_by_its_type_or_extension() {
        assert_eq!(html("<rref>img/cat 1.png</rref>"), r#"<img class="stardict-picture" src="img/cat%201.png" alt="">"#);
        assert_eq!(html(r#"<rref type="image">pic</rref>"#), r#"<img class="stardict-picture" src="pic" alt="">"#);
        assert_eq!(
            html("<rref>cat.WAV</rref>"),
            r#"<a class="stardict-sound" href="sound://cat.WAV" title="cat.WAV">🔊</a>"#
        );
        assert_eq!(
            html(r#"<rref type="sound">meow</rref>"#),
            r#"<a class="stardict-sound" href="sound://meow" title="meow">🔊</a>"#
        );
        assert_eq!(html("<rref>clip.mpg</rref>"), r#"<video class="stardict-video" src="clip.mpg" controls></video>"#);
        assert_eq!(html("<rref>notes.pdf</rref>"), r#"<span class="stardict-file">notes.pdf</span>"#);
    }

    #[test]
    fn newer_xdxf_tags_are_spans_with_a_class() {
        assert_eq!(
            html(r#"<def freq="1"><gr>n.</gr> <deftext>a pet</deftext> <sr><kref>dog</kref></sr> <etm>Latin</etm></def>"#),
            concat!(
                r#"<span class="xdxf-def"><span class="xdxf-gr">n.</span> <span class="xdxf-deftext">a pet</span> "#,
                r#"<span class="xdxf-sr"><a class="xdxf-kref" href="entry://dog">dog</a></span> "#,
                r#"<span class="xdxf-etm">Latin</span></span>"#,
            )
        );
        assert_eq!(
            html("<ex><ex_orig>a</ex_orig> <ex_tran>b</ex_tran></ex> <categ>c</categ> <mrkd>d</mrkd> <di>e</di>"),
            concat!(
                r#"<span class="xdxf-ex"><span class="xdxf-ex_orig">a</span> <span class="xdxf-ex_tran">b</span></span> "#,
                r#"<span class="xdxf-categ">c</span> <span class="xdxf-mrkd">d</span> <span class="xdxf-di">e</span>"#,
            )
        );
    }

    #[test]
    fn an_unknown_tag_is_unwrapped_with_its_text_kept() {
        assert_eq!(html(r#"<ar><foo bar="1">text</foo> <script>x</script><nu />y</ar>"#), "text xy");
    }

    #[test]
    fn a_less_than_sign_that_starts_no_tag_is_text() {
        assert_eq!(html("1 < 2 <> <3 <!-- note --> a<"), "1 &lt; 2 &lt;&gt; &lt;3  a&lt;");
        assert_eq!(html(r#"<c c="unclosed>x"#), r#"&lt;c c=&quot;unclosed&gt;x"#);
    }

    #[test]
    fn tags_left_open_are_closed() {
        assert_eq!(
            html("<k>cat\n<blockquote><b>bold <tr>kæt"),
            r#"<div class="xdxf-k">cat<br><blockquote class="xdxf-blockquote"><b>bold <span class="xdxf-tr">[kæt]</span></b></blockquote></div>"#
        );
        assert_eq!(html("<kref>dog"), r#"<a class="xdxf-kref" href="entry://dog">dog</a>"#);
    }

    #[test]
    fn a_stray_end_tag_is_dropped() {
        assert_eq!(html("a</b>b</kref>c</foo>"), "abc");
    }

    #[test]
    fn misnested_tags_are_closed_in_order_and_inline_ones_reopened() {
        assert_eq!(html("<b>a<i>b</b>c</i>d"), "<b>a<i>b</i></b><i>c</i>d");
        assert_eq!(
            html("<blockquote><c>a</blockquote>b</c>"),
            r#"<blockquote class="xdxf-blockquote"><span class="xdxf-c">a</span></blockquote><span class="xdxf-c">b</span>"#
        );
        assert_eq!(
            html("<kref>a<b>b</kref>c</b>"),
            r#"<a class="xdxf-kref" href="entry://ab">a<b>b</b></a><b>c</b>"#
        );
    }
}

