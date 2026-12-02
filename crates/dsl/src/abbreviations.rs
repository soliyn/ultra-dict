//! A dictionary's abbreviations file (`<name>_abrv.dsl`): a DSL file whose
//! headwords are the labels its `[p]` tags use, and whose bodies say what
//! they mean.

use std::collections::HashMap;
use std::path::Path;

use crate::{Dictionary, Error, LineKind, headword_forms, kind, markup};

/// What each label means.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Abbreviations(HashMap<String, String>);

impl Abbreviations {
    /// Reads the abbreviations file at `path`, in any encoding or
    /// compression a DSL dictionary may have.
    pub fn open(path: &Path) -> Result<Self, Error> {
        let dict = Dictionary::open(path)?;
        let mut lines = dict.lines_from(dict.cards_start)?;
        let mut map = HashMap::new();
        let mut labels: Vec<String> = Vec::new();
        let mut meaning = String::new();
        let mut in_body = false;
        let mut flush = |labels: &mut Vec<String>, meaning: &mut String| {
            let text = meaning.split_whitespace().collect::<Vec<_>>().join(" ");
            for label in labels.drain(..) {
                if !text.is_empty() {
                    map.entry(label).or_insert_with(|| text.clone());
                }
            }
            meaning.clear();
        };
        while let Some(line) = lines.next_line()? {
            match kind(&line.text) {
                LineKind::Headword => {
                    if in_body {
                        flush(&mut labels, &mut meaning);
                        in_body = false;
                    }
                    labels.extend(headword_forms(&line.text));
                }
                LineKind::Body => {
                    in_body = true;
                    meaning.push_str(&markup::plain_text(&markup::strip_comments(&line.text)));
                    meaning.push(' ');
                }
                LineKind::Empty => {}
            }
        }
        flush(&mut labels, &mut meaning);
        Ok(Self(map))
    }

    /// What `label` means, if the file says.
    pub fn get(&self, label: &str) -> Option<&str> {
        self.0.get(label).map(String::as_str)
    }
}
