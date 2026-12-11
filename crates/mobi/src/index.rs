//! INDX indexes (a meta record with TAGX and ORDT, then data records with
//! IDXT) and the orthographic index read from one.

use crate::pdb::Reader;
use crate::{Article, Error, OrthEntry, corrupt, u16_at, u32_at};

/// Key encoding 65002: each key unit indexes the ORDT2 table.
const ORDT_KEYS: u32 = 65002;
/// Key encodings 65001 and 1252: UTF-8 and Windows-1252 text.
const TEXT_KEYS: [u32; 2] = [crate::encoding::UTF8, crate::encoding::CP1252];

/// Orthographic index tags: the article's start and length, and its
/// inflection groups.
const TAG_START: u8 = 1;
const TAG_LENGTH: u8 = 2;
const TAG_INFLECTION_GROUPS: u8 = 42;
/// Orthographic index tag: the global number of the entry this one
/// redirects to.
const TAG_REDIRECT: u8 = 22;

/// Inflection index tag: a group's rules.
const TAG_RULES: u8 = 26;

/// One TAGX entry.
#[derive(Clone, Copy)]
struct Tag {
    tag: u8,
    values_per_entry: u8,
    mask: u8,
    end: bool,
}

/// One index entry: its raw key and its tags' values, in TAGX order.
struct Entry {
    key: Vec<u8>,
    tags: Vec<(u8, Vec<u64>)>,
}

impl Entry {
    fn first(&self, tag: u8) -> Option<u64> {
        self.tags.iter().find(|(t, _)| *t == tag).and_then(|(_, values)| values.first().copied())
    }

    fn all(&self, tag: u8) -> &[u64] {
        self.tags.iter().find(|(t, _)| *t == tag).map(|(_, values)| values.as_slice()).unwrap_or_default()
    }
}

/// How keys are stored.
enum Keys {
    /// Through the ORDT2 table, in units of one byte or two.
    Ordt { wide: bool, table: Vec<u16> },
    /// As text in this encoding.
    Text(u32),
    /// Another encoding, by its code.
    Other(u32),
}

/// The orthographic index starting at record `first`, and each entry's
/// inflection groups (global entry numbers in the inflection index).
pub(crate) fn read_orth(records: &mut Reader<'_>, first: usize) -> Result<(Vec<OrthEntry>, Vec<Vec<u64>>), Error> {
    let meta = records.read(first)?;
    let (tags, control_bytes, keys, data_records) = read_meta(&meta)?;
    if let Keys::Other(code) = keys {
        return Err(Error::Unsupported(format!("index key encoding {code} isn't supported yet")));
    }
    if !tags.iter().any(|t| t.tag == TAG_LENGTH && !t.end) {
        return Err(corrupt("the headword index has no article lengths"));
    }
    let mut out = Vec::new();
    let mut groups = Vec::new();
    for n in 1..=data_records {
        let record = records.read(first + n)?;
        for entry in read_entries(&record, &tags, control_bytes)? {
            groups.push(entry.all(TAG_INFLECTION_GROUPS).to_vec());
            let key = decode_key(&keys, &entry.key);
            let article = match (entry.first(TAG_START), entry.first(TAG_LENGTH)) {
                (Some(start), Some(length)) => Some(Article {
                    start: u32::try_from(start).map_err(|_| corrupt("an article starts too far into the text"))?,
                    length: u32::try_from(length).map_err(|_| corrupt("an article is too long"))?,
                }),
                _ => None,
            };
            // A number past `u32` points outside the index as surely as any.
            let redirect = entry.first(TAG_REDIRECT).map(|n| u32::try_from(n).unwrap_or(u32::MAX));
            out.push(OrthEntry { key, article, redirect });
        }
    }
    Ok((out, groups))
}

/// An inflection index: its entries' raw keys (a rule entry's key is the
/// rule) and rule numbers (a group entry's tag 26), in index order.
pub(crate) struct InflectionIndex {
    /// The key encoding: the encoding the rules' characters are in.
    pub code: u32,
    pub entries: Vec<(Vec<u8>, Vec<u64>)>,
}

/// The inflection index starting at record `first`, or `None` if it isn't
/// in the scheme with rule numbers in tag 26 (the older one isn't read).
pub(crate) fn read_inflections(records: &mut Reader<'_>, first: usize) -> Result<Option<InflectionIndex>, Error> {
    let meta = records.read(first)?;
    let (tags, control_bytes, keys, data_records) = read_meta(&meta)?;
    if !tags.iter().any(|t| t.tag == TAG_RULES && !t.end) {
        return Ok(None);
    }
    let code = match keys {
        Keys::Ordt { .. } => crate::encoding::UTF8,
        Keys::Text(code) | Keys::Other(code) => code,
    };
    let mut entries = Vec::new();
    for n in 1..=data_records {
        let record = records.read(first + n)?;
        for entry in read_entries(&record, &tags, control_bytes)? {
            let rules = entry.all(TAG_RULES).to_vec();
            entries.push((entry.key, rules));
        }
    }
    Ok(Some(InflectionIndex { code, entries }))
}

/// The meta record's TAGX, control byte count, key encoding and number of
/// data records.
fn read_meta(meta: &[u8]) -> Result<(Vec<Tag>, usize, Keys, usize), Error> {
    if meta.get(..4) != Some(b"INDX") {
        return Err(corrupt("the headword index has no INDX header"));
    }
    let field = |at: usize| u32_at(meta, at).ok_or_else(|| corrupt("the index header is cut short"));
    let header_length = field(4)? as usize;
    let data_records = field(24)? as usize;
    let code = field(28)?;
    let (otype, oentries, op2) = (field(0xA4)?, field(0xA8)? as usize, field(0xB0)? as usize);

    if meta.get(header_length..header_length.saturating_add(4)) != Some(b"TAGX") {
        return Err(corrupt("the index has no TAGX"));
    }
    let tagx_length = field(header_length + 4)? as usize;
    let control_bytes = field(header_length + 8)? as usize;
    let tagx = meta
        .get(header_length + 12..header_length.saturating_add(tagx_length))
        .ok_or_else(|| corrupt("the TAGX lies outside its record"))?;
    let tags = tagx
        .as_chunks::<4>()
        .0
        .iter()
        .map(|t| Tag { tag: t[0], values_per_entry: t[1], mask: t[2], end: t[3] & 1 != 0 })
        .collect();

    let keys = if code == ORDT_KEYS || oentries > 0 {
        if meta.get(op2..op2.saturating_add(4)) != Some(b"ORDT") {
            return Err(corrupt("the index's ORDT table is missing"));
        }
        let table = (0..oentries)
            .map(|i| u16_at(meta, op2 + 4 + 2 * i).ok_or_else(|| corrupt("the ORDT table lies outside its record")))
            .collect::<Result<_, _>>()?;
        Keys::Ordt { wide: otype == 0, table }
    } else if TEXT_KEYS.contains(&code) {
        Keys::Text(code)
    } else {
        Keys::Other(code)
    };
    Ok((tags, control_bytes, keys, data_records))
}

/// The entries of one data record.
fn read_entries(record: &[u8], tags: &[Tag], control_bytes: usize) -> Result<Vec<Entry>, Error> {
    if record.get(..4) != Some(b"INDX") {
        return Err(corrupt("an index record has no INDX header"));
    }
    let idxt = u32_at(record, 20).ok_or_else(|| corrupt("an index record's header is cut short"))? as usize;
    let count = u32_at(record, 24).ok_or_else(|| corrupt("an index record's header is cut short"))? as usize;
    if record.get(idxt..idxt.saturating_add(4)) != Some(b"IDXT") {
        return Err(corrupt("an index record has no IDXT"));
    }
    let mut starts = (0..count)
        .map(|i| {
            u16_at(record, idxt + 4 + 2 * i)
                .map(usize::from)
                .ok_or_else(|| corrupt("an IDXT lies outside its record"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    starts.push(idxt);
    starts
        .windows(2)
        .map(|w| {
            let bytes = record
                .get(w[0]..w[1])
                .filter(|_| w[0] < w[1])
                .ok_or_else(|| corrupt("an index entry lies outside its record"))?;
            read_entry(bytes, tags, control_bytes)
        })
        .collect()
}

/// One entry: a length byte and the key, the control bytes, then the tag
/// values.
fn read_entry(bytes: &[u8], tags: &[Tag], control_bytes: usize) -> Result<Entry, Error> {
    let damaged = || corrupt("an index entry is damaged");
    let key_length = usize::from(bytes[0]);
    let key = bytes.get(1..1 + key_length).ok_or_else(damaged)?.to_vec();
    let control_at = 1 + key_length;
    let control = bytes.get(control_at..control_at + control_bytes).ok_or_else(damaged)?;
    let mut pos = control_at + control_bytes;

    // First how many values each tag has, from the control bytes; then the
    // values, in tag order.
    enum Count {
        Values(usize),
        Bytes(usize),
    }
    let mut counts = Vec::new();
    let mut control_index = 0;
    for tag in tags {
        if tag.end {
            control_index += 1;
            continue;
        }
        let byte = *control.get(control_index).ok_or_else(damaged)?;
        let value = byte & tag.mask;
        if value == 0 {
            continue;
        }
        if value == tag.mask && tag.mask.count_ones() > 1 {
            let (bytes_of_values, used) = varint(bytes.get(pos..).unwrap_or_default()).ok_or_else(damaged)?;
            pos += used;
            counts.push((tag.tag, Count::Bytes(bytes_of_values as usize)));
        } else {
            let shifted = usize::from(value >> tag.mask.trailing_zeros());
            counts.push((tag.tag, Count::Values(shifted * usize::from(tag.values_per_entry))));
        }
    }
    let mut values = Vec::with_capacity(counts.len());
    for (tag, count) in counts {
        let mut read = Vec::new();
        match count {
            Count::Values(n) => {
                for _ in 0..n {
                    let (value, used) = varint(bytes.get(pos..).unwrap_or_default()).ok_or_else(damaged)?;
                    pos += used;
                    read.push(value);
                }
            }
            Count::Bytes(n) => {
                let end = pos.checked_add(n).filter(|&end| end <= bytes.len()).ok_or_else(damaged)?;
                while pos < end {
                    let (value, used) = varint(&bytes[pos..end]).ok_or_else(damaged)?;
                    pos += used;
                    read.push(value);
                }
            }
        }
        values.push((tag, read));
    }
    Ok(Entry { key, tags: values })
}

/// A forward varint at the start of `bytes` and the bytes it took: 7 bits a
/// byte, most significant first, the last byte marked by its high bit. At
/// most 5 bytes.
fn varint(bytes: &[u8]) -> Option<(u64, usize)> {
    let mut value = 0u64;
    for (i, &byte) in bytes.iter().enumerate().take(5) {
        value = (value << 7) | u64::from(byte & 0x7F);
        if byte & 0x80 != 0 {
            return Some((value, i + 1));
        }
    }
    None
}

/// A key's text: through the ORDT2 table, where a unit past its end stands
/// for itself, or as text; then with its ligatures restored.
fn decode_key(keys: &Keys, raw: &[u8]) -> String {
    let text = match keys {
        Keys::Text(code) | Keys::Other(code) => crate::encoding::decode(*code, raw),
        Keys::Ordt { wide, table } => {
            let map = |unit: u16| table.get(usize::from(unit)).copied().unwrap_or(unit);
            let units: Vec<u16> = if *wide {
                raw.as_chunks::<2>().0.iter().map(|&pair| map(u16::from_be_bytes(pair))).collect()
            } else {
                raw.iter().map(|&b| map(u16::from(b))).collect()
            };
            String::from_utf16_lossy(&units)
        }
    };
    restore_ligatures(&text)
}

/// Index keys spell a ligature as a control character and a letter: U+0001
/// `E` for Œ, U+0002 `e` for œ, U+0003 `E` for Æ, U+0004 `e` for æ and
/// U+0005 `s` for ß (LM `mobi_ligature_to_utf16`; the ORDT tables of
/// Collins and En-Ru hold no Æ, æ or œ, and their keys use 2, 3 and 4). LM
/// decodes them in every ORDT key, and in text keys when the index declares
/// a ligature table; we decode them in every key, as a control character
/// before that letter means nothing else. Any other control character is
/// left as it is.
fn restore_ligatures(key: &str) -> String {
    if !key.chars().any(|c| ('\u{1}'..='\u{5}').contains(&c)) {
        return key.to_owned();
    }
    let mut out = String::with_capacity(key.len());
    let mut chars = key.chars().peekable();
    while let Some(c) = chars.next() {
        let ligature = match (c, chars.peek()) {
            ('\u{1}', Some('E')) => Some('Œ'),
            ('\u{2}', Some('e')) => Some('œ'),
            ('\u{3}', Some('E')) => Some('Æ'),
            ('\u{4}', Some('e')) => Some('æ'),
            ('\u{5}', Some('s')) => Some('ß'),
            _ => None,
        };
        match ligature {
            Some(ligature) => {
                chars.next();
                out.push(ligature);
            }
            None => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ligatures_spelt_with_control_characters_are_restored() {
        assert_eq!(restore_ligatures("\u{3}Elfric"), "Ælfric");
        assert_eq!(restore_ligatures("\u{3}E"), "Æ");
        assert_eq!(restore_ligatures("C\u{4}edmon"), "Cædmon");
        assert_eq!(restore_ligatures("Sj\u{4}elland"), "Sjælland");
        assert_eq!(restore_ligatures("dés\u{2}euvré"), "désœuvré");
        assert_eq!(restore_ligatures("b\u{2}euf à la mode"), "bœuf à la mode");
        assert_eq!(restore_ligatures("\u{1}Euvre"), "Œuvre");
        assert_eq!(restore_ligatures("Stra\u{5}se"), "Straße");
    }

    #[test]
    fn other_control_characters_are_left_alone() {
        assert_eq!(restore_ligatures("plain"), "plain");
        assert_eq!(restore_ligatures("\u{3}e"), "\u{3}e");
        assert_eq!(restore_ligatures("a\u{4}"), "a\u{4}");
        assert_eq!(restore_ligatures("\u{5}E"), "\u{5}E");
        assert_eq!(restore_ligatures("\u{6}s"), "\u{6}s");
    }

    #[test]
    fn ordt_keys_come_out_with_ligatures() {
        // As in the real table, a unit maps to U+0003 (here unit 3).
        let keys = Keys::Ordt { wide: false, table: vec![0, 0x45, 0x6C, 0x03] };
        assert_eq!(decode_key(&keys, &[3, 1, 2]), "Æl");
        assert_eq!(decode_key(&Keys::Text(crate::encoding::UTF8), b"\x03Elfric"), "Ælfric");
    }
}
