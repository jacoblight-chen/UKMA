//! Grammar lookup: every optional tree-sitter crate is referenced here and only
//! here (ADR-049).
//!
//! Keeping the optional grammars in one module means `spec.rs` is pure data with
//! no backend dependency, and a grammar pin that changes shape fails in a single,
//! obvious place instead of somewhere unrelated.

/// The three B1 languages whose grammar is a vendored-C build (nix, vbnet,
/// cfml) — no crates.io crate carries the exact pinned tables, so build.rs
/// compiles the kernel's vendored C (MIT, pin 2571b3d1) and these externs
/// resolve to it. Kept in the library (not a downstream example) so the C
/// static libs link into the rlib.
#[cfg(feature = "parser-b2-batch2")]
mod vendored {
    pub use tree_sitter_language::LanguageFn;

    extern "C" {
        pub fn tree_sitter_nix() -> *const ();
        pub fn tree_sitter_vbnet() -> *const ();
        pub fn tree_sitter_cfscript() -> *const ();
        #[allow(dead_code)]
        pub fn tree_sitter_cfquery() -> *const ();
    }

    pub fn nix() -> tree_sitter::Language {
        unsafe { tree_sitter::Language::new(LanguageFn::from_raw(tree_sitter_nix)) }
    }
    pub fn vbnet() -> tree_sitter::Language {
        unsafe { tree_sitter::Language::new(LanguageFn::from_raw(tree_sitter_vbnet)) }
    }
    pub fn cfscript() -> tree_sitter::Language {
        unsafe { tree_sitter::Language::new(LanguageFn::from_raw(tree_sitter_cfscript)) }
    }
    #[allow(dead_code)]
    pub fn cfquery() -> tree_sitter::Language {
        unsafe { tree_sitter::Language::new(LanguageFn::from_raw(tree_sitter_cfquery)) }
    }
}

/// Grammar for a language this build compiled in.
pub fn grammar_for(language: &str) -> Option<tree_sitter::Language> {
    #[allow(unreachable_patterns)]
    match language {
        #[cfg(feature = "parser-rust")]
        "rust" => Some(tree_sitter_rust::LANGUAGE.into()),
        #[cfg(feature = "parser-s2-batch1")]
        "python" => Some(tree_sitter_python::LANGUAGE.into()),
        #[cfg(feature = "parser-s2-batch1")]
        "go" => Some(tree_sitter_go::LANGUAGE.into()),
        #[cfg(feature = "parser-s2-batch1")]
        "java" => Some(tree_sitter_java::LANGUAGE.into()),
        #[cfg(feature = "parser-s2-batch1")]
        "bash" => Some(tree_sitter_bash::LANGUAGE.into()),
        #[cfg(feature = "parser-s2-batch1")]
        "c" => Some(tree_sitter_c::LANGUAGE.into()),
        #[cfg(feature = "parser-s2-batch1")]
        "cpp" => Some(tree_sitter_cpp::LANGUAGE.into()),
        #[cfg(feature = "parser-s2-batch2")]
        "typescript" => Some(tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into()),
        #[cfg(feature = "parser-s2-batch2")]
        "ruby" => Some(tree_sitter_ruby::LANGUAGE.into()),
        #[cfg(feature = "parser-s2-batch2")]
        "php" => Some(tree_sitter_php::LANGUAGE_PHP.into()),
        #[cfg(feature = "parser-s2-batch2")]
        "csharp" => Some(tree_sitter_c_sharp::LANGUAGE.into()),
        #[cfg(feature = "parser-s2-batch2")]
        "scala" => Some(tree_sitter_scala::LANGUAGE.into()),
        #[cfg(feature = "parser-s2-batch2")]
        "swift" => Some(tree_sitter_swift::LANGUAGE.into()),
        #[cfg(feature = "parser-s2-batch2")]
        "solidity" => Some(tree_sitter_solidity::LANGUAGE.into()),
        // deviation (ADR-049 O-08): the fork exposes the grammar as a
        // `tree_sitter_language::LanguageFn` const named `LANGUAGE`; the
        // baseline `tree-sitter-kotlin` 0.3.5 exposes `language()` instead.
        #[cfg(feature = "parser-s2-batch2")]
        "kotlin" => Some(tree_sitter_kotlin_ng::LANGUAGE.into()),
        #[cfg(feature = "parser-s2-batch2")]
        "clojure" => Some(tree_sitter_clojure::LANGUAGE.into()),
        #[cfg(feature = "parser-s2-batch2")]
        "css" => Some(tree_sitter_css::LANGUAGE.into()),
        #[cfg(feature = "parser-s2-batch2")]
        "elixir" => Some(tree_sitter_elixir::LANGUAGE.into()),
        #[cfg(feature = "parser-s2-batch2")]
        "elm" => Some(tree_sitter_elm::LANGUAGE.into()),
        #[cfg(feature = "parser-s2-batch2")]
        "erlang" => Some(tree_sitter_erlang::LANGUAGE.into()),
        #[cfg(feature = "parser-s2-batch2")]
        "fortran" => Some(tree_sitter_fortran::LANGUAGE.into()),
        #[cfg(feature = "parser-s2-batch2")]
        "groovy" => Some(tree_sitter_groovy::LANGUAGE.into()),
        #[cfg(feature = "parser-s2-batch2")]
        "haskell" => Some(tree_sitter_haskell::LANGUAGE.into()),
        #[cfg(feature = "parser-s2-batch2")]
        "hcl" => Some(tree_sitter_hcl::LANGUAGE.into()),
        #[cfg(feature = "parser-s2-batch2")]
        "julia" => Some(tree_sitter_julia::LANGUAGE.into()),
        #[cfg(feature = "parser-s2-batch2")]
        "lua" => Some(tree_sitter_lua::LANGUAGE.into()),
        #[cfg(feature = "parser-s2-batch2")]
        "objc" => Some(tree_sitter_objc::LANGUAGE.into()),
        #[cfg(feature = "parser-s2-batch2")]
        "ocaml" => Some(tree_sitter_ocaml::LANGUAGE_OCAML.into()),
        #[cfg(feature = "parser-s2-batch2")]
        "toml" => Some(tree_sitter_toml_ng::LANGUAGE.into()),
        #[cfg(feature = "parser-s2-batch2")]
        "verilog" => Some(tree_sitter_verilog::LANGUAGE.into()),
        #[cfg(feature = "parser-s2-batch2")]
        "yaml" => Some(tree_sitter_yaml::LANGUAGE.into()),
        #[cfg(feature = "parser-s2-batch4")]
        "cobol" => Some(arborium_cobol::language().into()),
        #[cfg(feature = "parser-s2-batch4")]
        "dart" => Some(tree_sitter_dart::LANGUAGE.into()),
        #[cfg(feature = "parser-s2-batch4")]
        "dockerfile" => Some(tree_sitter_containerfile::LANGUAGE.into()),
        #[cfg(feature = "parser-s2-batch4")]
        "perl" => Some(ts_parser_perl::LANGUAGE.into()),
        #[cfg(feature = "parser-s2-batch4")]
        "r" => Some(tree_sitter_r::LANGUAGE.into()),
        #[cfg(feature = "parser-s2-batch4")]
        "tcl" => Some(tree_sitter_tcl::LANGUAGE.into()),
        #[cfg(feature = "parser-s2-batch4")]
        "zig" => Some(tree_sitter_zig::LANGUAGE.into()),
        // B1 (Track B): the four languages with a crates.io grammar crate
        // (pins match the upstream kernel Cargo.toml at 2571b3d1).
        #[cfg(feature = "parser-b2-batch1")]
        "javascript" => Some(tree_sitter_javascript::LANGUAGE.into()),
        #[cfg(feature = "parser-b2-batch1")]
        "arkts" => Some(tree_sitter_arkts::LANGUAGE.into()),
        #[cfg(feature = "parser-b2-batch1")]
        "pascal" => Some(tree_sitter_pascal::LANGUAGE.into()),
        #[cfg(feature = "parser-b2-batch1")]
        "luau" => Some(tree_sitter_luau::LANGUAGE.into()),
        // B1 dialects that ride an already-ported grammar, mirroring the
        // upstream `detectLanguage` map (`.metal`/`.cu` -> cpp; the terraform
        // dialect -> hcl). `metal`/`cuda` need the cpp grammar (s2-batch1);
        // `terraform` needs the hcl grammar (s2-batch2). The upstream
        // pre-parse blanking passes (MSL attributes, CUDA tokens) are not
        // ported (deviation, recorded in tb2-metal/tb2-cuda).
        #[cfg(all(feature = "parser-b2-batch1", feature = "parser-s2-batch1"))]
        "metal" => Some(tree_sitter_cpp::LANGUAGE.into()),
        #[cfg(all(feature = "parser-b2-batch1", feature = "parser-s2-batch1"))]
        "cuda" => Some(tree_sitter_cpp::LANGUAGE.into()),
        #[cfg(all(feature = "parser-b2-batch1", feature = "parser-s2-batch2"))]
        "terraform" => Some(tree_sitter_hcl::LANGUAGE.into()),
        // B1 (Track B) batch 2: the three languages whose grammar is a
        // vendored-C build (no crates.io crate carries the exact pinned
        // tables). `cfml` maps to the primary cfscript grammar; the cfquery
        // sub-grammar is also compiled (recorded in tb2-cfml.yaml).
        #[cfg(feature = "parser-b2-batch2")]
        "nix" => Some(vendored::nix()),
        #[cfg(feature = "parser-b2-batch2")]
        "vbnet" => Some(vendored::vbnet()),
        #[cfg(feature = "parser-b2-batch2")]
        "cfml" => Some(vendored::cfscript()),
        _ => None,
    }
}

/// Guards the shape of the Kotlin fork's API (ADR-049 O-08).
///
/// `tree-sitter-kotlin-ng` 1.1.0 exposes the grammar as a `LanguageFn` const named
/// `LANGUAGE`; the baseline `tree-sitter-kotlin` 0.3.5 exposed `language()`. A pin
/// bump that changes this shape now fails here with a clear message, instead of
/// surfacing as a mystery diagnostic on an unrelated spec line.
#[cfg(all(test, feature = "parser-s2-batch2"))]
mod kotlin_api_tests {
    #[test]
    fn the_kotlin_grammar_is_reachable_through_the_const() {
        let grammar: tree_sitter::Language = tree_sitter_kotlin_ng::LANGUAGE.into();
        assert!(
            grammar.node_kind_count() > 100,
            "the pinned crate must expose the real Kotlin grammar"
        );
        assert!(
            super::grammar_for("kotlin").is_some(),
            "grammar_for must resolve kotlin when parser-s2-batch2 is on"
        );
        assert_eq!(crate::parsers::spec::KOTLIN.language, "kotlin");
    }
}
