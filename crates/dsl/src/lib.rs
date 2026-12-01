//! Reads ABBYY Lingvo DSL dictionaries and renders their cards as HTML.
//!
//! A DSL file is text: `#` header lines, then cards. A card is one or more
//! unindented headword lines followed by its body, the lines indented with
//! a tab or spaces. Cards are found by the byte offset of their first
//! headword line, so one can be read without reading the rest of the file.

mod lines;
mod markup;

use std::fmt;
use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use lines::{Line, Lines};

pub use markup::body_to_html;

/// The stylesheet for the HTML that [`Dictionary::card_html`] and
/// [`body_to_html`] write, with light and dark variants.
pub const STYLESHEET: &str = include_str!("dsl.css");

/// What the `#` header lines declare. `None` for what's absent.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Header {
    /// `#NAME`, the dictionary's title.
    pub name: Option<String>,
    /// `#INDEX_LANGUAGE`, the language of the headwords.
    pub index_language: Option<String>,
    /// `#CONTENTS_LANGUAGE`, the language of the articles.
    pub contents_language: Option<String>,
}

/// A headword and the card it belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Headword {
    /// The headword as it is looked up: escapes resolved, outer spaces
    /// trimmed.
    pub text: String,
    /// Byte offset of the card's first headword line, for
    /// [`Dictionary::card_html`].
    pub card_offset: u64,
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

/// Byte-order mark of UTF-16LE, the encoding ABBYY Lingvo writes.
const UTF16LE_BOM: [u8; 2] = [0xFF, 0xFE];

/// Rough size of one card in bytes, for [`Dictionary::estimated_card_count`].
const AVERAGE_CARD_BYTES: u64 = 700;

/// An opened DSL file. Opening reads only the header.
#[derive(Debug)]
pub struct Dictionary {
    path: PathBuf,
    header: Header,
    /// Offset of the first line after the header.
    cards_start: u64,
    len: u64,
}

impl Dictionary {
    pub fn open(path: &Path) -> Result<Self, Error> {
        let mut file = File::open(path)?;
        let len = file.metadata()?.len();
        let mut bom = [0u8; 2];
        if file.read(&mut bom)? < 2 || bom != UTF16LE_BOM {
            return Err(Error::Unsupported("only UTF-16LE DSL files are supported".to_owned()));
        }
        let mut header = Header::default();
        let mut lines = Lines::new(BufReader::new(file), 2);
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
                _ => {}
            }
        }
        Ok(Self { path: path.to_owned(), header, cards_start, len })
    }

    pub fn header(&self) -> &Header {
        &self.header
    }

    /// The text encoding of the file.
    pub fn encoding(&self) -> &'static str {
        "UTF-16LE"
    }

    /// About how many cards the file holds, from its size, for progress
    /// reporting. Never zero for a file with any cards.
    pub fn estimated_card_count(&self) -> u64 {
        (self.len - self.cards_start).div_ceil(AVERAGE_CARD_BYTES)
    }

    /// Every headword in file order, read in one pass over the file.
    pub fn headwords(&self) -> Result<impl Iterator<Item = Result<Headword, Error>> + '_, Error> {
        let mut lines = self.lines_from(self.cards_start)?;
        let mut card = None;
        Ok(std::iter::from_fn(move || {
            loop {
                let line = match lines.next_line() {
                    Ok(Some(line)) => line,
                    Ok(None) => return None,
                    Err(e) => return Some(Err(e.into())),
                };
                match kind(&line.text) {
                    LineKind::Headword => {
                        let card = *card.get_or_insert(line.offset);
                        return Some(Ok(Headword { text: headword_text(&line.text), card_offset: card }));
                    }
                    LineKind::Body => card = None,
                    LineKind::Empty => {}
                }
            }
        }))
    }

    /// The card at `offset` as HTML: its headword as a heading, then its
    /// body. The [`STYLESHEET`] styles it.
    pub fn card_html(&self, offset: u64) -> Result<String, Error> {
        let not_a_card = || Error::NoSuchCard(offset);
        // A card starts a line: the first after the header, or one after a
        // line feed.
        if offset < self.cards_start
            || offset >= self.len
            || offset % 2 == 1
            || offset != self.cards_start && !line_ended(&self.path, offset)?
        {
            return Err(not_a_card());
        }
        let mut lines = self.lines_from(offset)?;
        let first = lines.next_line()?.ok_or_else(not_a_card)?;
        if kind(&first.text) != LineKind::Headword {
            return Err(not_a_card());
        }
        let mut html = String::from(r#"<div class="dsl-headword">"#);
        markup::push_text(&mut html, &headword_text(&first.text));
        html.push_str("</div>");
        let mut body = String::new();
        let mut in_body = false;
        while let Some(line) = lines.next_line()? {
            match kind(&line.text) {
                LineKind::Headword if in_body => break,
                LineKind::Headword | LineKind::Empty => {}
                LineKind::Body => {
                    in_body = true;
                    body.push_str(&line.text);
                    body.push('\n');
                }
            }
        }
        html.push_str(&body_to_html(&body));
        Ok(html)
    }

    fn lines_from(&self, offset: u64) -> Result<Lines<BufReader<File>>, Error> {
        let mut file = File::open(&self.path)?;
        file.seek(SeekFrom::Start(offset))?;
        Ok(Lines::new(BufReader::new(file), offset))
    }
}

/// Whether the two bytes before `offset` are a line feed.
fn line_ended(path: &Path, offset: u64) -> Result<bool, Error> {
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(offset - 2))?;
    let mut unit = [0u8; 2];
    file.read_exact(&mut unit)?;
    Ok(unit == [0x0A, 0x00])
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

/// A headword line as it is looked up: escapes resolved, trimmed.
fn headword_text(line: &str) -> String {
    let mut text = String::with_capacity(line.len());
    let mut chars = line.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => text.push(chars.next().unwrap_or('\\')),
            _ => text.push(ch),
        }
    }
    text.trim().to_owned()
}
