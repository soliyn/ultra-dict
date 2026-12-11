//! The `.ifo` file: a magic line, then `key=value` lines.

use crate::Error;

/// The first line of a dictionary's `.ifo` file. Tree dictionaries and
/// resource databases share the syntax under other magic lines.
const MAGIC: &str = "StarDict's dict ifo file";

/// The most bytes a file's start needs for [`starts_with_magic`]: a BOM,
/// the magic and a line end.
pub(crate) const MAGIC_LINE_MAX: usize = 3 + MAGIC.len() + 1;

/// Whether `start`, a file's first bytes (at least [`MAGIC_LINE_MAX`] of
/// them, if it has that many), is a whole magic line, after an optional
/// BOM.
pub(crate) fn starts_with_magic(start: &[u8]) -> bool {
    let start = start.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(start);
    start
        .strip_prefix(MAGIC.as_bytes())
        .is_some_and(|rest| matches!(rest.first(), None | Some(b'\r' | b'\n')))
}

/// What a `.ifo` file declares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Info {
    /// Every `key=value` line in file order, the first of a repeated key
    /// only.
    entries: Vec<(String, String)>,
}

impl Info {
    /// Parses a `.ifo` file's bytes: an optional UTF-8 BOM, the magic line,
    /// then `key=value` lines ended by LF, CRLF or CR (the last one may be
    /// unended). Keys and values are trimmed of spaces and tabs, and split
    /// at the first `=`; lines without one are skipped. Invalid UTF-8
    /// becomes U+FFFD. An empty file is [`Error::EmptyIfo`].
    pub fn parse(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.is_empty() {
            return Err(Error::EmptyIfo);
        }
        let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
        let text = String::from_utf8_lossy(bytes);
        let rest = text.strip_prefix(MAGIC).ok_or(Error::NotStarDict)?;
        let rest = rest
            .strip_prefix("\r\n")
            .or_else(|| rest.strip_prefix('\n'))
            .or_else(|| rest.strip_prefix('\r'))
            .ok_or(Error::NotStarDict)?;
        let mut entries: Vec<(String, String)> = Vec::new();
        for line in rest.split(['\r', '\n']) {
            let Some((key, value)) = line.split_once('=') else { continue };
            let key = key.trim_matches([' ', '\t']);
            if !entries.iter().any(|(k, _)| k == key) {
                entries.push((key.to_owned(), value.trim_matches([' ', '\t']).to_owned()));
            }
        }
        Ok(Self { entries })
    }

    /// The value of `key`, as written.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }

    pub fn version(&self) -> Option<&str> {
        self.get("version")
    }

    /// The dictionary's title.
    pub fn bookname(&self) -> Option<&str> {
        self.get("bookname")
    }

    /// The number of `.idx` records it declares.
    pub fn word_count(&self) -> Option<u64> {
        self.get("wordcount")?.parse().ok()
    }

    /// The content types every article holds, in order, if they all hold
    /// the same (`m` for plain text). An empty value counts as none.
    pub fn same_type_sequence(&self) -> Option<&str> {
        self.get("sametypesequence").filter(|types| !types.is_empty())
    }
}
