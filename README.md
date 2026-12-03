# Ultra Dict

A desktop dictionary app. Add your dictionary files, a single file or a whole folder, and look a word up in all of them at once. Each dictionary's article is rendered with its own styles, images and sounds.

v1 reads MDict dictionaries (`.mdx`, with their `.mdd` resource files) and ABBYY Lingvo DSL dictionaries (`.dsl` or compressed `.dsl.dz`, with their abbreviations, annotation and `.files.zip` resources), and plays the pronunciations in ABBYY Lingvo sound archives (`.lsa`). It's built for Windows first, and it also builds on macOS and Linux.

- **Library:** dictionaries are used where they are, never copied. Each one is indexed once, in the background, when it's added or its file changes. You can enable, disable, reorder, rename and re-locate them, and each shows its icon.
- **Search:** results appear as you type and ignore case and accents. A typo gets "did you mean" suggestions.
- **Articles:** one section per dictionary, in your order. Redirects are followed, links open the linked word, and "see also" links lead to other spellings. Sounds play, Speex (`.spx`) included, and a sound a dictionary lacks is played from a sound archive in the library. Looking a word up also shows a play row from each sound archive that has it. Back/forward history, a recent-lookups list, and pop-out windows.
- **Safety:** dictionary scripts are off by default. A dictionary allowed to run scripts still can't reach the rest of the app.

The design and its decisions are in [`docs/spec-v1.md`](docs/spec-v1.md).

## Building

Needs [Rust](https://rustup.rs/), [Bun](https://bun.sh/) and the [Tauri prerequisites](https://tauri.app/start/prerequisites/) for your platform.

```sh
bun install
bun run tauri dev     # run the app
bun run tauri build   # build an installer
```

Tests run with `cargo test` from `src-tauri/`, `crates/speex/`, `crates/dsl/` and `crates/lsa/`. [`CLAUDE.md`](CLAUDE.md) lists the other commands and describes the architecture.

## License

ultra-dict is licensed under the GNU Affero General Public License, version 3 only (AGPL-3.0-only). See [`LICENSE`](LICENSE), and [`THIRD-PARTY-NOTICES.md`](THIRD-PARTY-NOTICES.md) for the third-party code it includes. The app shows every dependency's licence under Help > About.
