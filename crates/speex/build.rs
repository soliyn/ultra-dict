//! Compiles the vendored libspeex (vendor/, see vendor/VENDORED.md) in
//! floating point, with `config/` standing in for the files its autotools
//! build would generate. The source list is `libspeex_la_SOURCES` from
//! vendor/libspeex/Makefile.am, without the optional Vorbis psychoacoustic
//! model and its FFT.

const SOURCES: &[&str] = &[
    "bits.c",
    "cb_search.c",
    "exc_10_16_table.c",
    "exc_10_32_table.c",
    "exc_20_32_table.c",
    "exc_5_256_table.c",
    "exc_5_64_table.c",
    "exc_8_128_table.c",
    "filters.c",
    "gain_table.c",
    "gain_table_lbr.c",
    "hexc_10_32_table.c",
    "hexc_table.c",
    "high_lsp_tables.c",
    "lpc.c",
    "lsp.c",
    "lsp_tables_nb.c",
    "ltp.c",
    "modes.c",
    "modes_wb.c",
    "nb_celp.c",
    "quant_lsp.c",
    "sb_celp.c",
    "speex.c",
    "speex_callbacks.c",
    "speex_header.c",
    "stereo.c",
    "vbr.c",
    "vq.c",
    "window.c",
];

fn main() {
    let mut build = cc::Build::new();
    build
        .include("config")
        .include("vendor/include")
        .define("HAVE_CONFIG_H", None)
        .warnings(false);
    for source in SOURCES {
        build.file(format!("vendor/libspeex/{source}"));
    }
    build.compile("speex");
    println!("cargo:rerun-if-changed=config");
    println!("cargo:rerun-if-changed=vendor");
}
