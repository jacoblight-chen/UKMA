//! S2 multi-language golden parity (`CODE-001`).
//!
//! One table, one extractor: every language is checked with hand-written
//! expectations over its fixture in `tests/golden/s2-<language>/`. The properties
//! asserted here are identical for every language, which is the point — a
//! language may not quietly behave differently from the others.
//!
//! Parity scope (recorded per language in the S2 parity report, retired
//! 2026-12; git history): symbol identity + 1-based spans +
//! containment/import/call edge kinds and resolutions. Cross-file resolution, macro expansion and type inference are out
//! of scope, so call edges are never `static_exact`.

#![cfg(any(
    feature = "parser-s2-batch1",
    feature = "parser-s2-batch2",
    feature = "parser-s2-batch4"
))]

use std::path::PathBuf;

use code_intelligence::parsers::engine::UnifiedParser;
use code_intelligence::{
    CodeEdgeKind, EdgeResolution, ParsedSource, ParserPort, SupportLevel, Symbol, SymbolKind,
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
        language: "python",
        file: "s2-python/sample.py",
        symbols: &[
            ("sample::Graph", SymbolKind::Class, 4, 9),
            ("sample::Graph::add", SymbolKind::Method, 5, 6),
            ("sample::Graph::check", SymbolKind::Method, 8, 9),
            ("sample::compute", SymbolKind::Function, 12, 13),
        ],
        imports: 1,
        resolved_calls: 1,
        signature_hint: "def add",
    },
    Case {
        language: "go",
        file: "s2-go/sample.go",
        symbols: &[
            ("sample::Graph", SymbolKind::Struct, 5, 7),
            ("sample::Add", SymbolKind::Method, 9, 11),
            ("sample::Check", SymbolKind::Method, 13, 15),
            ("sample::compute", SymbolKind::Function, 17, 19),
        ],
        imports: 1,
        resolved_calls: 1,
        signature_hint: "func (g Graph) Add",
    },
    Case {
        language: "java",
        file: "s2-java/sample.java",
        symbols: &[
            ("sample::Graph", SymbolKind::Class, 6, 16),
            ("sample::Graph::add", SymbolKind::Method, 9, 11),
            ("sample::Graph::check", SymbolKind::Method, 13, 15),
            ("sample::Helper", SymbolKind::Class, 18, 22),
            ("sample::Helper::compute", SymbolKind::Method, 19, 21),
        ],
        imports: 1,
        resolved_calls: 1,
        signature_hint: "public boolean add",
    },
    Case {
        language: "bash",
        file: "s2-bash/sample.sh",
        symbols: &[
            ("sample::greet", SymbolKind::Function, 3, 5),
            ("sample::main", SymbolKind::Function, 7, 9),
        ],
        imports: 0,
        resolved_calls: 1,
        signature_hint: "greet()",
    },
    Case {
        language: "c",
        file: "s2-c/sample.c",
        symbols: &[
            ("sample::Graph", SymbolKind::Struct, 3, 5),
            ("sample::compute", SymbolKind::Function, 7, 9),
            ("sample::main", SymbolKind::Function, 11, 13),
        ],
        imports: 1,
        resolved_calls: 1,
        signature_hint: "int compute",
    },
    Case {
        language: "cpp",
        file: "s2-cpp/sample.cpp",
        symbols: &[
            ("sample::demo", SymbolKind::Module, 3, 20),
            ("sample::demo::Graph", SymbolKind::Class, 5, 14),
            ("sample::demo::Graph::add", SymbolKind::Method, 7, 9),
            ("sample::demo::Graph::check", SymbolKind::Method, 11, 13),
            ("sample::demo::compute", SymbolKind::Function, 16, 18),
        ],
        imports: 1,
        resolved_calls: 1,
        signature_hint: "int add",
    },
    Case {
        language: "typescript",
        file: "s2-typescript/sample.ts",
        symbols: &[
            ("sample::Graph", SymbolKind::Class, 3, 11),
            ("sample::Graph::add", SymbolKind::Method, 4, 6),
            ("sample::Graph::check", SymbolKind::Method, 8, 10),
            ("sample::compute", SymbolKind::Function, 13, 15),
        ],
        imports: 1,
        resolved_calls: 1,
        signature_hint: "add",
    },
    Case {
        language: "ruby",
        file: "s2-ruby/sample.rb",
        symbols: &[
            ("sample::Graph", SymbolKind::Class, 3, 11),
            ("sample::Graph::add", SymbolKind::Method, 4, 6),
            ("sample::Graph::check", SymbolKind::Method, 8, 10),
            ("sample::compute", SymbolKind::Function, 13, 15),
        ],
        imports: 0,
        resolved_calls: 1,
        signature_hint: "def add",
    },
    Case {
        language: "php",
        file: "s2-php/sample.php",
        symbols: &[
            ("sample::Demo", SymbolKind::Module, 2, 2),
            ("sample::Graph", SymbolKind::Class, 6, 17),
            ("sample::Graph::add", SymbolKind::Method, 8, 11),
            ("sample::Graph::check", SymbolKind::Method, 13, 16),
            ("sample::compute", SymbolKind::Function, 19, 22),
        ],
        imports: 1,
        resolved_calls: 1,
        signature_hint: "function add",
    },
    Case {
        language: "csharp",
        file: "s2-csharp/sample.cs",
        symbols: &[
            ("sample::Demo", SymbolKind::Module, 3, 25),
            ("sample::Demo::Graph", SymbolKind::Class, 5, 16),
            ("sample::Demo::Graph::Add", SymbolKind::Method, 7, 10),
            ("sample::Demo::Graph::Check", SymbolKind::Method, 12, 15),
            ("sample::Demo::Helper", SymbolKind::Class, 18, 24),
            ("sample::Demo::Helper::Compute", SymbolKind::Method, 20, 23),
        ],
        imports: 1,
        resolved_calls: 1,
        signature_hint: "Add",
    },
    Case {
        language: "scala",
        file: "s2-scala/sample.scala",
        symbols: &[
            ("sample::Graph", SymbolKind::Class, 3, 11),
            ("sample::Graph::add", SymbolKind::Method, 4, 6),
            ("sample::Graph::check", SymbolKind::Method, 8, 10),
            ("sample::Helper", SymbolKind::Class, 13, 17),
            ("sample::Helper::compute", SymbolKind::Method, 14, 16),
        ],
        imports: 1,
        resolved_calls: 1,
        signature_hint: "add",
    },
    Case {
        language: "swift",
        file: "s2-swift/sample.swift",
        symbols: &[
            ("sample::Graph", SymbolKind::Class, 3, 11),
            ("sample::Graph::add", SymbolKind::Method, 4, 6),
            ("sample::Graph::check", SymbolKind::Method, 8, 10),
            ("sample::compute", SymbolKind::Function, 13, 15),
        ],
        imports: 1,
        resolved_calls: 1,
        signature_hint: "add",
    },
    Case {
        language: "solidity",
        file: "s2-solidity/sample.sol",
        symbols: &[
            ("sample::Graph", SymbolKind::Class, 5, 13),
            ("sample::Graph::add", SymbolKind::Method, 6, 8),
            ("sample::Graph::check", SymbolKind::Method, 10, 12),
        ],
        imports: 1,
        resolved_calls: 1,
        signature_hint: "add",
    },
    Case {
        language: "kotlin",
        file: "s2-kotlin/sample.kt",
        symbols: &[
            ("sample::Graph", SymbolKind::Class, 3, 11),
            ("sample::Graph::add", SymbolKind::Method, 4, 6),
            ("sample::Graph::check", SymbolKind::Method, 8, 10),
            ("sample::compute", SymbolKind::Function, 13, 15),
        ],
        imports: 1,
        resolved_calls: 1,
        signature_hint: "add",
    },
    Case {
        language: "clojure",
        file: "s2-clojure/sample.clj",
        symbols: &[
            ("sample::demo.core", SymbolKind::Module, 1, 1),
            ("sample::compute", SymbolKind::Function, 3, 4),
        ],
        imports: 0,
        resolved_calls: 0,
        signature_hint: "",
    },
    Case {
        language: "css",
        file: "s2-css/sample.css",
        symbols: &[("sample::graph", SymbolKind::Class, 3, 3)],
        imports: 1,
        resolved_calls: 0,
        signature_hint: "",
    },
    Case {
        language: "elixir",
        file: "s2-elixir/sample.ex",
        symbols: &[
            ("sample::Demo.Graph", SymbolKind::Module, 3, 7),
            ("sample::Demo.Graph::add", SymbolKind::Function, 4, 6),
        ],
        imports: 0,
        resolved_calls: 0,
        signature_hint: "",
    },
    Case {
        language: "elm",
        file: "s2-elm/sample.elm",
        symbols: &[
            ("sample::Demo", SymbolKind::Module, 1, 1),
            ("sample::compute", SymbolKind::Function, 7, 8),
        ],
        imports: 1,
        resolved_calls: 0,
        signature_hint: "",
    },
    Case {
        language: "erlang",
        file: "s2-erlang/sample.erl",
        symbols: &[
            ("sample::sample", SymbolKind::Module, 1, 1),
            ("sample::compute", SymbolKind::Function, 4, 5),
        ],
        imports: 0,
        resolved_calls: 0,
        signature_hint: "",
    },
    Case {
        language: "fortran",
        file: "s2-fortran/sample.f90",
        symbols: &[
            ("sample::demo", SymbolKind::Module, 1, 9),
            ("sample::demo::compute", SymbolKind::Function, 3, 8),
        ],
        imports: 0,
        resolved_calls: 0,
        signature_hint: "",
    },
    Case {
        language: "groovy",
        file: "s2-groovy/sample.groovy",
        symbols: &[
            ("sample::Graph", SymbolKind::Class, 3, 7),
            ("sample::Graph::add", SymbolKind::Method, 4, 6),
        ],
        imports: 1,
        resolved_calls: 0,
        signature_hint: "int add",
    },
    Case {
        language: "haskell",
        file: "s2-haskell/sample.hs",
        symbols: &[("sample::compute", SymbolKind::Function, 6, 6)],
        imports: 1,
        resolved_calls: 0,
        signature_hint: "",
    },
    Case {
        language: "hcl",
        file: "s2-hcl/sample.hcl",
        symbols: &[
            ("sample::resource", SymbolKind::Other, 1, 3),
            ("sample::resource::size", SymbolKind::Field, 2, 2),
        ],
        imports: 0,
        resolved_calls: 0,
        signature_hint: "",
    },
    Case {
        language: "julia",
        file: "s2-julia/sample.jl",
        symbols: &[
            ("sample::Demo", SymbolKind::Module, 1, 7),
            ("sample::Demo::compute", SymbolKind::Function, 3, 5),
        ],
        imports: 0,
        resolved_calls: 0,
        signature_hint: "",
    },
    Case {
        language: "lua",
        file: "s2-lua/sample.lua",
        symbols: &[("sample::compute", SymbolKind::Function, 3, 5)],
        imports: 0,
        resolved_calls: 0,
        signature_hint: "function compute",
    },
    Case {
        language: "objc",
        file: "s2-objc/sample.m",
        symbols: &[
            ("sample::Graph", SymbolKind::Class, 3, 5),
            ("sample::Graph::add", SymbolKind::Method, 4, 4),
        ],
        imports: 1,
        resolved_calls: 0,
        signature_hint: "",
    },
    Case {
        language: "ocaml",
        file: "s2-ocaml/sample.ml",
        symbols: &[
            ("sample::compute", SymbolKind::Function, 1, 2),
            ("sample::helper", SymbolKind::Function, 5, 5),
        ],
        imports: 0,
        resolved_calls: 0,
        signature_hint: "",
    },
    Case {
        language: "toml",
        file: "s2-toml/sample.toml",
        symbols: &[
            ("sample::package", SymbolKind::Module, 1, 4),
            ("sample::package::name", SymbolKind::Field, 2, 2),
            ("sample::lib", SymbolKind::Module, 4, 6),
            ("sample::lib::path", SymbolKind::Field, 5, 5),
        ],
        imports: 0,
        resolved_calls: 0,
        signature_hint: "",
    },
    Case {
        language: "verilog",
        file: "s2-verilog/sample.v",
        symbols: &[
            ("sample::demo", SymbolKind::Module, 1, 8),
            ("sample::demo::compute", SymbolKind::Function, 4, 7),
        ],
        imports: 0,
        resolved_calls: 0,
        signature_hint: "",
    },
    Case {
        language: "yaml",
        file: "s2-yaml/sample.yaml",
        symbols: &[
            ("sample::name", SymbolKind::Field, 1, 1),
            ("sample::version", SymbolKind::Field, 2, 2),
            ("sample::nested", SymbolKind::Field, 3, 5),
            ("sample::nested::key", SymbolKind::Field, 4, 4),
        ],
        imports: 0,
        resolved_calls: 0,
        signature_hint: "",
    },
    Case {
        language: "cobol",
        file: "s2-cobol/sample.cob",
        symbols: &[("sample::DEMO", SymbolKind::Module, 1, 6)],
        imports: 0,
        resolved_calls: 0,
        signature_hint: "",
    },
    Case {
        language: "dart",
        file: "s2-dart/sample.dart",
        symbols: &[
            ("sample::Graph", SymbolKind::Class, 3, 9),
            ("sample::Graph::add", SymbolKind::Method, 4, 4),
            ("sample::Graph::check", SymbolKind::Method, 8, 8),
            ("sample::compute", SymbolKind::Function, 11, 11),
        ],
        imports: 1,
        resolved_calls: 0,
        signature_hint: "",
    },
    Case {
        language: "dockerfile",
        file: "s2-dockerfile/sample.dockerfile",
        symbols: &[("sample::alpine", SymbolKind::Module, 1, 1)],
        imports: 0,
        resolved_calls: 0,
        signature_hint: "",
    },
    Case {
        language: "perl",
        file: "s2-perl/sample.pl",
        symbols: &[("sample::compute", SymbolKind::Function, 3, 6)],
        imports: 1,
        resolved_calls: 0,
        signature_hint: "sub compute",
    },
    Case {
        language: "r",
        file: "s2-r/sample.r",
        symbols: &[("sample::compute", SymbolKind::Function, 1, 3)],
        imports: 0,
        resolved_calls: 0,
        signature_hint: "",
    },
    Case {
        language: "tcl",
        file: "s2-tcl/sample.tcl",
        symbols: &[("sample::compute", SymbolKind::Function, 1, 3)],
        imports: 0,
        resolved_calls: 0,
        signature_hint: "",
    },
    Case {
        language: "zig",
        file: "s2-zig/sample.zig",
        symbols: &[
            ("sample::std", SymbolKind::Constant, 1, 1),
            ("sample::compute", SymbolKind::Function, 3, 5),
        ],
        imports: 1,
        resolved_calls: 0,
        signature_hint: "pub fn compute",
    },
];

fn fixture(case: &Case) -> ParsedSource {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(case.file);
    let source = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
    let relative = case.file.replace("s2-", "src/");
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
            assert_eq!(symbol.resolution, code_intelligence::Resolution::Resolved);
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
            // the grammar has no body boundary we can cut at, so no signature is
            // claimed at all rather than a wrong one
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
        // PHP treats anything outside <?php as inline HTML, so the snippet must
        // open a PHP block first.
        "php" => "<?php function ( { {{{",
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
fn unported_languages_stay_unavailable() {
    let parser = UnifiedParser::new();
    for language in ["not-a-language", "brainfuck", ""] {
        assert_eq!(parser.support(language), SupportLevel::NotPorted);
        assert_eq!(
            parser.parse("a.x", language, "nothing").unwrap_err().code(),
            "CAPABILITY_UNAVAILABLE"
        );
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
