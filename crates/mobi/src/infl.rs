//! Inflected forms: the inflection index's rules applied to a headword.
//!
//! An orth entry names inflection groups; each group names rules; each rule
//! turns the headword into one form by editing its bytes with a cursor
//! (`docs/research/mobi-format.md`, "Rule opcodes", after KindleUnpack's
//! `applyInflectionRule`). The bytes are the headword in the inflection
//! index's encoding: UTF-8, or Windows-1252 for an index with code 1252.

use crate::index::InflectionIndex;

/// Code page 1252, Windows Western.
const CP1252: u32 = 1252;

/// The distinct forms `groups` (global entry numbers in `index`) give
/// `headword`, in group and rule order, leaving out the headword itself and
/// every form whose rule fails or names no entry.
pub(crate) fn forms(index: &InflectionIndex, headword: &str, groups: &[u64]) -> Vec<String> {
    let Some(word) = encode(index.code, headword) else {
        return Vec::new();
    };
    let entry = |n: u64| usize::try_from(n).ok().and_then(|n| index.entries.get(n));
    let mut out: Vec<String> = Vec::new();
    for &group in groups {
        let Some((_, rules)) = entry(group) else { continue };
        for &rule in rules {
            let Some((rule, _)) = entry(rule) else { continue };
            let Some(form) = apply(&word, rule).and_then(|bytes| decode(index.code, bytes)) else {
                continue;
            };
            if form != headword && !out.contains(&form) {
                out.push(form);
            }
        }
    }
    out
}

/// What a rule does to the characters that follow it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    None,
    InsertStart,
    InsertEnd,
    DeleteEnd,
    DeleteStart,
}

/// `word` edited by `rule`, or `None` if the rule fails: a delete that
/// doesn't match, a cursor outside the word, a character before any mode,
/// or a byte that is no opcode.
fn apply(word: &[u8], rule: &[u8]) -> Option<Vec<u8>> {
    let mut word = word.to_vec();
    let mut mode = Mode::None;
    let mut cursor = word.len();
    let at_end = |mode: Mode| matches!(mode, Mode::InsertEnd | Mode::DeleteEnd);
    let at_start = |mode: Mode| matches!(mode, Mode::InsertStart | Mode::DeleteStart);
    for &byte in rule {
        match byte {
            0x01 | 0x04 => {
                if !at_start(mode) {
                    cursor = 0;
                }
                mode = if byte == 0x01 { Mode::InsertStart } else { Mode::DeleteStart };
            }
            0x02 | 0x03 => {
                if !at_end(mode) {
                    cursor = word.len();
                }
                mode = if byte == 0x02 { Mode::InsertEnd } else { Mode::DeleteEnd };
            }
            0x0A..=0x13 => {
                if !at_end(mode) {
                    mode = Mode::InsertEnd;
                    cursor = word.len();
                }
                cursor = cursor.checked_sub(usize::from(byte - 0x0A))?;
            }
            0x14.. => match mode {
                Mode::InsertStart => {
                    word.insert(cursor, byte);
                    cursor += 1;
                }
                Mode::InsertEnd => word.insert(cursor, byte),
                Mode::DeleteEnd => {
                    cursor = cursor.checked_sub(1)?;
                    if word.get(cursor) != Some(&byte) {
                        return None;
                    }
                    word.remove(cursor);
                }
                Mode::DeleteStart => {
                    if word.get(cursor) != Some(&byte) {
                        return None;
                    }
                    word.remove(cursor);
                }
                Mode::None => return None,
            },
            _ => return None,
        }
    }
    Some(word)
}

/// `text` as bytes in encoding `code`, or `None` if it can't be.
fn encode(code: u32, text: &str) -> Option<Vec<u8>> {
    if code == CP1252 {
        text.chars().map(cp1252_byte).collect()
    } else {
        Some(text.as_bytes().to_vec())
    }
}

/// `bytes` in encoding `code` as text, or `None` if they aren't valid.
fn decode(code: u32, bytes: Vec<u8>) -> Option<String> {
    if code == CP1252 {
        bytes.into_iter().map(cp1252_char).collect()
    } else {
        String::from_utf8(bytes).ok()
    }
}

/// The characters of Windows-1252's bytes 0x80 to 0x9F (`None`: undefined).
/// The others are Latin-1's.
const CP1252_HIGH: [Option<char>; 32] = [
    Some('€'), None, Some('‚'), Some('ƒ'), Some('„'), Some('…'), Some('†'), Some('‡'),
    Some('ˆ'), Some('‰'), Some('Š'), Some('‹'), Some('Œ'), None, Some('Ž'), None,
    None, Some('‘'), Some('’'), Some('“'), Some('”'), Some('•'), Some('–'), Some('—'),
    Some('˜'), Some('™'), Some('š'), Some('›'), Some('œ'), None, Some('ž'), Some('Ÿ'),
];

fn cp1252_char(byte: u8) -> Option<char> {
    match byte {
        0x80..=0x9F => CP1252_HIGH[usize::from(byte - 0x80)],
        _ => Some(char::from(byte)),
    }
}

fn cp1252_byte(c: char) -> Option<u8> {
    match u32::from(c) {
        n @ (0..=0x7F | 0xA0..=0xFF) => u8::try_from(n).ok(),
        _ => CP1252_HIGH.iter().position(|&h| h == Some(c)).map(|i| 0x80 + i as u8),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_1252_round_trips_its_characters() {
        assert_eq!(encode(CP1252, "bête €"), Some(b"b\xEAte \x80".to_vec()));
        assert_eq!(decode(CP1252, b"b\xEAtes \x80".to_vec()).as_deref(), Some("bêtes €"));
        assert_eq!(encode(CP1252, "кот"), None);
        assert_eq!(decode(CP1252, vec![0x81]), None);
    }

    #[test]
    fn a_rule_moves_the_cursor_past_characters_in_windows_1252() {
        // MW's `02 s 10 02 s`: "bête noire" → "bêtes noires".
        let index = InflectionIndex {
            code: CP1252,
            entries: vec![(Vec::new(), vec![1]), (b"\x02s\x10\x02s".to_vec(), Vec::new())],
        };
        assert_eq!(forms(&index, "bête noire", &[0]), ["bêtes noires"]);
    }
}
