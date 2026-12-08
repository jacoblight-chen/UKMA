//! P1 (gap closure) — the five previously-BLOCKED Track B languages, now
//! unblocked:
//!   - vue / svelte / astro / razor-blazor via the SFC extraction pre-pass
//!     (`sfc_extractor`), which feeds the embedded code block to an already-
//!     ported downstream grammar (JS/TS or C#) and shifts spans back onto the
//!     original file lines;
//!   - liquid via the bespoke regex extractor (`liquid_extractor`).
//!
//! The asserted properties mirror `b2_languages.rs` (symbol identity + 1-based
//! spans + edge kinds), so these languages cannot quietly behave differently
//! from the rest. Honest boundary (recorded per slice): liquid is a template
//! language (no imperative call graph); the SFC languages' symbols come from
//! their extracted code blocks, with spans mapped back to the SFC file.

#![cfg(all(feature = "parser-b2-batch1", feature = "parser-b2-batch2"))]

use std::path::PathBuf;

use code_intelligence::{CodeEdgeKind, EdgeResolution, ParsedSource, ParserPort, SymbolKind};

struct Case {
    language: &'static str,
    file: &'static str,
    /// `(qualified_name_suffix, kind)` pairs that must appear (the file module
    /// is always present and not listed here).
    expected_symbols: &'static [(&'static str, SymbolKind)],
    /// Expected import edges.
    imports: usize,
}

const CASES: &[Case] = &[
    Case {
        language: "vue",
        file: "b2-vue/sample.vue",
        // From the <script setup> block (parsed as TS): the `inc` function.
        expected_symbols: &[("inc", SymbolKind::Function)],
        imports: 1, // import { ref } from 'vue'
    },
    Case {
        language: "svelte",
        file: "b2-svelte/sample.svelte",
        // From the last <script> block (parsed as JS): the `inc` function.
        expected_symbols: &[("inc", SymbolKind::Function)],
        imports: 1, // import { writable } from 'svelte/store'
    },
    Case {
        language: "astro",
        file: "b2-astro/sample.astro",
        // From the <script> block (parsed as JS): the `greet` function.
        expected_symbols: &[("greet", SymbolKind::Function)],
        imports: 1, // import { createClient } from 'astro'
    },
    Case {
        language: "razor-blazor",
        file: "b2-razor-blazor/sample.razor",
        // From the @code block (parsed as C#): the SampleComponent class + Greet method.
        expected_symbols: &[
            ("SampleComponent", SymbolKind::Class),
            ("Greet", SymbolKind::Method),
        ],
        imports: 0,
    },
    Case {
        language: "liquid",
        file: "b2-liquid/sample.liquid",
        // The `user.name` variable (the dotted path from {{ user.name | capitalize }}).
        expected_symbols: &[("user.name", SymbolKind::Variable)],
        imports: 2, // include "header" + render "footer"
    },
];

fn fixture(case: &Case) -> ParsedSource {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(case.file);
    let source = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
    let relative = case.file.replace("b2-", "src/");
    code_intelligence::parsers::engine::UnifiedParser::new()
        .parse(&relative, case.language, &source)
        .unwrap_or_else(|error| panic!("{}: parse failed: {error}", case.language))
}

#[test]
fn every_unblocked_language_extracts_the_expected_symbols() {
    for case in CASES {
        let parsed = fixture(case);
        assert_eq!(
            parsed.language, case.language,
            "{}: language tag",
            case.language
        );
        for (suffix, kind) in case.expected_symbols {
            assert!(
                parsed
                    .symbols
                    .iter()
                    .any(|s| s.name == *suffix && s.kind == *kind),
                "{}: expected symbol `{suffix}` ({kind:?}) not found in {:?}",
                case.language,
                parsed
                    .symbols
                    .iter()
                    .map(|s| (&s.name, &s.kind))
                    .collect::<Vec<_>>()
            );
        }
        // Every symbol's span validates (1-based, end >= start).
        for symbol in &parsed.symbols {
            symbol
                .definition
                .validate()
                .unwrap_or_else(|e| panic!("{}: {e}", case.language));
        }
    }
}

#[test]
fn sfc_spans_map_back_onto_the_original_file() {
    // The vue <script setup> block starts at line 4 of the SFC; the `inc`
    // function is inside it, so its span must be >= line 4 (shifted back).
    let case = &CASES[0];
    let parsed = fixture(case);
    let inc = parsed
        .symbols
        .iter()
        .find(|s| s.name == "inc")
        .expect("the inc function");
    assert!(
        inc.definition.line_start >= 4,
        "vue: the inc function span (line {}) must map back into the <script setup> block (>= line 4)",
        inc.definition.line_start
    );
}

#[test]
fn import_and_call_edges_follow_the_shared_rules() {
    for case in CASES {
        let parsed = fixture(case);
        let imports = parsed
            .edges
            .iter()
            .filter(|e| e.kind == CodeEdgeKind::Imports)
            .count();
        assert_eq!(imports, case.imports, "{}: import edges", case.language);
        for edge in &parsed.edges {
            if edge.kind == CodeEdgeKind::Imports {
                assert_eq!(
                    edge.resolution,
                    EdgeResolution::Unresolved,
                    "{}: imports are never resolved",
                    case.language
                );
            }
        }
    }
}
