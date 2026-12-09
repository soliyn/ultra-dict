# Third-party notices

ultra-dict is licensed under AGPL-3.0-only (`LICENSE`). This file lists third-party code vendored into this repository, plus code we ship whose notice its own package leaves out, and the notice each one requires. Other dependencies fetched by Cargo or bun carry their own licences, and are not listed here yet. Shipping all notices with the installed app is pre-release work (`docs/spec-v1.md`, "Scope").

## mdict-rs

- Where: inside the `mdictlib` 0.2.8 crate (fetched by Cargo, MIT as published), which reads MDict files.
- Why it's listed: about half of `mdict-rs`'s distinctive source lines appear verbatim in `mdictlib`, which doesn't credit it (issue #2). We treat that code as `mdict-rs`'s and give its notice here.
- Licence: AGPL-3.0-only, the same licence as ultra-dict. Full text: `LICENSE`.
- Source: https://github.com/Initsnow/mdict-rs

```text
mdict-rs
Copyright (C) 2026 Initsnow

Licensed under the GNU Affero General Public License, version 3 only
(AGPL-3.0-only).
```

## KindleUnpack and libmobi (references)

- Where: `crates/mobi/`, our Kindle (MOBI) dictionary reader, written for this project. Its HUFF/CDIC decompression (`huff.rs`), INDX index reading (`index.rs`) and inflection rules (`infl.rs`) follow these two projects' readers as references, as `docs/research/mobi-format.md` records line by line; neither project's code is vendored.
- Why it's listed: to credit the projects whose readers the format's undocumented parts were learnt from.
- KindleUnpack: GPL-3.0, https://github.com/kevinhendricks/KindleUnpack (at `bf0ca6e`).
- libmobi: LGPL-3.0-or-later, https://github.com/bfabiszewski/libmobi (at `9062742`).

## libspeex 1.2.1

- Where: `crates/speex/vendor/` (unmodified; see `VENDORED.md` there).
- Used for: decoding Speex (`.spx`) pronunciations to WAV.
- Licence: BSD-3-Clause. The full notice is `crates/speex/vendor/COPYING`, and it must be reproduced with every binary distribution:

```text
Copyright 2002-2008 	Xiph.org Foundation
Copyright 2002-2008 	Jean-Marc Valin
Copyright 2005-2007	Analog Devices Inc.
Copyright 2005-2008	Commonwealth Scientific and Industrial Research
                        Organisation (CSIRO)
Copyright 1993, 2002, 2006 David Rowe
Copyright 2003 		EpicGames
Copyright 1992-1994	Jutta Degener, Carsten Bormann

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions
are met:

- Redistributions of source code must retain the above copyright
notice, this list of conditions and the following disclaimer.

- Redistributions in binary form must reproduce the above copyright
notice, this list of conditions and the following disclaimer in the
documentation and/or other materials provided with the distribution.

- Neither the name of the Xiph.org Foundation nor the names of its
contributors may be used to endorse or promote products derived from
this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
``AS IS'' AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL THE FOUNDATION OR
CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF
LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING
NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS
SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```
