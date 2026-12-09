//! Record 0: the PalmDOC header, the MOBI header, the EXTH block and the
//! full name.

use crate::info::Info;
use crate::text::Compression;
use crate::{Error, corrupt, u16_at, u32_at};

/// The file version of a KF8 header.
const KF8: u32 = 8;

/// "None" in the MOBI header's record fields.
const NONE: u32 = u32::MAX;

/// EXTH 503: the updated title.
const EXTH_TITLE: u32 = 503;

/// What record 0 says about the book.
pub(crate) struct Header {
    pub compression: Compression,
    /// The length of the text, which the text records may run past.
    pub text_length: u32,
    /// The size of a text record before compression (4096).
    pub record_size: u16,
    /// The HUFF record and the number of HUFF and CDIC records, for
    /// HUFF/CDIC compression.
    pub huff: Option<(usize, usize)>,
    /// The encryption field: 0 for none, else a kind of DRM.
    pub encryption: u16,
    /// Whether this is a KF8 header (file version 8), which a KF8-only
    /// file's record 0 is.
    pub kf8: bool,
    /// The text records are records 1 to this.
    pub text_records: u16,
    /// The text encoding, a Windows code page number.
    pub encoding: u32,
    /// The first record of the orthographic index, if the book has one.
    pub orth_index: Option<usize>,
    /// The first record of the inflection index, if the book has one.
    pub infl_index: Option<usize>,
    /// The first image record, from which `recindex` counts, if any.
    pub first_image: Option<usize>,
    /// Which trailing entries end each text record.
    pub extra_flags: u16,
    pub full_name: String,
    pub title: Option<String>,
    /// What else the book declares about itself.
    pub info: Info,
}

impl Header {
    pub fn read(r: &[u8]) -> Result<Self, Error> {
        if r.get(16..20) != Some(b"MOBI") {
            return Err(Error::Unsupported("not a Kindle book: no MOBI header".to_owned()));
        }
        let field = |at: usize| u32_at(r, at).ok_or_else(|| corrupt(format!("record 0 ends before its field at {at:#x}")));
        let compression = Compression::from_code(u16_at(r, 0).unwrap_or(0));
        let text_length = u32_at(r, 4).unwrap_or(0);
        let text_records = u16_at(r, 8).unwrap_or(0);
        let record_size = u16_at(r, 10).unwrap_or(0);
        let encryption = u16_at(r, 12).unwrap_or(0);
        let kf8 = field(0x24)? >= KF8;
        let header_length = field(0x14)? as usize;
        let encoding = field(0x1C)?;
        let orth = field(0x28)?;
        let orth_index = (orth != NONE).then_some(orth as usize);
        let infl = field(0x2C)?;
        let infl_index = (infl != NONE).then_some(infl as usize);
        let first_image = field(0x6C)?;
        let first_image = (first_image != NONE).then_some(first_image as usize);
        let extra_flags = if header_length >= 0xE4 {
            u16_at(r, 0xF2).ok_or_else(|| corrupt("record 0 ends before its extra-data flags"))?
        } else {
            0
        };
        let huff = match compression {
            Compression::Huff => Some((field(0x70)? as usize, field(0x74)? as usize)),
            _ => None,
        };
        let decode = |bytes: &[u8]| crate::encoding::decode(encoding, bytes);
        let name_at = field(0x54)? as usize;
        let name_length = field(0x58)? as usize;
        let full_name = r
            .get(name_at..name_at.saturating_add(name_length))
            .map(decode)
            .ok_or_else(|| corrupt("the full name lies outside record 0"))?;
        let mut title = None;
        let records = if field(0x80)? & 0x40 != 0 { exth(r, 0x10 + header_length)? } else { Vec::new() };
        for &(kind, data) in &records {
            if kind == EXTH_TITLE {
                title = Some(decode(data));
            }
        }
        let info = Info::read(&records, (field(0x60)?, field(0x64)?), &decode);
        Ok(Self {
            compression,
            text_length,
            record_size,
            huff,
            encryption,
            kf8,
            text_records,
            encoding,
            orth_index,
            infl_index,
            first_image,
            extra_flags,
            full_name,
            title,
            info,
        })
    }
}

/// Whether record 0 `r` is a MOBI header that declares an orth index, or a
/// KF8 header (whose orth index field is unknown, so that a KF8-only file
/// is taken, to be refused for what it is). A record 0 too short to say
/// either is taken too, to be refused as damaged; one without a MOBI header
/// (a PalmDOC book's) is not.
pub(crate) fn declares_dictionary(r: &[u8]) -> bool {
    let Some(magic) = r.get(16..20) else {
        return true;
    };
    if magic != b"MOBI" {
        return false;
    }
    match (u32_at(r, 0x24), u32_at(r, 0x28)) {
        (Some(version), Some(orth)) => version >= KF8 || orth != NONE,
        _ => true,
    }
}

/// The EXTH records at `at` in record 0, as (type, data).
fn exth(r: &[u8], at: usize) -> Result<Vec<(u32, &[u8])>, Error> {
    if r.get(at..at.saturating_add(4)) != Some(b"EXTH") {
        return Err(corrupt("the EXTH block is missing"));
    }
    let count = u32_at(r, at + 8).ok_or_else(|| corrupt("the EXTH block is cut short"))?;
    let mut records = Vec::new();
    let mut pos = at + 12;
    for _ in 0..count {
        let (Some(kind), Some(length)) = (u32_at(r, pos), u32_at(r, pos + 4)) else {
            return Err(corrupt("an EXTH record lies outside record 0"));
        };
        let length = length as usize;
        let data = r
            .get(pos + 8..pos.saturating_add(length))
            .filter(|_| length >= 8)
            .ok_or_else(|| corrupt("an EXTH record lies outside record 0"))?;
        records.push((kind, data));
        pos += length;
    }
    Ok(records)
}
