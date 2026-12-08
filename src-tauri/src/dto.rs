//! Serializable shapes that reach the frontend both from commands and in
//! events, so neither the commands nor the windows sending the events own
//! them.

use serde::Serialize;

use crate::library;

/// One dictionary's part of an article (the `article` command's
/// [`Article`](crate::commands::Article), the hover popup's
/// [`PopupArticle`](crate::hover::popup::PopupArticle)): either `entries` (raw HTML, in
/// file order) or `error`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArticleSection {
    pub dictionary_id: i64,
    pub dictionary_title: String,
    /// Whether the dictionary's JavaScript may run in its frame.
    pub allow_scripts: bool,
    /// The headword whose entries are shown, when the one looked up
    /// redirects there (`went` -> `go`).
    pub redirect: Option<String>,
    pub entries: Vec<String>,
    pub error: Option<String>,
}

impl From<library::ArticleSection> for ArticleSection {
    fn from(section: library::ArticleSection) -> Self {
        let (entries, error) = match section.entries {
            Ok(entries) => (entries, None),
            Err(message) => (Vec::new(), Some(message)),
        };
        Self {
            dictionary_id: section.dictionary_id.to_raw(),
            dictionary_title: section.dictionary_title,
            allow_scripts: section.allow_scripts,
            redirect: section.redirect,
            entries,
            error,
        }
    }
}
