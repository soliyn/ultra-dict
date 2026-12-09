//! What a book declares about itself beyond its title: the EXTH records
//! for its authors, publishers, description, creator tool and languages,
//! and record 0's locale codes for the languages.

use crate::u32_at;

/// EXTH 100 and 101: an author, a publisher (each may repeat).
const AUTHOR: u32 = 100;
const PUBLISHER: u32 = 101;
/// EXTH 103: the description.
const DESCRIPTION: u32 = 103;
/// EXTH 204 to 207: the creator software's id and its major, minor and
/// build version numbers.
const CREATOR_SOFTWARE: u32 = 204;
const CREATOR_MAJOR: u32 = 205;
const CREATOR_MINOR: u32 = 206;
const CREATOR_BUILD: u32 = 207;
/// EXTH 535: the creator's build tag.
const CREATOR_BUILD_TAG: u32 = 535;
/// EXTH 531 and 532: the dictionary's input and output language.
const INPUT_LANGUAGE: u32 = 531;
const OUTPUT_LANGUAGE: u32 = 532;

#[derive(Default)]
pub(crate) struct Info {
    pub authors: Vec<String>,
    pub publishers: Vec<String>,
    pub description: Option<String>,
    pub creator: Option<String>,
    pub input_language: Option<String>,
    pub output_language: Option<String>,
}

impl Info {
    /// The metadata in the EXTH `records` (as (type, data)) and record 0's
    /// input and output `locales`, strings decoded by `decode`. Empty
    /// strings count as absent.
    pub fn read(records: &[(u32, &[u8])], locales: (u32, u32), decode: &dyn Fn(&[u8]) -> String) -> Self {
        let strings = |kind: u32| -> Vec<String> {
            records
                .iter()
                .filter(|(k, _)| *k == kind)
                .map(|(_, data)| decode(data).trim().to_owned())
                .filter(|s| !s.is_empty())
                .collect()
        };
        let string = |kind: u32| strings(kind).into_iter().next();
        let number = |kind: u32| records.iter().find(|(k, _)| *k == kind).and_then(|(_, data)| u32_at(data, 0));
        let version = match (number(CREATOR_MAJOR), number(CREATOR_MINOR), number(CREATOR_BUILD)) {
            (Some(major), Some(minor), Some(build)) => Some(format!("{major}.{minor}.{build}")),
            (Some(major), Some(minor), None) => Some(format!("{major}.{minor}")),
            (Some(major), None, _) => Some(major.to_string()),
            _ => None,
        };
        Self {
            authors: strings(AUTHOR),
            publishers: strings(PUBLISHER),
            description: string(DESCRIPTION),
            creator: creator(number(CREATOR_SOFTWARE), version, string(CREATOR_BUILD_TAG)),
            input_language: string(INPUT_LANGUAGE).or_else(|| locale(locales.0)),
            output_language: string(OUTPUT_LANGUAGE).or_else(|| locale(locales.1)),
        }
    }
}

/// The creator tool, e.g. "kindlegen (Windows) 2.9.0, build 0730-890adc2".
/// The software ids are libmobi's (`tools/common.c`, `print_summary`).
fn creator(software: Option<u32>, version: Option<String>, build_tag: Option<String>) -> Option<String> {
    let name = software.map(|id| match id {
        0 => "Mobipocket reader".to_owned(),
        1 | 101 => "mobigen".to_owned(),
        2 => "Mobipocket Creator".to_owned(),
        200 => "kindlegen (Windows)".to_owned(),
        201 => "kindlegen (Linux)".to_owned(),
        202 => "kindlegen (Mac)".to_owned(),
        id => format!("creator {id}"),
    });
    let named = match (name, version) {
        (Some(name), Some(version)) => Some(format!("{name} {version}")),
        (name, version) => name.or(version),
    };
    match (named, build_tag) {
        (Some(named), Some(tag)) => Some(format!("{named}, build {tag}")),
        (Some(named), None) => Some(named),
        (None, tag) => tag.map(|tag| format!("build {tag}")),
    }
}

/// A record 0 locale code as a language code: its low byte is the Windows
/// primary language id (the sublanguage is ignored). Zero is none; an id
/// not listed is given as the number.
fn locale(code: u32) -> Option<String> {
    if code == 0 {
        return None;
    }
    let language = match code & 0xFF {
        0x01 => "ar",
        0x02 => "bg",
        0x03 => "ca",
        0x04 => "zh",
        0x05 => "cs",
        0x06 => "da",
        0x07 => "de",
        0x08 => "el",
        0x09 => "en",
        0x0A => "es",
        0x0B => "fi",
        0x0C => "fr",
        0x0D => "he",
        0x0E => "hu",
        0x0F => "is",
        0x10 => "it",
        0x11 => "ja",
        0x12 => "ko",
        0x13 => "nl",
        0x14 => "no",
        0x15 => "pl",
        0x16 => "pt",
        0x17 => "rm",
        0x18 => "ro",
        0x19 => "ru",
        0x1A => "hr",
        0x1B => "sk",
        0x1C => "sq",
        0x1D => "sv",
        0x1E => "th",
        0x1F => "tr",
        0x20 => "ur",
        0x21 => "id",
        0x22 => "uk",
        0x23 => "be",
        0x24 => "sl",
        0x25 => "et",
        0x26 => "lv",
        0x27 => "lt",
        0x29 => "fa",
        0x2A => "vi",
        0x2B => "hy",
        0x2C => "az",
        0x2D => "eu",
        0x2F => "mk",
        0x36 => "af",
        0x37 => "ka",
        0x38 => "fo",
        0x39 => "hi",
        0x3A => "mt",
        0x3E => "ms",
        0x3F => "kk",
        0x41 => "sw",
        0x43 => "uz",
        0x45 => "bn",
        0x46 => "pa",
        0x47 => "gu",
        0x49 => "ta",
        0x4A => "te",
        0x4B => "kn",
        0x4C => "ml",
        0x4E => "mr",
        0x56 => "gl",
        _ => return Some(format!("locale {code:#x}")),
    };
    Some(language.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn creator_of(software: u32) -> Option<String> {
        let id = software.to_be_bytes();
        let major = 6u32.to_be_bytes();
        let records = [(CREATOR_SOFTWARE, &id[..]), (CREATOR_MAJOR, &major[..])];
        Info::read(&records, (0, 0), &|b| String::from_utf8_lossy(b).into_owned()).creator
    }

    #[test]
    fn every_creator_id_libmobi_names_is_named() {
        assert_eq!(creator_of(0).as_deref(), Some("Mobipocket reader 6"));
        assert_eq!(creator_of(1).as_deref(), Some("mobigen 6"));
        assert_eq!(creator_of(101).as_deref(), Some("mobigen 6"));
        assert_eq!(creator_of(2).as_deref(), Some("Mobipocket Creator 6"));
        assert_eq!(creator_of(7).as_deref(), Some("creator 7 6"));
    }
}
