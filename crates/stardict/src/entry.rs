//! An article's fields: each a content type (a character such as `m` for
//! plain text) and its data.

/// One field of an article.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Field<'a> {
    pub(crate) content: Content,
    pub(crate) data: &'a [u8],
}

/// What a field holds, by its content type character.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Content {
    /// `m`, `l`, `t` or `y`: plain text, locale text, phonetics, YinBiao or
    /// Kana.
    Text,
    /// `h`.
    Html,
    /// `g`.
    Pango,
    /// `x`.
    Xdxf,
    /// `r`: a list of files in the `res` folder.
    ResourceList,
    /// `W`: inline WAV data.
    Sound,
    /// `P`: inline picture data.
    Picture,
    /// Any other type, by its character.
    Other(u8),
}

impl Content {
    fn of(kind: u8) -> Self {
        match kind {
            b'm' | b'l' | b't' | b'y' => Self::Text,
            b'h' => Self::Html,
            b'g' => Self::Pango,
            b'x' => Self::Xdxf,
            b'r' => Self::ResourceList,
            b'W' => Self::Sound,
            b'P' => Self::Picture,
            _ => Self::Other(kind),
        }
    }
}

/// The fields of an article whose content types are `types` (the
/// dictionary's `sametypesequence`), in order, or, with no `types`, each
/// named by its own type character.
///
/// With `types`, their type characters are left out of the data; each field
/// but the last is ended as its type's letter case says (a lower-case one by
/// a NUL, an upper-case one is preceded by its big-endian 32-bit length),
/// and the last takes the rest. Without, every field starts with its type
/// character and is ended the same way, the last too (a NUL-ended one
/// missing its NUL takes the rest), and a NUL where a type character should
/// be ends the article. Fields the data runs out before are left out.
pub(crate) fn fields<'a>(data: &'a [u8], types: &[u8]) -> Vec<Field<'a>> {
    if types.is_empty() {
        return typed_fields(data);
    }
    let mut rest = data;
    let mut fields = Vec::with_capacity(types.len());
    for (n, &kind) in types.iter().enumerate() {
        if n + 1 == types.len() {
            fields.push(Field { content: Content::of(kind), data: rest });
            break;
        }
        let Some((field, after)) = split_field(kind, rest) else { break };
        fields.push(Field { content: Content::of(kind), data: field });
        rest = after;
    }
    fields
}

/// The fields of an article each starting with its type character.
fn typed_fields(data: &[u8]) -> Vec<Field<'_>> {
    let mut rest = data;
    let mut fields = Vec::new();
    while let Some((&kind, after)) = rest.split_first() {
        if kind == 0 {
            break;
        }
        let Some((field, after)) = split_field(kind, after) else { break };
        fields.push(Field { content: Content::of(kind), data: field });
        rest = after;
    }
    fields
}

/// A field of type `kind` at the start of `data`, ended as its letter case
/// says, and what follows it. A NUL-ended field missing its NUL takes the
/// rest; a length past the end is no field.
fn split_field(kind: u8, data: &[u8]) -> Option<(&[u8], &[u8])> {
    if kind.is_ascii_uppercase() {
        let len = u32::from_be_bytes(data.get(..4)?.try_into().unwrap()) as usize;
        let field = data.get(4..4 + len)?;
        Some((field, &data[4 + len..]))
    } else {
        match data.iter().position(|&b| b == 0) {
            Some(nul) => Some((&data[..nul], &data[nul + 1..])),
            None => Some((data, &[])),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use Content::{Other, Text};

    fn kinds_and_data<'a>(fields: &[Field<'a>]) -> Vec<(Content, &'a [u8])> {
        fields.iter().map(|f| (f.content, f.data)).collect()
    }

    #[test]
    fn without_a_type_sequence_each_field_starts_with_its_type() {
        let data = b"t'\xc3\xa6pl\0mapple\0";
        assert_eq!(kinds_and_data(&fields(data, b"")), [(Text, &b"'\xc3\xa6pl"[..]), (Text, &b"apple"[..])]);
    }

    #[test]
    fn an_upper_case_typed_field_is_preceded_by_its_length() {
        let data = b"X\0\0\0\x03a\0bmtext\0";
        assert_eq!(kinds_and_data(&fields(data, b"")), [(Other(b'X'), &b"a\0b"[..]), (Text, &b"text"[..])]);
    }

    #[test]
    fn a_typed_last_field_missing_its_nul_takes_the_rest() {
        assert_eq!(kinds_and_data(&fields(b"hno end", b"")), [(Content::Html, &b"no end"[..])]);
    }

    #[test]
    fn a_typed_field_whose_length_runs_past_the_end_is_left_out_with_what_follows() {
        assert_eq!(kinds_and_data(&fields(b"mfirst\0P\0\0\0\x09short", b"")), [(Text, &b"first"[..])]);
    }

    #[test]
    fn a_nul_where_a_type_should_be_ends_the_fields() {
        assert_eq!(kinds_and_data(&fields(b"mtext\0\0\0", b"")), [(Text, &b"text"[..])]);
    }

    #[test]
    fn a_type_sequence_of_several_ends_all_but_the_last() {
        let data = b"'\xc3\xa6pl\0apple";
        assert_eq!(kinds_and_data(&fields(data, b"tm")), [(Text, &b"'\xc3\xa6pl"[..]), (Text, &b"apple"[..])]);
    }
}
