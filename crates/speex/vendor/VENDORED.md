# Vendored libspeex

These are the unmodified Speex codec library sources:

- Source: <https://github.com/xiph/speex>, tag `Speex-1.2.1` (commit `5dceaaf3e23ee7fd17c80cb5f02a838fd6c18e01`, 2022-06-11).
- Copied: `COPYING`, `libspeex/*.c`, `libspeex/*.h` and `libspeex/Makefile.am` (without the `testenc*.c` test programs), and `include/speex/*.h` with `speex_config_types.h.in`.
- Licence: BSD-3-Clause, in `COPYING`. The notice must ship with any binary built from these files; see `THIRD-PARTY-NOTICES.md` at the repo root.

Nothing in this folder is edited. The files libspeex's autotools build would generate (`config.h`, `speex_config_types.h`) are written by hand in `../config/`, and `../build.rs` lists the files compiled. Speex is finished (1.2.1 is its last release), so updates are unlikely.

## Updating

1. Check out the new tag of `xiph/speex`.
2. Replace `libspeex/`, `include/speex/` and `COPYING` here with its copies, leaving out the `testenc*.c` files again.
3. Compare `libspeex_la_SOURCES` in the new `libspeex/Makefile.am` with `SOURCES` in `../build.rs`, and the new `speex_config_types.h.in` with `../config/speex_config_types.h`.
4. Update the tag and commit above, then run `cargo test` in `crates/speex` and `cargo run -- --check` in `tools/make-fixtures`.
