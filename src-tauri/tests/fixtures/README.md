# Test dictionaries

Tiny MDict and DSL dictionaries, and a Lingvo sound archive, for the automated Rust tests (see `docs/spec-v1.md`, "Testing"). Each dictionary has its own folder, because companion `.mdd` volumes and loose resource files are found by looking next to the `.mdx`.

## Regenerating

The files are generated, never hand-edited. The generator is `tools/make-fixtures` (a standalone Cargo crate using `mdictlib` 0.2.8's `MdxBuilder` and `MddBuilder`, the `speex` crate's encoder for Speex sounds, `vorbis_rs` (libvorbis with aoTuV) for the sound archive's Vorbis stream, and plain Rust for the DSL text). It also writes the Speex streams in `crates/speex/tests/fixtures`, the sound archive in `crates/lsa/tests/fixtures` the Kindle dictionaries in `crates/mobi/tests/fixtures` and the StarDict dictionaries in `crates/stardict/tests/fixtures`:

```sh
cd tools/make-fixtures
cargo run              # rewrite every fixture in this folder
cargo run -- --check   # exit non-zero if a committed fixture differs from a fresh build
```

Output is byte-for-byte deterministic, except the Vorbis streams of the sound archives (see `lsa/`), which `--check` compares by their index and what they decode to. Both modes then reopen every fixture and check the contents listed below: the MDict ones with `mdictlib`, the DSL ones by decoding their text independently of the app's reader. To change a fixture, edit `tools/make-fixtures/src/main.rs` and rerun.

`.gitattributes` marks this folder `-text`, so git never rewrites line endings here (that would break `--check`).

## Contents

All dictionaries are MDict v2.0 and UTF-8; they are zlib-compressed and unencrypted unless noted. MDD resource keys use the usual MDict form with a leading backslash (`\img\dot.png`).

### `basic/` — `basic.mdx` + `basic.mdd`

`Title` is `<b>Basic</b> Test Dictionary`. The HTML is there on purpose, to test stripping it for the display name.

| Headword(s) | What it covers |
|---|---|
| `Polish`, `polish` | case variants: separate rows |
| `resume`, `résumé` | diacritic variants: same folded key |
| `bank` ×2 | two entries for one headword; file order is `<sup>1</sup>` then `<sup>2</sup>` |
| `went` → `go` | `@@@LINK=` redirect |
| `ping` ↔ `pong`, `self` → `self` | redirect loops |
| `chain1` → … → `chain6` | 5 hops: resolves under the 5-hop limit |
| `chain0` → `chain1` → … | 6 hops: exceeds the limit |
| `hello` | links `basic.css`, shows `img/dot.png`, plays `sound://hello.wav`, and links `entry://go` |

`basic.mdd` holds `\basic.css`, `\img\dot.png` (4×4 PNG) and `\hello.wav` (0.1 s, 8 kHz, 8-bit PCM).

### `multivolume/` — `multi.mdx` + `multi.mdd` + `multi.1.mdd`

One headword, `volume`, which uses `multi.css` (only in `multi.mdd`), `img/v1.png` (only in `multi.1.mdd`) and `shared.css`. `shared.css` is in **both** volumes, as `/* volume 0 */` in `multi.mdd` and `/* volume 1 */` in `multi.1.mdd`. A correct volume-order lookup returns the `volume 0` copy.

### `loose-css/` — `loose.mdx` + `loose.css`, no `.mdd`

One headword, `loose`, which links `loose.css`. That file is a plain file next to the `.mdx`.

### `untitled/` — `untitled.mdx`

One headword, `nameless`, and no `Title` header, so the display name falls back to the file name.

### `icon/` — `icon.mdx` + `icon.bmp`

One headword, `icon`. Beside it is `icon.bmp` (a 1×1 24-bit BMP), the picture of the same name that serves as the dictionary's icon.

### `encrypted/` — `encrypted.mdx` (substitute)

This stands in for a registration-key dictionary (`Encrypted="1"`). `MdxBuilder` refuses to write encryption, and a real registration-key file can't be committed under a free licence. So the generator builds a plain dictionary (one headword, `secret`) and adds `Encrypted="1"` to its header XML, recomputing the header length and Adler-32 checksum.

The header says the keyword-section header is encrypted, so a reader must reject the file before reading any keys. `mdictlib` fails with `MissingPasscode`, the same error it gives a genuine file. The keyword header itself is **not** really encrypted. The fixture therefore tests detection and rejection only, not decryption, which v1 does not support anyway.

### `damaged/` — `damaged.mdx` (deliberately broken)

Eight headwords (`alpha` … `hotel`), each in its own **uncompressed** key block. After building, the generator changes the last letter of the last key block in place (`hotel` → `hotem`). The header and key-block index are untouched, so the file opens, reports 8 headwords and enumerates the first seven; reading the last block then fails because its keys no longer match the index summary. It tests that a failed import leaves no headwords behind.

### `scripts/` — `scripts.mdx` + `scripts.mdd` + `loose.js`

One headword, `probe`, for the "Allow scripts" isolation check (`tools/isolation-check`). The entry has three scripts, and each one replaces a "did not run" line when it runs: an inline script, `probe.js` (only in `scripts.mdd`) and `loose.js` (a plain file beside the `.mdx`). `probe.js` also tries every route from the frame to the app and its backend, and writes the outcome into the page. Routes that could change anything call `add_file` with a marker path (`ultra-dict-ipc-probe-<route>.mdx`).

### `speex/` — `speex.mdx` + `speex.mdd` + `loose.spx`

One headword, `hello`, whose sound links point at Speex files, for serving Speex as WAV. `speex.mdd` holds `\hello.spx` (Ogg Speex, narrowband, 8 kHz), `\broken.spx` (the text `not a Speex stream`) and `\tone.ogg` (an Ogg stream that isn't Speex). `loose.spx` (Ogg Speex, wideband, 16 kHz) is a plain file beside the `.mdx`. The Speex files are 0.3 s triangle waves encoded with the vendored libspeex. That encoder computes in floating point, so they are byte-for-byte reproducible on one platform but may differ on another compiler.

### `dsl/` — `basic.dsl`

A plain DSL (ABBYY Lingvo) dictionary in UTF-16LE with a byte-order mark, LF line endings and tab-indented card bodies, as Lingvo writes them. Its header declares `#NAME "Basic DSL Test"` and the index and contents languages. `make-fixtures` checks its byte-order mark, `#NAME` and headword lines; the format and library tests read the cards.

| Headword(s) | What it covers |
|---|---|
| `apple` | `[m1]`, `[m2]`, `[b]`, `[i]` and escaped brackets (`\[escaped\]`) |
| `bank` ×2 | two cards for one headword, in file order (`берег реки`, then `банк`) |
| `résumé` | a body holding `Ċ` (U+010A) and `ਕ` (U+0A15), whose UTF-16LE bytes include 0x0A without being a line feed |
| `fish \(n.\)` | escaped parentheses in a headword, looked up as `fish (n.)` |
| `crlf` | a card whose lines end in CRLF |

### `dsl/headwords.dsl`

Every way a DSL card declares its headwords, in UTF-16LE like `basic.dsl`. `make-fixtures` checks its headword lines and the subentry block. Its icon is `headwords.png`, the picture of the same name beside it.

| Headword line(s) | What it covers |
|---|---|
| `colo(u)r` | an optional part: found as `colour` and `color`; the heading shows `colo(u)r` |
| `{to }abjure` | an unsorted part: found as `abjure` only; the heading shows `to abjure` |
| `car`, `automobile` | one card with two headword lines, holding the subentry `@ car park` (its own block, closed by a lone `@`) and a line after it that belongs to the card again |
| `{{editor's note}}tea` | a comment in the headword, and in the body both a one-line comment and one over two lines |
| `a(b)(c)(d)(e)(f)` | five optional parts, 32 spellings, capped at 16 |

### `dsl/markup.dsl`

Three cards in UTF-16LE. Its header names its icon, `#ICON_FILE "markup-icon.png"` (a 4×4 PNG beside it). `cat` uses every kind of markup in one card: `[b]`, `[p]`, `[t]` around escaped brackets, `[s]` for a sound (`cat.wav`) and a picture (`cat.png`), `[trn]`, `[c red]`, `[i]`, `[ex]`, `[lang id=1033]`, `[com]`, `[ref]`, `<<…>>` and `[url]`. Its translation line is misnested the way Lingvo dictionaries often are: `[trn][c red]кот, [i]кошка[/c] (domestic)[/i][/trn]`. `dog` and `hot dog` are the targets of its references. `make-fixtures` checks the headword lines and the misnested line.

`dsl/markup_abrv.dsl` is its abbreviations file: `n` means `noun` (the tooltip of `cat`'s `[p]n[/p]`), and `сущ.` means `[i]имя[/i] существительное`. A folder scan must not add it as a dictionary.

`dsl/markup.ann` is its annotation, in UTF-8 without a byte-order mark: a `#NAME` directive the description leaves out, then two lines of text, one with `&` and `<b>` that must come out escaped.

### `dsl-resources/` — pictures and sounds shipped with DSL dictionaries

Two one-card dictionaries whose `cat` card shows `cat.png`, and plays `sounds/cat.wav` and `missing.wav` (which neither has):

- `zipped.dsl` keeps its resources in the archive `zipped.dsl.files.zip` (entries stored uncompressed, dated 1980-01-01 and marked as made on Unix, so the file is the same on every platform).
- `foldered.dsl.dz` (dictzip) keeps them in the folder `foldered.dsl.dz.files/`.

The picture is a 4×4 PNG and the sound the same square wave as `basic/`'s `hello.wav`. `make-fixtures` checks the archive's entries and the folder's sound.

### `dsl-encodings/` — one small DSL dictionary per encoding

All but `latin.dsl` hold the same text (`#NAME "Encodings DSL Test"`, then the cards `кошка` and `собака`), so they must read the same as `utf16le.dsl`. The headwords are Russian, so a wrong guess of the encoding shows. `make-fixtures` decodes each file independently of the app's reader and checks its text.

| File | Encoding | How the reader tells |
|---|---|---|
| `utf16le.dsl` | UTF-16LE | byte-order mark |
| `utf16le-no-bom.dsl` | UTF-16LE | zero bytes in the high halves |
| `utf16be.dsl` | UTF-16BE | byte-order mark |
| `utf8.dsl` | UTF-8 | byte-order mark |
| `utf8-no-bom.dsl` | UTF-8 | decodes cleanly as UTF-8 |
| `cp1251.dsl` | Windows-1251 | the last resort |
| `latin.dsl` | Windows-1252 | its `#CODEPAGE "Latin"` header; one card, `café`, which the Windows-1251 fallback would read as `cafй` |

### `dsl-dz/` — `dsl/basic.dsl` compressed

- `basic.dsl.dz`: a dictzip file whose `RA` extra field lists chunks of only 64 uncompressed bytes, so most cards cross a chunk boundary and multi-chunk reads are tested.
- `no-index.dsl.dz`: plain gzip with no `RA` field, which a reader can only decompress from the start.

`make-fixtures` writes both from the `basic.dsl` text. It checks that each decompresses to `basic.dsl`, and that the chunk sizes in `basic.dsl.dz`'s table add up to its deflate stream.

### `dsl-sounds/` — `sounds.dsl` + `named.dsl` + `low.wav`

A one-card DSL dictionary (`#NAME "Sounds DSL Test"`, UTF-16LE), for sounds falling back to sound archives. Its `high` card plays `High.wav`, which only `lsa/tones.lsa` has (as `high.wav`), `low.wav`, which both that archive and the loose file beside the dictionary have (the same square wave as `basic/`'s `hello.wav`, so the dictionary's own copy must win), and `missing.wav`, which nothing has, and shows `high.png`, which nothing has either.

`named.dsl` (`#NAME "Named Sounds DSL Test"`, UTF-16LE) has the same `high` card playing only `High.wav`, and names its archive with `#SOUND_DICTIONARY "Other"`. The library tests pair it with `tones.lsa` and a second archive, written by the test, whose one sound is also `High.wav`, to show the named archive answering first.

`make-fixtures` checks both files' byte-order mark and card, `named.dsl`'s header, and the loose sound.
### `lsa/` — `tones.lsa`

A Lingvo sound archive (ABBYY's `.lsa`, see `docs/research/lsa-format.md`): the `L9SA` index of five sounds, then one mono 16 kHz Ogg Vorbis stream of 18,500 samples, in pages of at least 256 bytes so that it spans several. Each sound is a triangle wave of its own pitch and length, whose period is a whole number of samples:

| Name | Start | Length | Tone | What it covers |
|---|---|---|---|---|
| `low.wav` | 0 | 4,000 | 400 Hz | the first record, which has no start and the `00 FF` marker |
| `Mid.wav` | 4,000 | 6,000 | 800 Hz | a capital letter; a page boundary falls inside it |
| `empty.wav` | 10,500 | 0 | | a zero-length sound, after 500 silent samples |
| `high.wav` | 10,500 | 5,000 | 1,600 Hz | a later record with the `00 FF` marker |
| `last word.wav` | 15,500 | 3,000 | 2,000 Hz | a space in the name; it ends on the stream's last sample |

The other records have the `FF` marker. `make-fixtures` checks the index, that the stream follows it, that each sound decodes (with the `lsa` crate) to its length and pitch, that a page ends inside `Mid.wav` and that the last page ends on the last sound's last sample. The `lsa` crate's tests decode the same file (`crates/lsa/tests/fixtures/tones.lsa`). The Vorbis encoder computes in floating point, so its stream differs between platforms (Windows and Linux builds do). `--check` therefore requires the index to match a fresh build byte for byte, and accepts any stream that decodes to the sounds above. The encoder is used only here; the app decodes with Symphonia.

### `mobi/` — `basic.mobi` + `plain-keys.mobi` + `inflections.mobi` + `markup.mobi`

Kindle (MOBI 6) dictionaries (see `docs/research/mobi-format.md`), written byte by byte by `tools/make-fixtures/src/kindle.rs` (`kindling-mobi` builds whole books through kindlegen's choices and can't give this control of the bytes). Both are PalmDOC-compressed UTF-8 text in 4096-byte records, each record ending with trailing entries for extra-data flags `0x3`: the multibyte bytes (a copy of the continuation bytes the next record starts with, then their count) and one 3-byte entry. The orthographic index has tags 1 (start) and 2 (length) only.

`basic.mobi` (EXTH 503 title "Basic Kindle Test Dictionary", full name "Basic Kindle (full name)") has ORDT2 keys (code 65002, one byte per key unit):

| Headword | What it covers |
|---|---|
| `apple` | a plain article, with Cyrillic in it |
| `bank` ×2 | homographs: two orth entries, `<sup>1</sup>` then `<sup>2</sup>` in index (and text) order |
| `кот` | a Cyrillic key through ORDT2; it comes before `long` in the text but after it in the index |
| `long` | 2,100 × `ж`: its article runs from the first text record into the second, and the boundary splits a `ж` |

The text starts with front matter (`<mbp:pagebreak/>` included), padded so that the boundary falls inside a character.

`plain-keys.mobi` (no EXTH, full name "Plain Keys Test") has plain UTF-8 keys (code 65001): `apple` (text bytes 12 to 44) and `кот` (44 to 75), in one text record.

`inflections.mobi` (no EXTH, full name "Inflections Test", ORDT2 keys, one text record) adds orth tag 42 (bits `0x18`) and an inflection index after the orth index (code 65001, TAGX tags 5, 26 and 27 as kindlegen writes them; one data record: a group entry per inflection group, empty key, tag 5 all 0 with no CNCX, tag 26 its rules, using the byte-count form for three or more values; then one entry per distinct rule, the rule as its key):

| Headword | Rules (bytes) | Forms |
|---|---|---|
| `run` | `02 s`, `02 g n i n`, `03 n u 02 n a`, `03 x` (delete mismatch), `05 s` (no opcode), empty (the headword), `02 s` again | `runs`, `running`, `ran` |
| `house` *n.*, `house` *v.* | noun: `02 s`; verb: group `02 s`, group `02 g n i 03 e`, `01 r e 02 s` | `houses` (from both), `housing`, `rehouses` |
| `leave` | `02 s`, `03 e v a e 02 t f e` | `leaves`, `left` |
| `left` | none: its own article, and a form of `leave` | |
| `mother-in-law` | `11 s` (cursor 7 back) | `mothers-in-law` |
| `unwind` | `04 u n 01 r e` | `rewind` |
| `кошка` | `03 B0 D0 02 B8 D0`, `03 B0` (half a character), `13 13 s` (cursor before the start) | `кошки` |

`metadata.mobi` and `untitled.mobi` (plain UTF-8 keys, one article, `apple`) are for the title and the dictionary's details. `metadata.mobi` has EXTH 503 "Metadata Test" (full name "Metadata Test (full name)"), two authors (EXTH 100 "Jane Doe", "John Roe"), a publisher (101 "Test Press"), a description (103 "A `<b>test</b>` dictionary."), a cover offset (201, which must not become the icon), the creator tool (204 = 200, kindlegen for Windows; 205–207 = 2.9.0; 535 build tag "0730-890adc2"), and the languages 524 "en", 531 "en-gb" and 532 "ru", which win over the header's locale codes. `untitled.mobi` has no EXTH, an empty full name and locale codes 0 (none), so its title is its file name and it declares nothing else; `make-fixtures` checks both read back with their metadata. The other fixtures' locale codes are English (`0x09`) to Russian (`0x19`).

`make-fixtures` reads these back through the `mobi` crate and checks every key, start, length and article, and `inflections.mobi`'s forms. The `mobi` crate's tests read the same files (`crates/mobi/tests/fixtures/`).

`markup.mobi` (no EXTH, full name "Markup Test", plain UTF-8 keys, one text record; only the app's tests read it) holds one article per kind of markup the adapter cleans up. Its front matter holds a search guide (`<guide>` with an `onclick` reference) and an `onclick` link. `make-fixtures` reads every article back as written.

| Headword | What it covers |
|---|---|
| `mbp` | `<mbp:frameset>`, `<mbp:section>`, `<mbp:nu>`, `<vr>`, `<tts>`, `<frontmatterhead>`, `<defanghtml>`, and two page breaks (`<mbp:pagebreak/>`, `<MBP:PAGEBREAK />`) |
| `unsafe` | `onclick` and `OnMouseOver` attributes, a `<script>` holding `"<b>"`, an upper-case `<SCRIPT>`, a form with a hidden `onload` input, a ` JavaScript:` link, an `onerror` image |
| `wrapped` | the article inside `<html>`, a `<head>` with a guide, and a `<body>` with margins, as MW repeats them |
| `spacing` | `width` and `height` on `div`, `p` and `blockquote` (unitless, `em`, zero, negative; a `style` of its own), invalid values, and the `width`/`height` of a table, a cell (`widht` misspelt, as in the reference set), a rule and an image |
| `styled` | `<font>`, `<b>`, `<blockquote align>`, a `<b>` misnested in a `<span>`, and formatting elements left open at the end |

#### `mobi/links.mobi`

`links.mobi` (no EXTH, full name "Links Test", plain UTF-8 keys; only the app's tests read it, generated by `kindle_links.rs`) has the articles cat, dog, dog (homographs) and ice cream, linking to each other by `filepos` (ten digits, quoted or not): to another entry's start, into the middle of a homograph, to the same entry, to a homograph of the word shown, to the front matter, to the back matter, past the text and to no number at all. `make-fixtures` checks every article lies where the links say.

#### `mobi/redirects.mobi`

Plain UTF-8 keys, full name "Redirects Test", no EXTH. Its orthographic index adds tag 22 (one value, control bit `0x04`): article-less entries redirecting to another entry by its global number. In index order:

| # | Key | What it is |
|---|---|---|
| 0 | `24/7` | redirect to 9, `twenty-four-seven` |
| 1 | `3-D` | an article |
| 2 | `3-D` | redirect to 1, its own key (the app leaves it out) |
| 3 | `A` | redirect to 4, `a` (a key folding alike) |
| 4 | `a` | an article |
| 5 | `home` | redirect to 7, the second of the homographs `house` |
| 6, 7 | `house` ×2 | homographs, `<sup>1</sup>` then `<sup>2</sup>` |
| 8 | `nowhere` | redirect to 999, past the index (the app leaves it out) |
| 9 | `twenty-four-seven` | an article |

`make-fixtures` reads it back and checks every key, article and redirect number.

#### `mobi/images.mobi`

Plain UTF-8 keys, full name "Images Test", no EXTH, written by `tools/make-fixtures/src/kindle_images.rs`: a book of `kindle.rs` with six records appended after its orth index and record 0's first image record (0x6C) pointing at the first of them (`docs/research/mobi-format.md` section 7). By `recindex`:

| # | Record |
|---|---|
| 1, 2, 3 | 1×1 GIFs, red, green and blue: one glyph in three resolutions |
| 4 | a `RESC` record, not an image (Collins has one among its JPEGs) |
| 5 | a JPEG's markers around a JFIF header, enough to sniff, not a picture |
| 6 | a 2×2 PNG |

| Headword | Its `<img>` |
|---|---|
| `glyph` | `lorecindex` 1, `recindex` 2, `hirecindex` 3, and an `align` |
| `picture` | `recindex=00005`, unquoted |
| `chart` | `lorecindex` 6 alone, and an `alt` |
| `fallback` | `recindex` 1 and `hirecindex` 4, which is no image |
| `missing` | `hirecindex` 99, past the file, and a `src` of its own |

`make-fixtures` reads every article back as written and every record by its `recindex`. The `mobi` crate's tests read the same file.

### `mobi/` — `drm.mobi`, `kf8-only.mobi`, `combined.mobi`, `ebook.mobi`

What isn't read as an ordinary MOBI 6 dictionary (`docs/research/mobi-format.md` section 9), written by `tools/make-fixtures/src/kindle_refusals.rs` from the books above:

| File | What it is |
|---|---|
| `drm.mobi` | `basic.mobi` with encryption 2 (only the flag; the text isn't encrypted) |
| `kf8-only.mobi` | `plain-keys.mobi` with file version 8 and no orth index declared, so that a folder scan must keep it by its version alone (no real KF8 dictionary was available to show what one declares) |
| `combined.mobi` | `plain-keys.mobi` as the MOBI 6 part, EXTH 121 naming the KF8 part's record 0, then the `BOUNDARY` record and a KF8 part of only a version-8 record 0 |
| `ebook.mobi` | a MOBI 6 book of plain text with no orth index |

`make-fixtures` checks each refusal's error, that `combined.mobi` reads as `plain-keys.mobi` does, and what the folder-scan peek says of each. The `mobi` crate's tests read the same files.

### `mobi/` — `huff.mobi` + `cp1252.mobi` + `damaged-article.mobi` + `damaged-huff.mobi`

Written by `tools/make-fixtures/src/kindle_huff.rs`, whose HUFF/CDIC coder is a canonical Huffman code over a phrase dictionary laid out as the reader decodes it: codes of up to 8 bits and longer ones, multi-byte phrases, one phrase stored compressed, and two CDIC records (256 phrases each).

- `huff.mobi` (EXTH title "HUFF/CDIC Test Dictionary"): HUFF/CDIC, UTF-8, ORDT2 keys, extra-data flags `0x3`. Its first two text records decompress to 4,090 and 4,065 bytes (as Collins's do), the first ending inside a `ж` of `long`'s 2,000. Headwords `apple`, `bank` ×2, `кот`, `long`, `wolf` (starting in record 2), `tea` (300 × "a cup of tea; ", crossing into record 3) and `zebra` (in record 3).
- `cp1252.mobi` (EXTH title "Windows-1252 Test — Café" and author "Jürgen Müller", in Windows-1252): HUFF/CDIC, Windows-1252 text and plain code-1252 keys (`café`, `naïve`, `résumé`, `zone`; articles with `—`, `“ ”`, `€` and `…`), extra-data flags `0x6` (two entries, no multibyte bytes), as Merriam-Webster's. Its one text record runs past the header's text length with a `<script>`, which isn't text.
- `damaged-article.mobi`: like `basic.mobi` (PalmDOC, flags `0x3`, ORDT2 keys), with its second text record damaged (it starts with a back-reference before the record's start). `broken`'s article covers that record and fails; `apple` (record 1) and `zebra` (record 3) read.
- `damaged-huff.mobi`: HUFF/CDIC, UTF-8, ORDT2 keys, no trailing entries; its text records decompress to 1,000 bytes each but the last, and the second starts with a phrase stored compressed as its own code, so it won't decompress and its size is unknown. `apple` (record 1) reads; `broken` runs from record 1 into record 2 and fails; `inside` (starting in record 2) and `zebra` (past 1,000 + 4,096 bytes, where taking the damaged record to be 4,096 bytes would place it in record 3) can't be located.

The `mobi` crate's fixtures also have `limits.mobi` (HUFF/CDIC): 257 records of two 32,767-byte phrases each (65,534 bytes, under the 64 KiB record limit; `huge`'s article covers 16 MiB + 1 byte of them), one of three (`over`, past the record limit) and one using a phrase stored compressed as its own code (`loop`, nested past the depth limit); `fine` reads.

`make-fixtures` reads all of them back through the `mobi` crate and checks every key, start and length, and every readable article.

### `stardict/` — StarDict dictionaries

Written byte by byte by `tools/make-fixtures/src/stardict.rs`: a `.ifo` of `key=value` lines (`version=2.4.2`, `wordcount`, `idxfilesize`, `bookname`, `sametypesequence`), a `.idx` of NUL-terminated words each with its article's offset and size (32-bit, big-endian), and an uncompressed `.dict` of the articles one after another. Each dictionary has its own folder, as its files share its base name.

- `stardict/plain/plain.ifo` ("Plain StarDict Test Dictionary", `sametypesequence=m`): plain-text articles. Words in `.idx` order: `apple` (offset 0, 43 bytes: `a round fruit`, CRLF, `of the rose family & <Malus>`), `banana` (43, 19: `a long yellow fruit`), `pome` (the same article as `apple`) and `кот` (62, 16: `кот: a tomcat`).
- `stardict/untitled/untitled.ifo`: the same without a `bookname` line.
- `stardict/types/types.ifo` ("StarDict Content Types Test Dictionary", no `sametypesequence`, so each field starts with its type character): `html` (`h`: `<p>An <b>HTML</b> article <script>…</script></p>`), `pango` (`g`: `<b>bold</b> &amp; <span foreground="red">red</span>`, LF, `next`), `apple` (two fields: `t` `'æpl` and `m` `apple, a fruit`), `neko` (`y` `ねこ` and `l` `old & text`) and `unsupported` (`k`, `w`, an upper-case `X` of 3 bytes with its length, and an unknown `q`).
- `stardict/xdxf/xdxf.ifo` ("XDXF StarDict Test Dictionary", `sametypesequence=x`): XDXF articles. `cat` has its `<k>` line, then a `<blockquote>` holding `<tr>`, `<abr>`, `<dtrn>`, `<c c="red">`, a `<kref>dog</kref>`, `<ex>` and `<co>`, then a `<c>` whose colour tries to inject a style, an unknown `<foo>` and `&quot;` references. `dog` has its `<k>` line, a `<dtrn>` and a `<b>` left open.

Synonyms (`tools/make-fixtures/src/stardict_syn.rs`):

- `stardict/synonyms/synonyms.ifo`: `plain` with a `synwordcount=6` line and a `.syn` file of NUL-terminated words, each followed by the number of the `.idx` record it stands for (32-bit, big-endian, counted from 0): `apples` (0, `apple`), `bananas` (1, `banana`), `котик` (3, `кот`), `pomes` (2, `pome`), then `ghost` naming record 4, which doesn't exist, and `cut` with only two of its four number bytes, where the file ends. The `stardict` crate's fixtures hold the same files as `synonyms.ifo`, `.idx`, `.dict` and `.syn`. `make-fixtures` reads every whole synonym back through the `stardict` crate with its target's offset and size, and checks the other two are dropped.

Details and damaged files, written by `tools/make-fixtures/src/stardict_damage.rs` from `plain`'s files:

- `stardict/details/details.ifo`: `plain` with `author=Jane Doe`, `email=jane@example.com`, `website=https://example.com/dictionary`, `date=2024.05.17`, `synwordcount=2` (no `.syn`) and `description=A <b>test</b> dictionary.<br>Second line.` added to its `.ifo`.
- `stardict/damaged/`, one folder of dictionaries under their own base names, for a folder scan and each damaged case:
  - `empty.ifo`: 0 bytes.
  - `wrong-magic.ifo`: a tree dictionary's `.ifo` (`StarDict's treedict ifo file`), no other files.
  - `no-idx.ifo` with `no-idx.dict` only, and `no-dict.ifo` with `no-dict.idx` only.
  - `truncated.*`: `plain` with the `.idx`'s last record (`кот`) missing its 4-byte size.
  - `out-of-range.*`: `plain` with a record `ghost` (offset 74, 10 bytes) running past the 78-byte `.dict`.
  - `oversized.*`: `plain` with a record `huge` (offset 0, 16 MiB), one byte more than a locator holds.
  - `invalid-utf8.*`: one record `caf\xE9` (Latin-1 `é`) for the article `caf\xE9 au lait`.

`stardict/media/` holds two dictionaries sharing the folder's `res/` and the loose files beside them:

- `media.ifo` ("Media StarDict Test Dictionary", `sametypesequence=r`): one word, `apple`, whose resource list is `img:pic/apple.png`, `snd:apple.wav` (CRLF-ended), `vdo:film 1.avi`, `att:notes&more.txt`, an empty line and `readme#1.txt` (no prefix). The video, the attachment and the unprefixed file don't exist.
- `inline.ifo` ("Inline Media StarDict Test Dictionary", `sametypesequence=WP`): one word, `chime`, whose 930-byte article (offset 0) is the WAV's length (844, big-endian), the WAV (the computed square wave) and an 82-byte 2×2 red-and-white PNG.
- `res/pic/apple.png` (2×2 red), `res/apple.wav` (the square wave) and `res/both.png` (2×2 green); beside the `.ifo` files, `both.png` (2×2 blue, which `res/both.png` hides) and `beside.png` (3×3 blue). No `mid.wav` anywhere, so it comes from the `lsa/` archive's `Mid.wav`.

Written by `tools/make-fixtures/src/stardict_compressed.rs`, each with `plain`'s words and articles under its own `bookname`:

- `stardict/compressed/` ("Compressed StarDict Test Dictionary"): `compressed.idx.gz` is the `.idx` as plain gzip, and `compressed.dict.dz` the `.dict` as dictzip with 16-byte chunks, so both `apple`'s and `кот`'s articles cross chunk boundaries.
- `stardict/offsets64/` ("64-bit StarDict Test Dictionary"): `version=3.0.0` with `idxoffsetbits=64`, its `.idx` offsets 64-bit (`idxfilesize` 73).
- `stardict/unknown-version/` ("Unknown Version StarDict Test Dictionary"): `version=2.5.0`, which is refused.

The `stardict` crate's fixtures (`crates/stardict/tests/fixtures/`) are `plain.ifo`, `plain.idx` and `plain.dict`, `types.ifo`, `types.idx` and `types.dict`, `xdxf.ifo`, `xdxf.idx` and `xdxf.dict`, and `compressed.*`, `offsets64.*` and `unknown-version.*`, the same files. `make-fixtures` reads them all back through the `stardict` crate: the title, every word, and every article; for `stardict/media/`, the media each article names, `res/both.png` winning, and the inline data served by the paths its article gives it.

### Not covered

- MDX v1.2 files and LZO compression: `MdxBuilder` writes only v2.0 with zlib or no compression. These are covered by the manual reference set instead.
- Key-index encryption (`Encrypted="2"`): the builder can't write it.

## Licence

Everything in this folder was written for this project: the dictionary text, the CSS, the PNG pixels (computed), the WAV samples (computed square wave) the Speex sounds and the sound archive (computed triangle waves). It is released under CC0 1.0 (public domain dedication). The generator in `tools/make-fixtures` is AGPL-3.0-only, like the rest of the repository.
