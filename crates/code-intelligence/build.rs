// Vendored-grammar-C build for the Track B (colbymchenry/codegraph) B1 languages
// that have no crates.io grammar crate: the kernel compiles these grammars from
// vendored C (codegraph-kernel/build.rs) and there is no crates.io release that
// carries the exact pinned tables, so we do the same here.
//
// Each grammar directory is the upstream kernel's `grammars/<lang>` (MIT, pin
// 2571b3d1), byte-identical to the kernel's vendored sources; the per-grammar
// provenance (sha256 of the generated C) was recorded in the migration ledger
// (retired 2026-12; retained in git history). Compilation is feature-gated on
// `parser-b2-batch2` so the default build only pays for it when opted in.
//
// `char` is signed on this target family (x86_64, Windows), matching the
// kernel's `c_build()` (the kernel probes the compiler and refuses an unsigned
// `char`); no `-fsigned-char` flag is needed here.

fn c_build() -> cc::Build {
    let mut b = cc::Build::new();
    b.warnings(true);
    b.extra_warnings(true);
    b.flag_if_supported("-fsigned-char");
    b.flag_if_supported("-Wno-unused-parameter");
    b.flag_if_supported("-Wno-unused-but-set-variable");
    b.flag_if_supported("-Wno-trigraphs");
    b.flag_if_supported("-utf-8"); // msvc
    b
}

fn feature_on(name: &str) -> bool {
    std::env::var(format!(
        "CARGO_FEATURE_{}",
        name.to_uppercase().replace('-', "_")
    ))
    .map(|v| v == "1")
    .unwrap_or(false)
}

fn main() {
    if !feature_on("parser-b2-batch2") {
        return;
    }

    // nix — vendored C (kernel `grammars/nix`; nix-community 3d0173d regenerated
    // at ABI 15, tree-sitter-cli 0.25.10). parser.c 0f185844, scanner.c 45e12521.
    let mut nix = c_build();
    nix.include("grammars/nix");
    nix.file("grammars/nix/parser.c");
    nix.file("grammars/nix/scanner.c");
    nix.compile("tree-sitter-nix");
    println!("cargo:rerun-if-changed=grammars/nix");

    // vbnet — vendored C (kernel `grammars/vbnet`; govindbanura/tree-sitter-vbnet
    // 538b708 + this repo's scanner patch, tree-sitter-cli 0.25.10). parser.c
    // d0c29e9a (41 MB), scanner.c 51a81d66.
    let mut vbnet = c_build();
    vbnet.include("grammars/vbnet");
    vbnet.file("grammars/vbnet/parser.c");
    vbnet.file("grammars/vbnet/scanner.c");
    vbnet.compile("tree-sitter-vbnet");
    println!("cargo:rerun-if-changed=grammars/vbnet");

    // cfml — two vendored sub-grammars (kernel `grammars/cfml`; cfmleditor
    // v0.26.29 + scanner patch). The scanners are compiled through the
    // cg_cf{script,query}_scanner.c wrappers (which pull in the wasm-runtime
    // wide-character tables); src/scanner.c's `#include "../../common/scanner.h"`
    // resolves relative to the copied layout, so the whole cfml tree is copied.
    // cfscript: parser.c 8.6 MB (edcbffa5); cfquery: parser.c 13.8 MB (f3f323d9).
    for (lang, scanner) in [
        ("cfscript", "grammars/cfml/cg_cfscript_scanner.c"),
        ("cfquery", "grammars/cfml/cg_cfquery_scanner.c"),
    ] {
        let mut cf = c_build();
        cf.include(format!("grammars/cfml/{lang}/src"));
        cf.file(format!("grammars/cfml/{lang}/src/parser.c"));
        cf.file(scanner);
        cf.flag_if_supported("-std=c11");
        cf.flag_if_supported("-Wno-unused-value");
        cf.flag_if_supported("-Wno-unused-function");
        cf.flag_if_supported("-Wno-implicit-fallthrough");
        cf.compile(&format!("tree-sitter-{lang}"));
    }
    println!("cargo:rerun-if-changed=grammars/cfml");
}
