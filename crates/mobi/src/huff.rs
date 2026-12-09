//! HUFF/CDIC: a Huffman code over a phrase dictionary, in one HUFF record
//! and the CDIC records after it (`docs/research/mobi-format.md`, section
//! 3, after KindleUnpack's `HuffcdicReader` and libmobi's
//! `mobi_decompress_huffman_internal`).

use crate::pdb::Reader;
use crate::text::RECORD_LIMIT;
use crate::{Error, corrupt, u16_at, u32_at};

/// How deep a phrase stored compressed may nest other such phrases, as
/// libmobi allows.
const MAX_DEPTH: usize = 20;

/// The code tables and the phrases, every phrase stored compressed already
/// decompressed.
pub(crate) struct Huff {
    /// By a code's first byte: its length (or for a non-terminal entry, the
    /// length to start searching from), whether it is terminal, and the
    /// max code left-justified in 32 bits.
    first_byte: Vec<(u8, bool, u64)>,
    /// By code length, 0 to 32: the min and max codes, left-justified.
    min_code: [u64; 33],
    max_code: [u64; 33],
    /// Each phrase, or why it can't be used.
    phrases: Vec<Result<Vec<u8>, String>>,
}

impl Huff {
    /// Reads the HUFF record `first` and the `count - 1` CDIC records after
    /// it.
    pub fn read(records: &mut Reader<'_>, first: usize, count: usize) -> Result<Self, Error> {
        let huff = records.read(first)?;
        if huff.get(..8) != Some(b"HUFF\0\0\0\x18") {
            return Err(corrupt("the HUFF record has no HUFF header"));
        }
        let field = |at: usize| u32_at(&huff, at).ok_or_else(|| corrupt("the HUFF tables lie outside their record"));
        let (table, ranges) = (field(8)? as usize, field(12)? as usize);
        let first_byte = (0..256)
            .map(|i| {
                let v = field(table.saturating_add(4 * i))?;
                let length = (v & 0x1F) as u8;
                if length == 0 {
                    return Err(corrupt("a HUFF code length is out of range"));
                }
                let max = ((u64::from(v >> 8) + 1) << (32 - length)) - 1;
                Ok((length, v & 0x80 != 0, max))
            })
            .collect::<Result<_, _>>()?;
        let (mut min_code, mut max_code) = ([0u64; 33], [0u64; 33]);
        for length in 1..=32 {
            let at = ranges.saturating_add(8 * (length - 1));
            min_code[length] = u64::from(field(at)?) << (32 - length);
            max_code[length] = ((u64::from(field(at + 4)?) + 1) << (32 - length)) - 1;
        }

        // The phrases as stored: (bytes, whether stored as they are).
        let mut stored: Vec<(Vec<u8>, bool)> = Vec::new();
        for n in first + 1..first + count {
            let cdic = records.read(n)?;
            if cdic.get(..8) != Some(b"CDIC\0\0\0\x10") {
                return Err(corrupt("a CDIC record has no CDIC header"));
            }
            let outside = || corrupt("a CDIC phrase lies outside its record");
            let total = u32_at(&cdic, 8).ok_or_else(outside)? as usize;
            let bits = u32_at(&cdic, 12).ok_or_else(outside)?;
            let here = (1usize << bits.min(16)).min(total.saturating_sub(stored.len()));
            for i in 0..here {
                let offset = usize::from(u16_at(&cdic, 16 + 2 * i).ok_or_else(outside)?);
                let length = u16_at(&cdic, 16 + offset).ok_or_else(outside)?;
                let start = 18 + offset;
                let bytes = cdic.get(start..start + usize::from(length & 0x7FFF)).ok_or_else(outside)?;
                stored.push((bytes.to_vec(), length & 0x8000 != 0));
            }
        }

        let mut huff = Self { first_byte, min_code, max_code, phrases: Vec::new() };
        let mut resolved = vec![Resolved::Pending; stored.len()];
        for i in 0..stored.len() {
            huff.resolve(&stored, &mut resolved, i, 0);
        }
        huff.phrases = resolved
            .into_iter()
            .map(|r| match r {
                Resolved::Done(bytes) => Ok(bytes),
                Resolved::Failed(why) => Err(why),
                Resolved::Pending => unreachable!("every phrase is resolved"),
            })
            .collect();
        Ok(huff)
    }

    /// Decompresses phrase `i` if it is stored compressed, and the phrases
    /// it uses first; a phrase nested too deep fails, and so does every
    /// phrase that uses it.
    fn resolve(&self, stored: &[(Vec<u8>, bool)], resolved: &mut [Resolved], i: usize, depth: usize) {
        if !matches!(resolved[i], Resolved::Pending) {
            return;
        }
        let (bytes, raw) = &stored[i];
        if *raw {
            resolved[i] = Resolved::Done(bytes.clone());
            return;
        }
        if depth > MAX_DEPTH {
            // Left pending: the phrase that started this chain fails.
            return;
        }
        let outcome = self.codes(bytes).and_then(|codes| {
            for &j in &codes {
                if j < stored.len() {
                    self.resolve(stored, resolved, j, depth + 1);
                }
            }
            let mut out = Vec::new();
            for j in codes {
                match resolved.get(j) {
                    Some(Resolved::Done(phrase)) => out.extend_from_slice(phrase),
                    Some(Resolved::Failed(why)) => return Err(why.clone()),
                    Some(Resolved::Pending) => return Err("a CDIC phrase is nested too deep".to_owned()),
                    None => return Err("a HUFF code names a phrase that doesn't exist".to_owned()),
                }
                if out.len() > RECORD_LIMIT {
                    return Err("a CDIC phrase decompresses to over 64 KiB".to_owned());
                }
            }
            Ok(out)
        });
        resolved[i] = match outcome {
            Ok(bytes) => Resolved::Done(bytes),
            Err(why) => Resolved::Failed(why),
        };
    }

    /// `data`, a text record without its trailing entries, decompressed.
    pub fn decompress(&self, data: &[u8]) -> Result<Vec<u8>, Error> {
        let mut out = Vec::with_capacity(4096);
        for i in self.codes(data).map_err(Error::Corrupt)? {
            let phrase = self.phrases.get(i).ok_or_else(|| corrupt("a HUFF code names a phrase that doesn't exist"))?;
            out.extend_from_slice(phrase.as_ref().map_err(|why| corrupt(why.clone()))?);
            if out.len() > RECORD_LIMIT {
                return Err(corrupt("a text record decompresses to over 64 KiB"));
            }
        }
        Ok(out)
    }

    /// The phrase indices `data` codes, read until fewer bits remain than
    /// the next code needs.
    fn codes(&self, data: &[u8]) -> Result<Vec<usize>, String> {
        let mut out = Vec::new();
        let bits = data.len() * 8;
        let mut at = 0usize;
        loop {
            let code = window(data, at);
            let (mut length, terminal, mut max) = self.first_byte[(code >> 24) as usize];
            if !terminal {
                while code < self.min_code[usize::from(length)] {
                    length += 1;
                    if length > 32 {
                        return Err("a HUFF code is longer than 32 bits".to_owned());
                    }
                }
                max = self.max_code[usize::from(length)];
            }
            at += usize::from(length);
            if at > bits {
                return Ok(out);
            }
            let index = max.checked_sub(code).ok_or("a HUFF code is out of range")? >> (32 - length);
            out.push(usize::try_from(index).map_err(|_| "a HUFF code is out of range")?);
        }
    }
}

/// The 32 bits of `data` from bit `at`, most significant first, zeros past
/// its end.
fn window(data: &[u8], at: usize) -> u64 {
    let mut value = 0u64;
    let byte = at / 8;
    for i in 0..5 {
        value = (value << 8) | u64::from(data.get(byte + i).copied().unwrap_or(0));
    }
    (value >> (8 - at % 8)) & 0xFFFF_FFFF
}

/// A phrase while the dictionary is being read.
#[derive(Clone)]
enum Resolved {
    Pending,
    Done(Vec<u8>),
    Failed(String),
}
