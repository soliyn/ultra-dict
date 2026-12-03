//! Reads ABBYY Lingvo DSL dictionaries and renders their cards as HTML.
//!
//! A DSL file is text: `#` header lines, then cards. A card is one or more
//! unindented headword lines followed by its body, the lines indented with
//! a tab or spaces. Cards are found by the byte offset of their first
//! headword line, so one can be read without reading the rest of the file.

mod abbreviations;
mod dictzip;
mod encoding;
mod headword;
mod lines;
mod markup;
mod source;

use std::fmt;
use std::io;
use std::path::Path;

use encoding::TextEncoding;
use lines::{Line, Lines};
use source::Source;

pub use abbreviations::Abbreviations;
pub use headword::{MAX_FORMS, headword_display, headword_forms};
pub use markup::{body_to_html, body_to_html_with};

/// The stylesheet for the HTML that [`Dictionary::card_html`] and
/// [`body_to_html`] write, with light and dark variants.
pub const STYLESHEET: &str = include_str!("dsl.css");

/// The most of an annotation file [`read_annotation`] reads.
const MAX_ANNOTATION: u64 = 1024 * 1024;

/// The text of a dictionary's annotation file (`<name>.ann`), in whichever
/// encoding it is (detected as for a dictionary), without its `#` directive
/// lines and outer blank lines. Plain text, not markup.
pub fn read_annotation(path: &Path) -> Result<String, Error> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path)?.take(MAX_ANNOTATION).read_to_end(&mut bytes)?;
    let (encoding, bom) = encoding::detect(&bytes);
    let text = encoding.decode(&bytes[bom as usize..]);
    let lines: Vec<&str> = text.lines().map(|line| line.trim_end()).filter(|line| !line.starts_with('#')).collect();
    Ok(lines.join("\n").trim_matches('\n').to_owned())
}

/// What the `#` header lines declare. `None` for what's absent.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Header {
    /// `#NAME`, the dictionary's title.
    pub name: Option<String>,
    /// `#INDEX_LANGUAGE`, the language of the headwords.
    pub index_language: Option<String>,
    /// `#CONTENTS_LANGUAGE`, the language of the articles.
    pub contents_language: Option<String>,
    /// `#ICON_FILE`, the dictionary's icon, relative to its folder.
    pub icon_file: Option<String>,
    /// `#SOUND_DICTIONARY`, the sound archive (`.lsa`) the dictionary's
    /// sounds are in, by its file name without extension.
    pub sound_dictionary: Option<String>,
}

/// A headword and the card (or subentry) it belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Headword {
    /// One form the headword is looked up by ([`headword_forms`]).
    pub text: String,
    /// Byte offset of the card's first headword line, or of a subentry's
    /// `@` line, for [`Dictionary::card_html`].
    pub offset: u64,
}

/// Why a DSL file could not be read.
#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    /// A file this crate doesn't read, e.g. an unsupported encoding.
    Unsupported(String),
    /// No card starts at this offset.
    NoSuchCard(u64),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => e.fmt(f),
            Self::Unsupported(what) => f.write_str(what),
            Self::NoSuchCard(offset) => write!(f, "no card at byte {offset}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

/// How much of the start of a file encoding detection looks at.
const ENCODING_SAMPLE: usize = 64 * 1024;

/// Rough size of one card in bytes, for [`Dictionary::estimated_card_count`].
const AVERAGE_CARD_BYTES: u64 = 700;

/// An opened DSL file. Opening reads only the header.
#[derive(Debug)]
pub struct Dictionary {
    source: Source,
    encoding: TextEncoding,
    header: Header,
    /// Offset of the first line after the header.
    cards_start: u64,
    len: u64,
}

impl Dictionary {
    pub fn open(path: &Path) -> Result<Self, Error> {
        let source = Source::open(path)?;
        let len = source.len();
        let (encoding, bom) = encoding::detect(&source.read_at(0, ENCODING_SAMPLE)?);
        let mut header = Header::default();
        let mut lines = Lines::new(source.reader_at(bom)?, encoding, bom);
        let mut cards_start = len;
        while let Some(Line { offset, text }) = lines.next_line()? {
            let Some(directive) = text.strip_prefix('#') else {
                cards_start = offset;
                break;
            };
            let (key, value) = directive.split_once(char::is_whitespace).unwrap_or((directive, ""));
            let value = value.trim().trim_matches('"').to_owned();
            match key {
                "NAME" => header.name = Some(value),
                "INDEX_LANGUAGE" => header.index_language = Some(value),
                "CONTENTS_LANGUAGE" => header.contents_language = Some(value),
                "ICON_FILE" => header.icon_file = Some(value),
                "SOUND_DICTIONARY" => header.sound_dictionary = Some(value),
                _ => {}
            }
        }
        drop(lines);
        Ok(Self { source, encoding, header, cards_start, len })
    }

    pub fn header(&self) -> &Header {
        &self.header
    }

    /// The text encoding of the file, e.g. `"UTF-16LE"` or `"windows-1251"`.
    pub fn encoding(&self) -> &'static str {
        self.encoding.name()
    }

    /// Whether the file is gzip-compressed (`.dsl.dz`), dictzip or not.
    pub fn is_compressed(&self) -> bool {
        self.source.is_compressed()
    }

    /// About how many cards the file holds, from its size, for progress
    /// reporting. Never zero for a file with any cards.
    pub fn estimated_card_count(&self) -> u64 {
        self.len.saturating_sub(self.cards_start).div_ceil(AVERAGE_CARD_BYTES)
    }

    /// Every headword in file order, read in one pass over the file: each
    /// form ([`headword_forms`]) of each headword line, with its card's
    /// offset, and of each `@` subentry, with the subentry's own offset.
    pub fn headwords(&self) -> Result<impl Iterator<Item = Result<Headword, Error>> + '_, Error> {
        let mut lines = self.lines_from(self.cards_start)?;
        let mut card = None;
        let mut pending = std::collections::VecDeque::new();
        Ok(std::iter::from_fn(move || {
            loop {
                if let Some(headword) = pending.pop_front() {
                    return Some(Ok(headword));
                }
                let line = match lines.next_line() {
                    Ok(Some(line)) => line,
                    Ok(None) => return None,
                    Err(e) => return Some(Err(e.into())),
                };
                let (text, offset) = match kind(&line.text) {
                    LineKind::Headword => (line.text.as_str(), *card.get_or_insert(line.offset)),
                    LineKind::Body => {
                        card = None;
                        match subentry_headword(&line.text) {
                            Some(text) => (text, line.offset),
                            None => continue,
                        }
                    }
                    LineKind::Empty => continue,
                };
                pending.extend(headword_forms(text).into_iter().map(|text| Headword { text, offset }));
            }
        }))
    }

    /// The card or subentry at `offset` as HTML: its headword as a heading
    /// ([`headword_display`]), then its body. A card's body leaves out its
    /// subentries. The [`STYLESHEET`] styles it.
    pub fn card_html(&self, offset: u64) -> Result<String, Error> {
        self.card_html_with(offset, &Abbreviations::default())
    }

    /// [`card_html`](Self::card_html), with `[p]` labels explained by
    /// `abbreviations` in tooltips.
    pub fn card_html_with(&self, offset: u64, abbreviations: &Abbreviations) -> Result<String, Error> {
        let not_a_card = || Error::NoSuchCard(offset);
        // A card starts a line: the first after the header, or one after a
        // line feed.
        if offset < self.cards_start
            || !offset.is_multiple_of(self.encoding.unit() as u64)
            || offset != self.cards_start && !self.line_ended(offset)?
        {
            return Err(not_a_card());
        }
        let mut lines = self.lines_from(offset)?;
        let first = lines.next_line()?.ok_or_else(not_a_card)?;
        let (heading, subentry) = match kind(&first.text) {
            LineKind::Headword => (first.text.as_str(), false),
            LineKind::Body => (subentry_headword(&first.text).ok_or_else(not_a_card)?, true),
            LineKind::Empty => return Err(not_a_card()),
        };
        let mut html = String::from(r#"<div class="dsl-headword">"#);
        markup::push_text(&mut html, &headword_display(heading));
        html.push_str("</div>");
        let mut body = String::new();
        let mut in_body = subentry;
        let mut in_subentry = false;
        while let Some(line) = lines.next_line()? {
            match kind(&line.text) {
                LineKind::Headword if in_body => break,
                LineKind::Headword | LineKind::Empty => {}
                LineKind::Body => {
                    in_body = true;
                    let is_marker = line.text.trim_start().starts_with('@');
                    if subentry && is_marker {
                        break;
                    }
                    if is_marker {
                        in_subentry = subentry_headword(&line.text).is_some();
                    } else if !in_subentry {
                        body.push_str(&line.text);
                        body.push('\n');
                    }
                }
            }
        }
        html.push_str(&body_to_html_with(&body, &|label| abbreviations.get(label).map(str::to_owned)));
        Ok(html)
    }

    fn lines_from(&self, offset: u64) -> Result<Lines<Box<dyn io::BufRead + '_>>, Error> {
        Ok(Lines::new(self.source.reader_at(offset)?, self.encoding, offset))
    }

    /// Whether a line feed ends just before `offset`.
    fn line_ended(&self, offset: u64) -> Result<bool, Error> {
        let line_feed = self.encoding.line_feed();
        let Some(start) = offset.checked_sub(line_feed.len() as u64) else {
            return Ok(false);
        };
        Ok(self.source.read_at(start, line_feed.len())? == line_feed)
    }
}

#[derive(Debug, PartialEq, Eq)]
enum LineKind {
    Headword,
    Body,
    Empty,
}

fn kind(line: &str) -> LineKind {
    match line.chars().next() {
        None => LineKind::Empty,
        Some(' ' | '\t') if line.trim().is_empty() => LineKind::Empty,
        Some(' ' | '\t') => LineKind::Body,
        Some(_) => LineKind::Headword,
    }
}

/// The headword of a body line that opens a subentry (`@ headword`), or
/// `None` for any other line, the lone `@` that closes one included.
fn subentry_headword(line: &str) -> Option<&str> {
    let headword = line.trim().strip_prefix('@')?.trim();
    (!headword.is_empty()).then_some(headword)
}
