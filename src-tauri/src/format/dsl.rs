//! ABBYY Lingvo DSL dictionaries, through the `dsl` crate.
//!
//! This is the only file that uses that crate; its types and errors stay
//! here.

use std::path::Path;

use super::{Dictionary, EntryLocator, FileDetails, Format, FormatError, Headword, Metadata, display_title};

pub(super) struct Dsl;

impl Format for Dsl {
    fn name(&self) -> &'static str {
        "DSL"
    }

    fn suffixes(&self) -> &'static [&'static str] {
        &["dsl", "dsl.dz"]
    }

    fn open(&self, path: &Path) -> Result<Box<dyn Dictionary>, FormatError> {
        let dsl = dsl::Dictionary::open(path).map_err(convert_error)?;
        let metadata = Metadata {
            title: display_title(dsl.header().name.as_deref(), path),
            description: None,
            details: FileDetails {
                format: if dsl.is_compressed() { "DSL (dictzip)" } else { "DSL" }.to_owned(),
                encoding: Some(dsl.encoding().to_owned()),
                ..FileDetails::default()
            },
        };
        Ok(Box::new(DslDictionary { dsl, metadata }))
    }
}

struct DslDictionary {
    dsl: dsl::Dictionary,
    metadata: Metadata,
}

impl Dictionary for DslDictionary {
    fn metadata(&self) -> &Metadata {
        &self.metadata
    }

    fn headword_count(&self) -> u64 {
        self.dsl.estimated_card_count()
    }

    fn headwords(&self) -> Box<dyn Iterator<Item = Result<Headword, FormatError>> + '_> {
        match self.dsl.headwords() {
            Ok(headwords) => Box::new(headwords.map(|headword| {
                let headword = headword.map_err(convert_error)?;
                Ok(Headword { text: headword.text, locator: EntryLocator::from_raw(headword.card_offset) })
            })),
            Err(e) => Box::new(std::iter::once(Err(convert_error(e)))),
        }
    }

    fn entry(&self, locator: EntryLocator) -> Result<String, FormatError> {
        let card = self.dsl.card_html(locator.to_raw()).map_err(convert_error)?;
        Ok(format!("<style>{}</style>{card}", dsl::STYLESHEET))
    }

    fn resource(&self, _path: &str) -> Result<Option<Vec<u8>>, FormatError> {
        Ok(None)
    }
}

fn convert_error(error: dsl::Error) -> FormatError {
    match error {
        dsl::Error::Io(e) => FormatError::Io(e),
        dsl::Error::Unsupported(what) => FormatError::Unsupported(what),
        dsl::Error::NoSuchCard(offset) => FormatError::NoSuchEntry(EntryLocator::from_raw(offset)),
    }
}
