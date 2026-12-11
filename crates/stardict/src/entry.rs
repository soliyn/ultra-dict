//! An article's fields: each a content type (a character such as `m` for
//! plain text) and its data.

/// One field of an article.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Field<'a> {
    /// The content type character.
    pub(crate) kind: u8,
    pub(crate) data: &'a [u8],
}

/// The fields of an article whose content types are `types` (the
/// dictionary's `sametypesequence`), in order. Their type characters are
/// left out of the data; each field but the last is ended as its type's
/// letter case says (a lower-case one by a NUL, an upper-case one is
/// preceded by its big-endian 32-bit length), and the last takes the rest.
/// Fields the data runs out before are left out.
pub(crate) fn fields<'a>(data: &'a [u8], types: &[u8]) -> Vec<Field<'a>> {
    let mut rest = data;
    let mut fields = Vec::with_capacity(types.len());
    for (n, &kind) in types.iter().enumerate() {
        if n + 1 == types.len() {
            fields.push(Field { kind, data: rest });
            break;
        }
        let Some((field, after)) = split_field(kind, rest) else { break };
        fields.push(Field { kind, data: field });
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
