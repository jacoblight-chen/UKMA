//! B1 (Track B) multi-language golden parity (tripstream plan §3, P1; mirrors
//! `s2_languages.rs`).
//!
//! One table, one extractor: each B1 language is checked with hand-written
//! expectations over its fixture in `tests/golden/b2-<language>/`, produced
//! against the observed generic-extractor output. The asserted properties are
//! identical for every language (symbol identity + 1-based spans +
//! containment/import/call edge kinds and resolutions), which is the point —
//! a language may not quietly behave differently from the others.
//!
//! Scope note (recorded per slice in `tb2-*.yaml`): the dialects that ride an
//! already-ported grammar (metal/cuda -> cpp, terraform -> hcl) are tested on
//! a grammar-compatible subset; the upstream pre-parse blanking passes (MSL
//! `kernel`/`device`, CUDA `__global__`/`<<<...>>>`) are not ported because
//! the generic extractor has no pre-pass hook. Luau dotted-method names
//! (`function Graph.add`) surface as `Function` symbols (the generic extractor
//! does not promote dotted names to methods, same as the S2 `lua` spec). The
//! three batch-2 languages (nix, vbnet, cfml) use vendored-C grammars (no
//! crates.io crate carries the exact pinned tables); their upstream extractors
//! are bespoke walkers, so the golden expectations are the observed
//! generic-extractor model (deviations recorded per slice). The template
//! languages (vue, svelte, astro, razor-blazor) and liquid are not in this
//! table: they require a script-block extraction pre-pass / bespoke extractor
//! (whole-file grammar alias is not parity) — recorded per slice.

#![cfg(all(feature = "parser-b2-batch1", feature = "parser-b2-batch2"))]

use std::path::PathBuf;

use code_intelligence::parsers::engine::UnifiedParser;
use code_intelligence::{
    CodeEdgeKind, EdgeResolution, ParsedSource, ParserPort, Resolution, Symbol, SymbolKind,
};

struct Case {
    language: &'static str,
    file: &'static str,
    /// `(qualified_name, kind, line_start, line_end)`, excluding the file module.
    symbols: &'static [(&'static str, SymbolKind, u32, u32)],
    /// Expected number of import edges (unresolved by definition).
    imports: usize,
    /// Expected call edges that resolve to a same-file symbol.
    resolved_calls: usize,
    /// Substring that must appear in at least one symbol signature.
    signature_hint: &'static str,
}

const CASES: &[Case] = &[
    Case {
        language: "javascript",
        file: "b2-javascript/sample.js",
        symbols: &[
            ("sample::compute", SymbolKind::Function, 3, 5),
            ("sample::Graph", SymbolKind::Class, 7, 14),
            ("sample::Graph::add", SymbolKind::Method, 8, 10),
            ("sample::Graph::check", SymbolKind::Method, 11, 13),
            ("sample::LIMIT", SymbolKind::Variable, 16, 16),
        ],
        imports: 1,
        resolved_calls: 1,
        signature_hint: "function compute",
    },
    Case {
        language: "arkts",
        file: "b2-arkts/sample.ets",
        symbols: &[
            ("sample::compute", SymbolKind::Function, 3, 5),
            ("sample::Graph", SymbolKind::Class, 7, 14),
            ("sample::Graph::add", SymbolKind::Method, 8, 10),
            ("sample::Graph::check", SymbolKind::Method, 11, 13),
        ],
        imports: 1,
        resolved_calls: 1,
        signature_hint: "compute",
    },
    Case {
        language: "pascal",
        file: "b2-pascal/sample.pas",
        symbols: &[
            ("sample::Compute", SymbolKind::Function, 3, 6),
            ("sample::Helper", SymbolKind::Function, 8, 11),
        ],
        imports: 0,
        resolved_calls: 0,
        signature_hint: "Compute",
    },
    Case {
        language: "luau",
        file: "b2-luau/sample.luau",
        symbols: &[
            ("sample::compute", SymbolKind::Function, 1, 3),
            ("sample::Graph.add", SymbolKind::Function, 5, 7),
            ("sample::Graph.check", SymbolKind::Function, 9, 11),
        ],
        imports: 0,
        resolved_calls: 0,
        signature_hint: "compute",
    },
    Case {
        language: "metal",
        file: "b2-metal/sample.metal",
        symbols: &[
            ("sample::Point", SymbolKind::Struct, 3, 6),
            ("sample::compute", SymbolKind::Function, 8, 10),
        ],
        imports: 1,
        resolved_calls: 0,
        signature_hint: "compute",
    },
    Case {
        language: "cuda",
        file: "b2-cuda/sample.cu",
        symbols: &[
            ("sample::Point", SymbolKind::Struct, 3, 6),
            ("sample::compute", SymbolKind::Function, 8, 10),
        ],
        imports: 1,
        resolved_calls: 0,
        signature_hint: "compute",
    },
    Case {
        language: "terraform",
        file: "b2-terraform/sample.tf",
        symbols: &[
            ("sample::resource", SymbolKind::Other, 1, 3),
            ("sample::resource::bucket", SymbolKind::Field, 2, 2),
            ("sample::variable", SymbolKind::Other, 5, 8),
            ("sample::variable::type", SymbolKind::Field, 6, 6),
            ("sample::variable::default", SymbolKind::Field, 7, 7),
        ],
        imports: 0,
        resolved_calls: 0,
        signature_hint: "",
    },
    Case {
        language: "nix",
        file: "b2-nix/sample.nix",
        symbols: &[
            ("sample::hello", SymbolKind::Variable, 2, 4),
            ("sample::hello::description", SymbolKind::Variable, 3, 3),
            ("sample::foo", SymbolKind::Variable, 5, 5),
            ("sample::bar", SymbolKind::Variable, 6, 6),
        ],
        imports: 0,
        resolved_calls: 0,
        signature_hint: "",
    },
    Case {
        language: "vbnet",
        file: "b2-vbnet/sample.vb",
        symbols: &[
            ("sample::Hello", SymbolKind::Module, 1, 10),
            ("sample::Hello::greet", SymbolKind::Function, 2, 6),
            ("sample::Hello::add", SymbolKind::Function, 6, 9),
        ],
        imports: 0,
        resolved_calls: 0,
        signature_hint: "",
    },
    Case {
        language: "cfml",
        file: "b2-cfml/sample.cfm",
        symbols: &[
            ("sample::greet", SymbolKind::Function, 2, 5),
            ("sample::greet::msg", SymbolKind::Variable, 3, 3),
        ],
        imports: 0,
        resolved_calls: 0,
        signature_hint: "greet",
    },
];

fn fixture(case: &Case) -> ParsedSource {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(case.file);
    let source = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
    let relative = case.file.replace("b2-", "src/");
    UnifiedParser::new()
        .parse(&relative, case.language, &source)
        .unwrap_or_else(|error| panic!("{}: parse failed: {error}", case.language))
}

fn qualified(parsed: &ParsedSource, id: &str) -> String {
    parsed
        .symbols
        .iter()
        .find(|symbol| symbol.id == id)
        .map(|symbol| symbol.qualified_name.clone())
        .unwrap_or_else(|| id.to_string())
}

fn rows(parsed: &ParsedSource) -> Vec<String> {
    let module = parsed
        .symbols
        .first()
        .map(|symbol| symbol.qualified_name.clone())
        .unwrap_or_default();
    let mut rows: Vec<String> = parsed
        .symbols
        .iter()
        .filter(|symbol| symbol.kind != SymbolKind::Module || symbol.qualified_name != module)
        .map(|symbol| {
            format!(
                "{} {:?} {}-{}",
                symbol.qualified_name,
                symbol.kind,
                symbol.definition.line_start,
                symbol.definition.line_end
            )
        })
        .collect();
    rows.sort();
    rows
}

#[test]
fn every_language_extracts_the_expected_symbols_and_spans() {
    let mut mismatches: Vec<String> = Vec::new();
    for case in CASES {
        let parsed = fixture(case);
        let mut expected: Vec<String> = case
            .symbols
            .iter()
            .map(|(name, kind, start, end)| format!("{name} {kind:?} {start}-{end}"))
            .collect();
        expected.sort();
        if rows(&parsed) != expected {
            mismatches.push(format!(
                "{}: expected {expected:?} but got {:#?}",
                case.language,
                rows(&parsed)
            ));
        }
        for symbol in &parsed.symbols {
            symbol
                .definition
                .validate()
                .unwrap_or_else(|error| panic!("{}: {error}", case.language));
            assert_eq!(symbol.language, case.language);
            assert_eq!(symbol.resolution, Resolution::Resolved);
        }
    }
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

#[test]
fn containment_and_imports_follow_the_shared_rules() {
    for case in CASES {
        let parsed = fixture(case);
        for edge in &parsed.edges {
            match edge.kind {
                CodeEdgeKind::Defines => {
                    assert_eq!(
                        edge.resolution,
                        EdgeResolution::StaticExact,
                        "{}: containment is proven by the CST",
                        case.language
                    );
                    assert!(edge.target.is_some());
                }
                CodeEdgeKind::Imports => {
                    assert_eq!(
                        edge.resolution,
                        EdgeResolution::Unresolved,
                        "{}: imports are never resolved",
                        case.language
                    );
                    assert!(edge.target.is_none());
                }
                CodeEdgeKind::Calls => assert_ne!(
                    edge.resolution,
                    EdgeResolution::StaticExact,
                    "{}: a call can never be static_exact",
                    case.language
                ),
                _ => {}
            }
        }
        let imports = parsed
            .edges
            .iter()
            .filter(|edge| edge.kind == CodeEdgeKind::Imports)
            .count();
        assert_eq!(imports, case.imports, "{}: import edges", case.language);

        let resolved_calls = parsed
            .edges
            .iter()
            .filter(|edge| {
                edge.kind == CodeEdgeKind::Calls
                    && edge.resolution == EdgeResolution::StaticPossible
            })
            .count();
        assert_eq!(
            resolved_calls, case.resolved_calls,
            "{}: same-file call edges (edges: {:#?})",
            case.language, parsed.edges
        );
    }
}

#[test]
fn signatures_are_captured_for_functions_and_methods() {
    for case in CASES {
        let parsed = fixture(case);
        if case.signature_hint.is_empty() {
            assert!(
                parsed
                    .symbols
                    .iter()
                    .all(|symbol| symbol.signature.is_none()),
                "{}: expected no signatures",
                case.language
            );
            continue;
        }
        let signature = parsed
            .symbols
            .iter()
            .filter_map(|symbol| symbol.signature.as_deref())
            .find(|signature| signature.contains(case.signature_hint))
            .or_else(|| {
                parsed
                    .symbols
                    .iter()
                    .filter(|symbol| {
                        matches!(symbol.kind, SymbolKind::Function | SymbolKind::Method)
                    })
                    .find_map(|symbol| symbol.signature.as_deref())
            });
        let signature = signature
            .unwrap_or_else(|| panic!("{}: no function signature captured", case.language));
        assert!(
            signature.contains(case.signature_hint),
            "{}: expected signature containing `{}`, got `{signature}`",
            case.language,
            case.signature_hint
        );
    }
}

#[test]
fn every_case_calls_back_into_its_own_file_where_expected() {
    for case in CASES {
        let parsed = fixture(case);
        let call_targets: Vec<String> = parsed
            .edges
            .iter()
            .filter(|edge| edge.kind == CodeEdgeKind::Calls)
            .filter_map(|edge| edge.target.as_deref().map(|id| qualified(&parsed, id)))
            .collect();
        if case.resolved_calls > 0 {
            let declared: Vec<&str> = case.symbols.iter().map(|(name, _, _, _)| *name).collect();
            assert!(
                call_targets
                    .iter()
                    .any(|target| declared.iter().any(|name| name == target)),
                "{}: expected a resolved call to a declared symbol, got {call_targets:?}",
                case.language
            );
        }
        assert!(
            call_targets.iter().all(|target| !target.is_empty()),
            "{}: resolved calls must name a target",
            case.language
        );
    }
}

/// Source that cannot parse in the given language.
fn broken_source(language: &str) -> &'static str {
    match language {
        // HCL (terraform) is lenient; force an unbalanced block.
        "terraform" => "resource \"x\" \"y\" {\n  a = \n",
        _ => "{{{{ ))) not source",
    }
}

#[test]
fn broken_source_reports_diagnostics_for_every_language() {
    for case in CASES {
        let parsed = UnifiedParser::new()
            .parse("src/broken", case.language, broken_source(case.language))
            .unwrap_or_else(|error| panic!("{}: {error}", case.language));
        assert!(
            !parsed.diagnostics.is_empty(),
            "{}: unparsable input must produce diagnostics (§7.1)",
            case.language
        );
        assert_eq!(parsed.diagnostics[0].code, "PARSE_ERROR");
    }
}

#[test]
fn every_case_is_deterministic() {
    for case in CASES {
        let first = fixture(case);
        let second = fixture(case);
        assert_eq!(rows(&first), rows(&second), "{}", case.language);
        assert_eq!(first.content_hash, second.content_hash, "{}", case.language);
        assert_eq!(first.parser_version, second.parser_version);
        assert!(
            first.parser_version.contains("ts-0.25.10"),
            "{}: {}",
            case.language,
            first.parser_version
        );
    }
}

#[test]
fn file_module_symbol_is_named_after_the_file() {
    for case in CASES {
        let parsed = fixture(case);
        let module: &Symbol = parsed
            .symbols
            .iter()
            .find(|symbol| symbol.kind == SymbolKind::Module && symbol.definition.line_start == 1)
            .unwrap_or_else(|| panic!("{}: missing file module", case.language));
        assert!(case.file.contains(&module.name), "{}", case.language);
    }
}
