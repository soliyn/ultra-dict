# Kindle (MOBI) dictionaries

Research note for adding Kindle dictionaries (`.mobi`, `.azw`, `.prc`) as a format (#102). There is no published specification. Everything below is what KindleUnpack and libmobi read, checked against three real dictionaries with a throwaway Python parser (kept outside the repo) that followed KindleUnpack and looked real headwords up correctly.

Pinned sources:

- KindleUnpack: [`kevinhendricks/KindleUnpack@bf0ca6e`](https://github.com/kevinhendricks/KindleUnpack/tree/bf0ca6ece4e73494625e7950be3e259b6260774c), abbreviated `KU` below. GPL-3.0. Its `lib/mobi_dict.py` is the clearest reference for the dictionary indexes.
- libmobi: [`bfabiszewski/libmobi@9062742`](https://github.com/bfabiszewski/libmobi/tree/906274205c11944b628da1c553b255acb1af7c55), abbreviated `LM` below. LGPL-3.0-or-later ([`index.c` L8](https://github.com/bfabiszewski/libmobi/blob/906274205c11944b628da1c553b255acb1af7c55/src/index.c#L8)). Useful for its bounds checks.

This note describes the format so we can write our own reader; it is not code to copy. Code ported closely from either project must be credited in `THIRD-PARTY-NOTICES.md`.

All integers are big-endian. "Record *n*" is the *n*th record of the PDB container, counting from 0.

## 1. The PDB container

A Kindle file is a Palm database: a 78-byte header, a record list, then the records back to back.

| Offset | Size | Content |
|---|---|---|
| 0 | 32 | Database name, NUL-padded (`Kindle_En-Ru`, `mwald`; Collins has a store id). Not the title. |
| 60 | 4 | Type: `BOOK` for a Mobipocket book. A PalmDOC book is `TEXt`. |
| 64 | 4 | Creator: `MOBI`. PalmDOC's is `REAd`. |
| 76 | 2 | Record count. So a file has at most 65,535 records. |
| 78 | 8 × count | Record list: `u32` offset, then 1 byte of attributes and a 3-byte id, both unused. |

A record runs from its offset to the next one's, the last to the end of the file. KU accepts `BOOKMOBI` and PalmDOC's `TEXtREAd` ([KU `mobi_header.py` L504-511](https://github.com/kevinhendricks/KindleUnpack/blob/bf0ca6ece4e73494625e7950be3e259b6260774c/lib/mobi_header.py#L504-L511)). A PalmDOC file has no MOBI header and so no dictionary index.

## 2. Record 0

Record 0 holds the PalmDOC header (16 bytes), the MOBI header right after it, then the EXTH block and the full name.

### PalmDOC header

| Offset | Size | Content |
|---|---|---|
| 0 | 2 | Compression: 1 none, 2 PalmDOC, `0x4448` (17480, `DH`) HUFF/CDIC ([KU L541-557](https://github.com/kevinhendricks/KindleUnpack/blob/bf0ca6ece4e73494625e7950be3e259b6260774c/lib/mobi_header.py#L541-L557)). |
| 4 | 4 | Text length: the size of the decompressed text. |
| 8 | 2 | Text record count. The text records are records 1 to this count. |
| 10 | 2 | Text record size, 4096. |
| 12 | 2 | Encryption: 0 none, 1 old Mobipocket DRM, 2 Mobipocket DRM ([KU L590](https://github.com/kevinhendricks/KindleUnpack/blob/bf0ca6ece4e73494625e7950be3e259b6260774c/lib/mobi_header.py#L590), [LM `mobi.h` L39-41](https://github.com/bfabiszewski/libmobi/blob/906274205c11944b628da1c553b255acb1af7c55/src/mobi.h#L39-L41), [LM `util.c` `mobi_is_encrypted` L2728-2739](https://github.com/bfabiszewski/libmobi/blob/906274205c11944b628da1c553b255acb1af7c55/src/util.c#L2728-L2739)). |

### MOBI header

Offsets are from the start of record 0. Record numbers in it are relative to the record holding the header (record 0 for a MOBI 6 file); `0xFFFFFFFF` means none.

| Offset | Size | Content |
|---|---|---|
| 0x10 | 4 | `MOBI` |
| 0x14 | 4 | Header length, counted from 0x10. |
| 0x18 | 4 | Book type (2 for a Mobipocket book in all three files). |
| 0x1C | 4 | Text encoding: 1252 (Windows-1252) or 65001 (UTF-8). It applies to the text, the full name and the EXTH strings. |
| 0x24 | 4 | File version: 6 or 7 for MOBI 6, 8 for KF8. |
| 0x28 | 4 | **Orthographic index**: the first record of the headword index. A book has it only if it is a dictionary ([KU L604-613](https://github.com/kevinhendricks/KindleUnpack/blob/bf0ca6ece4e73494625e7950be3e259b6260774c/lib/mobi_header.py#L604-L613), [L782-783](https://github.com/kevinhendricks/KindleUnpack/blob/bf0ca6ece4e73494625e7950be3e259b6260774c/lib/mobi_header.py#L782-L783); [LM `mobi_is_dictionary` L2709-2720](https://github.com/bfabiszewski/libmobi/blob/906274205c11944b628da1c553b255acb1af7c55/src/util.c#L2709-L2720)). |
| 0x2C | 4 | **Inflection index**: the first record of the inflection index. |
| 0x30, 0x34, 0x38–0x4C | 4 each | Index names, index keys and six extra indexes. MW uses some (full-text search); we ignore them. |
| 0x50 | 4 | First non-text record. |
| 0x54, 0x58 | 4, 4 | Full name: offset in record 0 and length. |
| 0x5C | 4 | Locale. The low byte is the Windows language id, `(v >> 10) & 0xFF` the sublanguage ([KU `Language` L791-813](https://github.com/kevinhendricks/KindleUnpack/blob/bf0ca6ece4e73494625e7950be3e259b6260774c/lib/mobi_header.py#L791-L813)). |
| 0x60, 0x64 | 4, 4 | Dictionary input and output language, coded as the locale (`0x09` English, `0x19` Russian, `0x809` English (UK)). |
| 0x68 | 4 | Minimum reader version. KU reads the extra-data flags only when this is at least 5. |
| 0x6C | 4 | **First image record** (first resource). |
| 0x70, 0x74 | 4, 4 | HUFF record and the count of HUFF plus CDIC records. |
| 0x80 | 4 | EXTH flags: bit `0x40` set means an EXTH block follows the MOBI header. |
| 0xF2 | 2 | **Extra-data flags**, present only when the header length is at least 0xE4 ([KU L836-843](https://github.com/kevinhendricks/KindleUnpack/blob/bf0ca6ece4e73494625e7950be3e259b6260774c/lib/mobi_header.py#L836-L843)). |

### EXTH

At `0x10 + header length`: `EXTH`, a `u32` block length, a `u32` record count, then records of a `u32` type, a `u32` length (including these 8 bytes) and the data. Strings are in the text encoding; numbers are `u32`. The ones we use:

| Type | Content |
|---|---|
| 100, 101 | Author, publisher. |
| 103 | Description. Dsl2Mobi puts "Generated by Dsl2Mobi-1.2-dev on 2016-12-01." here. |
| 121 | KF8 boundary: the record number of the KF8 part's record 0 (see section 9). |
| 204–207 | Creator software id, major, minor and build version (`200`, 2.9.0 for Collins; `1`, 6.2.43 for En-Ru). |
| 503 | Updated title, the book's real title. |
| 524 | Language (`en`). |
| 531, 532 | Dictionary input and output language (`en-gb`). |
| 535 | Creator build tag. |

Others seen and not used: 201/202 cover and thumbnail offsets, 208 a store watermark (Collins and MW; not DRM, their encryption field is 0), 547 `InMemory`, 108 `calibre (4.0.0)` (MW's metadata has passed through calibre).

## 3. Text records

Records 1 to the text record count hold the book's markup, compressed record by record. The text of the whole book is the concatenation of the decompressed records, and every text position in the file (an orth entry's start, a `filepos` link) is an offset into that concatenation.

### Trailing entries and the extra-data flags

A text record may end with bytes that aren't compressed text, as the extra-data flags say. Strip them before decompressing ([KU `getRawML` L815-843](https://github.com/kevinhendricks/KindleUnpack/blob/bf0ca6ece4e73494625e7950be3e259b6260774c/lib/mobi_header.py#L815-L843), [LM `read.c` `mobi_get_record_extrasize` L481-510](https://github.com/bfabiszewski/libmobi/blob/906274205c11944b628da1c553b255acb1af7c55/src/read.c#L481-L510)):

1. For each set bit above bit 0, from the highest down, one trailing entry sits at the end of what's left. Its size, which counts the size bytes themselves, is a varint read backwards from the last byte: each byte gives 7 bits, the nearer the end the lower, and the byte with the high bit set is the first (furthest from the end). Remove that many bytes.
2. Then, if bit 0 is set (multibyte), the last remaining byte's low two bits plus one is the number of bytes to remove, that byte included.

The `mobi` crate gets this wrong. In En-Ru (PalmDOC, flags 0x3) the multibyte bytes are a copy of the continuation bytes the next record begins with: 4,627 of its records end in the middle of a UTF-8 character, and the record after carries the rest. So the text must be joined before it is decoded to a string, never decoded record by record. With the trailing bytes removed, the records add up to the header's text length exactly (En-Ru, Collins).

### PalmDOC

LZ77 over bytes ([KU `PalmdocReader` L25-56](https://github.com/kevinhendricks/KindleUnpack/blob/bf0ca6ece4e73494625e7950be3e259b6260774c/lib/mobi_uncompress.py#L25-L56), [LM `compression.c` `mobi_decompress_lz77` L32-82](https://github.com/bfabiszewski/libmobi/blob/906274205c11944b628da1c553b255acb1af7c55/src/compression.c#L32-L82)). For each byte `c`:

- `0x00`, `0x09`–`0x7F`: the byte itself.
- `0x01`–`0x08`: copy the next `c` bytes as they are.
- `0x80`–`0xBF`: with the next byte, a 16-bit value: distance `(v >> 3) & 0x7FF` back into the output, length `(v & 7) + 3`. The copy may overlap what it writes.
- `0xC0`–`0xFF`: a space, then `c ^ 0x80`.

PalmDOC records decompress to exactly the record size, 4096 bytes, except the last.

### HUFF/CDIC

A Huffman code over a phrase dictionary, in one HUFF record and the CDIC records after it ([KU `HuffcdicReader` L58-131](https://github.com/kevinhendricks/KindleUnpack/blob/bf0ca6ece4e73494625e7950be3e259b6260774c/lib/mobi_uncompress.py#L58-L131), [LM `mobi_decompress_huffman_internal` L118-187](https://github.com/bfabiszewski/libmobi/blob/906274205c11944b628da1c553b255acb1af7c55/src/compression.c#L118-L187)):

- **HUFF** starts `HUFF 00 00 00 18`, then two offsets: a table of 256 `u32` (indexed by the code's top byte: code length in the low 5 bits, a "terminal" flag in `0x80`, and the max code in the top 24 bits) and a table of 64 `u32`, the min and max code for each code length 1 to 32. A code length of 0 or over 32 is damage (KU asserts it; LM checks it).
- **CDIC** records start `CDIC 00 00 00 10`, then the total phrase count and the bits per record (each record holds up to `1 << bits` phrases), then `u16` offsets to the phrases. A phrase is a `u16` length (low 15 bits) and its bytes; when the high bit is clear, the phrase is itself compressed and must be decompressed, recursively, before use (KU caches the result). A phrase that refers to itself recurses forever, so LM stops at a depth of 20 ([`compression.h` L22](https://github.com/bfabiszewski/libmobi/blob/906274205c11944b628da1c553b255acb1af7c55/src/compression.h#L22)).
- **Decoding** reads 32 bits at a time from the record: the top byte picks a table entry; if it isn't terminal, the code length grows until the code reaches that length's min code; the phrase index is `(maxcode - code) >> (32 - length)`. It stops when fewer bits remain than the next code needs.

**HUFF/CDIC records decompress to varying sizes**, at most 4096 bytes but often fewer: Collins's record 1 gives 4090 bytes, record 2 gives 4065. So a text position can't be turned into a record by dividing by 4096; the record sizes must be known. Decompressing all 19,408 Collins records took 3.9 s in Python.

### The text length

The decompressed records can run past the header's text length. In MW they add up to 88,440,408 bytes against a text length of 88,229,152; the 211,256 bytes past it are a trailing `<SCRIPT>` of reader functions (`index_search(...)`), after the last entry. The text is the first *text length* bytes.

## 4. Indexes: INDX, TAGX, IDXT, ORDT, CNCX

The orthographic and inflection indexes are both INDX indexes ([KU `mobi_index.py`](https://github.com/kevinhendricks/KindleUnpack/blob/bf0ca6ece4e73494625e7950be3e259b6260774c/lib/mobi_index.py), [KU `mobi_dict.py` `parseHeader` L75-120](https://github.com/kevinhendricks/KindleUnpack/blob/bf0ca6ece4e73494625e7950be3e259b6260774c/lib/mobi_dict.py#L75-L120), [LM `index.c` `mobi_parse_indx` L512-697](https://github.com/bfabiszewski/libmobi/blob/906274205c11944b628da1c553b255acb1af7c55/src/index.c#L512-L697)). An index is a meta record, then `count` data records, then `nctoc` CNCX records.

**INDX header**, in the meta record and every data record: `INDX`, then 13 `u32` ([KU `parseINDXHeader` L78-116](https://github.com/kevinhendricks/KindleUnpack/blob/bf0ca6ece4e73494625e7950be3e259b6260774c/lib/mobi_index.py#L78-L116)):

| Offset | Name | Meta record | Data record |
|---|---|---|---|
| 4 | `len` | Header length; TAGX starts here. | Header length. |
| 12 | `type` | | |
| 20 | `start` | | Offset of the IDXT. |
| 24 | `count` | Number of data records. | Number of entries in this record. |
| 28 | `code` | Key encoding: 65002 (keys through ORDT), 65001, 1252. | |
| 32 | `lng` | Index language. | |
| 36 | `total` | Total entries across the data records. | |
| 40, 44, 48 | `ordt`, `ligt`, `nligt` | ORDT and ligature table offsets, ligature count. | |
| 52 | `nctoc` | Number of CNCX records. | |

At 0xA4 the meta record has five more `u32`: `otype`, `oentries`, `op1`, `op2`, `otagx`. When `code` is 65002 or `oentries` is non-zero, `op1` and `op2` point to two `ORDT` tables of `oentries` entries, 8-bit and 16-bit. Only the second (ORDT2) is used.

**Keys.** With ORDT2, each key unit (one byte when `otype` is 1, a `u16` when it is 0) is an index into ORDT2, whose value is a UTF-16 unit; a unit past the end of the table stands for itself ([KU L100-117, L188-204](https://github.com/kevinhendricks/KindleUnpack/blob/bf0ca6ece4e73494625e7950be3e259b6260774c/lib/mobi_dict.py#L188-L204), [LM `mobi_getstring_ordt` L255-328](https://github.com/bfabiszewski/libmobi/blob/906274205c11944b628da1c553b255acb1af7c55/src/index.c#L255-L328)). Without it, the key is text in the index's `code` encoding. **Ligatures.** A key spells a ligature as a control character and a letter: U+0001 `E` Œ, U+0002 `e` œ, U+0003 `E` Æ, U+0004 `e` æ, U+0005 `s` ß ([LM `mobi_ligature_to_utf16`](https://github.com/bfabiszewski/libmobi/blob/906274205c11944b628da1c553b255acb1af7c55/src/util.c#L371-L397)). LM decodes them after the ORDT lookup in every ORDT key, and in a text key when the index declares a ligature table (MW declares five); it uses a fixed table, not the LIGT's contents. Collins's and En-Ru's ORDT2 tables hold no Æ, æ or œ: their keys use the control characters (Collins's "Ælfric" is ORDT unit 0xA1, which maps to U+0003, then `Elfric`; "Cædmon", "désœuvré"), and the article has the ligature.

**TAGX**, in the meta record at `len`: `TAGX`, a `u32` length, a `u32` control byte count, then 4-byte entries of tag, values per entry, bit mask and end flag; an entry with end flag 1 moves on to the next control byte ([KU `readTagSection` L163-182](https://github.com/kevinhendricks/KindleUnpack/blob/bf0ca6ece4e73494625e7950be3e259b6260774c/lib/mobi_index.py#L163-L182), [LM `mobi_parse_tagx` L135-178](https://github.com/bfabiszewski/libmobi/blob/906274205c11944b628da1c553b255acb1af7c55/src/index.c#L135-L178)).

**IDXT**, in each data record at `start`: `IDXT`, then a `u16` offset per entry. An entry runs to the next entry's offset, the last to the IDXT ([LM `mobi_parse_idxt` L188-206](https://github.com/bfabiszewski/libmobi/blob/906274205c11944b628da1c553b255acb1af7c55/src/index.c#L188-L206)).

**An entry** is a length byte, the key, the control bytes, then the tag values as forward varints: 7 bits per byte, most significant first, the last byte marked by its high bit ([KU `getVariableWidthValue` L143-161](https://github.com/kevinhendricks/KindleUnpack/blob/bf0ca6ece4e73494625e7950be3e259b6260774c/lib/mobi_index.py#L143-L161)). For each TAGX tag, its bits of the control byte (`byte & mask`) say how many values it has ([KU `getTagMap` L200-276](https://github.com/kevinhendricks/KindleUnpack/blob/bf0ca6ece4e73494625e7950be3e259b6260774c/lib/mobi_index.py#L200-L276), [LM `mobi_parse_index_entry` L340-501](https://github.com/bfabiszewski/libmobi/blob/906274205c11944b628da1c553b255acb1af7c55/src/index.c#L340-L501)):

- zero: the tag is absent;
- all the mask's bits set, with a mask of more than one bit: a varint follows giving the number of *bytes* of values;
- otherwise the value (shifted down past the mask's low zero bits) times values-per-entry is the number of values.

All counts are read first, from the control bytes, then the values in tag order.

**Entry numbers** in tag values (redirects, inflection groups and rules) are global: the position in the whole index, counting through its data records in order.

**CNCX** records hold strings, each a forward varint length and the bytes. A CNCX offset's high part picks the record (`offset & ~0xFFFF`, one 0x10000 per record) and its low 16 bits the position ([KU `readCTOC` L118-141](https://github.com/kevinhendricks/KindleUnpack/blob/bf0ca6ece4e73494625e7950be3e259b6260774c/lib/mobi_index.py#L118-L141)).

## 5. The orthographic index

One entry per headword ([KU `getPositionMap` L122-237](https://github.com/kevinhendricks/KindleUnpack/blob/bf0ca6ece4e73494625e7950be3e259b6260774c/lib/mobi_dict.py#L122-L237)). The key is the headword. The tags that matter:

| Tag | Values | Meaning |
|---|---|---|
| 1 | 1 | Start of the entry's article, a position in the text. |
| 2 | 1 | Length of the article, in bytes ([LM `index.h` L44-45](https://github.com/bfabiszewski/libmobi/blob/906274205c11944b628da1c553b255acb1af7c55/src/index.h#L44-L45)). |
| 22 | 1 | Redirect: the global number of another orth entry. Seen only on entries without tags 1 and 2. |
| 42 | any | Inflection groups: global entry numbers in the inflection index. |

Everything else is ignored: MW's tags 4, 5 (a CNCX label), 69, 70 and 71 hold homograph numbers, part-of-speech classes and similar.

- **No `<idx:entry>`, `<idx:orth>` or `<idx:infl>` markup survives in the text.** kindlegen and Mobipocket Creator compile it into the indexes, so headwords and article bounds come only from tags 1 and 2.
- **Homographs** are separate entries with the same key, in index order: Collins has 2,864 keys appearing more than once, and MW's `house` has two entries (¹house and ²house), each its own article. Keys differing only in case (Collins's `house` and `House`) are separate entries too.
- **Redirects**: Collins has 23,403 entries with only tag 22: `24/7` → `twenty-four-seven`, `zzzs` → `zeds`, `A` → `a`. MW has 21,993, of which 1,172 point to an entry with the same key (two `3-D` entries, one with an article and one redirecting to it).
- **Key order** is the index's collation, not code-point order (MW: `20/20`, `20/20 hindsight`, `.22`, `24-7`).
- KU also handles an orth index without tag 2 (no article lengths; [L169-171](https://github.com/kevinhendricks/KindleUnpack/blob/bf0ca6ece4e73494625e7950be3e259b6260774c/lib/mobi_dict.py#L169-L171), [L227-235](https://github.com/kevinhendricks/KindleUnpack/blob/bf0ca6ece4e73494625e7950be3e259b6260774c/lib/mobi_dict.py#L227-L235)). None of the reference files has one.

## 6. The inflection index

Its TAGX has tags 5, 26 and 27 in all three files. It holds two kinds of entry ([KU `getInflectionGroups` L252-299](https://github.com/kevinhendricks/KindleUnpack/blob/bf0ca6ece4e73494625e7950be3e259b6260774c/lib/mobi_dict.py#L252-L299)):

- **A group** (what orth tag 42 points to) has an empty key. Its tag 5 values are CNCX offsets of the inflection names, and its tag 26 values, paired with them by position, are the global numbers of rule entries. Each pair is one inflected form.
- **A rule** is an entry whose raw key bytes are the rule. Its tag 27 isn't needed.

The names are empty in En-Ru and Collins and long part-of-speech strings in MW; we don't use them. An index whose TAGX has tag 7 instead of 26 uses an older rule scheme that KU doesn't decode either ([L152-154](https://github.com/kevinhendricks/KindleUnpack/blob/bf0ca6ece4e73494625e7950be3e259b6260774c/lib/mobi_dict.py#L152-L154)); none of the reference files does.

### Rule opcodes

A rule edits the headword's bytes with a cursor ([KU `applyInflectionRule` L301-383](https://github.com/kevinhendricks/KindleUnpack/blob/bf0ca6ece4e73494625e7950be3e259b6260774c/lib/mobi_dict.py#L301-L383), [LM `mobi_decode_infl` L960-1014](https://github.com/bfabiszewski/libmobi/blob/906274205c11944b628da1c553b255acb1af7c55/src/index.c#L960-L1014)). It starts with no mode and the cursor at the end.

| Byte | Effect |
|---|---|
| `0x01` | Mode: insert at the start. Unless the mode was already 1 or 4, the cursor goes to 0. Each character is inserted at the cursor, which then moves past it. |
| `0x02` | Mode: insert at the end. Unless the mode was already 2 or 3, the cursor goes to the end. Each character is inserted at the cursor, which stays put, so the characters are stored in reverse. |
| `0x03` | Mode: delete at the end. Unless the mode was already 2 or 3, the cursor goes to the end. Each character must equal the byte before the cursor, which is removed. |
| `0x04` | Mode: delete at the start. Unless the mode was already 1 or 4, the cursor goes to 0. Each character must equal the byte at the cursor, which is removed. |
| `0x0A`–`0x13` | Move the cursor back by `byte - 0x0A`. Unless the mode was 2 or 3, the mode becomes 2 and the cursor goes to the end first. |
| over `0x13` | A character for the current mode. |
| anything else | Not a rule: KU gives up on that form. |

So `02 's'` makes "houses", and `02 'g' 'n' 'i' 03 'e'` turns "house" into "housing": insert `g`, `n`, `i` at the end (giving "houseing"), then delete the `e` before the cursor. `01 're' 02 's'` makes "rehouses", and MW's `02 's' 10 02 's'` turns "bête noire" into "bêtes noires" (an `s` at the end, the cursor 6 back, another `s`).

- The cursor counts bytes, and the characters are the inflection index's `code` encoding: UTF-8 in En-Ru and Collins (their orth keys go through ORDT), Windows-1252 in MW. KU applies MW's rules to the cp1252 key bytes. On MW's 57 non-ASCII headwords with inflections, cp1252 and UTF-8 bytes gave the same forms, since no rule moves the cursor past a non-ASCII character.
- LM counts only `0x0B`–`0x13` as cursor moves and takes `0x0A` as a character. No rule in the reference set uses `0x0A` or `0x13`: the opcodes seen are `0x01`–`0x04` and `0x0B`–`0x12`.
- A delete that doesn't match fails the form. No rule in the reference set failed: En-Ru gives 104,818 forms, Collins 132,029 and MW 99,021.
- MW's groups pair most names with rule 0, an empty rule, which gives the headword itself (34,603 of its forms). Such a form adds nothing.

## 7. Images and `recindex`

Images are whole records from the first image record on, one image per record (GIF, JPEG; told apart by their bytes). An `<img>` names one by `recindex="00011"`, 1-based from the first image record, so `recindex` *n* is record `first image + n - 1` ([KU `kindleunpack.py` L792-850](https://github.com/kevinhendricks/KindleUnpack/blob/bf0ca6ece4e73494625e7950be3e259b6260774c/lib/kindleunpack.py#L792-L850), which numbers every record from the first resource). The numbering counts every record in that range, not only images: Collins has a `RESC` record among its JPEGs, and `DATP`, `FLIS`, `FCIS`, `FDST`, `CMET` records follow the images.

MW's pronunciations are drawn as GIF glyphs, each `<img>` naming three resolutions: `lorecindex="00010" recindex="00011" hirecindex="00012"`.

## 8. `filepos` links

An in-book link is `<a filepos=0031740874 >`, a position in the text, written with ten digits and unquoted in all three files; KU also accepts it quoted ([`kindleunpack.py` L688](https://github.com/kevinhendricks/KindleUnpack/blob/bf0ca6ece4e73494625e7950be3e259b6260774c/lib/kindleunpack.py#L688)). In a dictionary the target is usually the start of another entry's article (MW's "went": `past tense of` a link to the first `GO`), sometimes front matter (the guide's `<reference … filepos=…/>`, a table of contents).

## 9. KF8 and DRM

- **KF8-only** (AZW3-style): record 0's file version is 8 ([KU `isK8` L773-774](https://github.com/kevinhendricks/KindleUnpack/blob/bf0ca6ece4e73494625e7950be3e259b6260774c/lib/mobi_header.py#L773-L774)). KU and LM both ignore the orth and inflection index fields in a KF8 header ([KU L604, L642-645](https://github.com/kevinhendricks/KindleUnpack/blob/bf0ca6ece4e73494625e7950be3e259b6260774c/lib/mobi_header.py#L642-L645); LM's `mobi_is_dictionary` requires a version under 8). We have no KF8 dictionary to check what its header declares.
- **Combined MOBI 6 + KF8**: record 0 is a MOBI 6 header; an 8-byte record holding `BOUNDARY` separates the parts, and the KF8 part's own record 0 follows it. EXTH 121 gives that record's number ([KU `kindleunpack.py` L903-930](https://github.com/kevinhendricks/KindleUnpack/blob/bf0ca6ece4e73494625e7950be3e259b6260774c/lib/kindleunpack.py#L903-L930); [LM `mobi_get_kf8boundary_seqnumber` L3021-3038](https://github.com/bfabiszewski/libmobi/blob/906274205c11944b628da1c553b255acb1af7c55/src/util.c#L3021-L3038), which checks the record before it for `BOUNDARY`). The MOBI 6 part is a complete book by itself: its text records, indexes and images are those record 0 names, and its resources end at the boundary.
- **DRM**: a non-zero encryption field. The text records are encrypted; the headers and indexes are not.

None of the three reference files is encrypted or has a KF8 part, and none has EXTH 121.

## 10. The reference files

Three real dictionaries, all readable.

| | En-Ru (Dsl2Mobi) | Collins English Dictionary 13e | Merriam-Webster's Advanced Learner's |
|---|---|---|---|
| Size, records | 39.7 MB, 22,996 | 17.2 MB, 19,529 | 15.6 MB, 22,380 |
| Header length, file version, min version | 232, 7, 7 | 264, 7, 7 | 232, 6, 6 |
| Encoding | 65001 | 65001 | 1252 |
| Compression | PalmDOC | HUFF/CDIC: 1 HUFF, 26 CDIC, 51,310 phrases | HUFF/CDIC: 1 HUFF, 21 CDIC, 41,969 phrases |
| Extra-data flags | 0x3 | 0x3 | 0x6 (no multibyte bit) |
| Text records, text length | 22,943, 93,970,945 | 19,408, 79,200,985 | 21,811, 88,229,152 (records give 88,440,408) |
| Creator (EXTH 204–207) | 1, 6.2.43 | 200, 2.9.0 | none |
| Title | none in EXTH 503; full name "Kindle (En-Ru)" | EXTH 503 | EXTH 503 |
| Other EXTH | 103 description | 100, 101, 524 `en`, 531/532 `en-gb`, 208 watermark | 100, 101, 108 calibre, 208 watermark |
| Languages in the header | 0x09 → 0x19 | 0x809 → 0x809 | 0x09 → 0x09 |
| Orth index | record 22945; 37 data records; 117,591 entries; 65002 keys, ORDT2 of 181 (8-bit); tags 1, 2, 42 | record 19410; 50 data records; 163,177 entries; 65002, ORDT2 of 232 (8-bit); tags 1, 2, 22, 42 | record 21828; 22 data records; 61,191 entries; plain cp1252 keys, 2 control bytes; tags 1, 2, 4, 5, 22, 42, 69, 70, 71 |
| Inflection index | record 22983: 3,751 groups, 2,039 rules | record 19464: 11,592 groups, 8,053 rules | record 21914: 530 groups, 335 rules |
| Images | from record 22990: 1 GIF | from record 19502: 21 JPEG (and a RESC among them) | from record 21946: 427 GIF, 2 JPEG |
| `filepos` links | about 15,700 | about 25,800 | about 17,500 |

Markup:

- **En-Ru**: plain `font`, `b`, `div` (with `width="9"`, `"27"`… as indents), `span`. Every entry ends with `<img recindex="00001"/>` and a separator table. A front page with `<a onclick="index_search('dic')">`, `<mbp:pagebreak/>`, and a guide with `onclick="index_search()"`.
- **Collins**: `p` (with `height` and `width` attributes), `span`, `font`, `blockquote`, `<defanghtml>`, 17 `<img recindex>` in the front matter only, a guide entry `onclick="index_search(…)"`.
- **MW**: `<mbp:nu>`, `<mbp:section>`, `<mbp:frameset>`, `<vr>`, `<tts>`, `<frontmatterhead>`, `blockquote`, `<caption>`, forms with `onload` inputs, `onclick`, the trailing `<SCRIPT>`, and the IPA as image glyphs in three resolutions.

Oddities:

- MW's text-length overrun (section 3).
- HUFF/CDIC records of varying size (section 3).
- Split UTF-8 characters at PalmDOC record boundaries (section 3).
- MW's self-redirects and empty rules (sections 5 and 6).

## Recommendation

**Write our own reader crate.** No Rust crate reads the orth or inflection indexes: `mobi` 0.8 (MIT) decompresses PalmDOC and HUFF/CDIC and reads EXTH, but has no INDX support and strips trailing entries wrongly; `boko` (GPL-3.0) parses INDX for navigation only. `kindling-mobi` (MIT), a kindlegen-style writer of dictionaries with ORDT, inflections and HUFF/CDIC, is a candidate for generating test fixtures, never for the app.

For our reader, from the above:

- Parse record 0 and EXTH; refuse DRM (non-zero encryption) and KF8-only (file version 8); in a combined file, read only the MOBI 6 part.
- Strip trailing entries as the flags say, then decompress; join the records and clamp to the text length before decoding to a string.
- Bound every hostile input: decompressed records, article length, HUFF code lengths (1 to 32), CDIC phrase recursion (depth 20, as LM), varint length, and every offset (IDXT, entries, ORDT, CNCX) to its record.
- Because HUFF/CDIC record sizes vary, locate an article by record number, offset in the record and length, computed once when indexing (which decompresses the whole text anyway), so opening a dictionary never decompresses the text.
- Apply inflection rules to the headword's bytes in the inflection index's encoding; drop a form whose rule fails or that equals its headword.
- Ignore other tags, the ligature table and the other indexes.

Not settled by the reference set: what a KF8-only dictionary's header declares at 0x28, an orth index without tag 2, the older tag-7 inflection scheme, and whether any rule uses `0x0A` (where KU and LM disagree).
