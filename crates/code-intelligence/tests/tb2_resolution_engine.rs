//! B5 golden parity test — the per-language resolution engine (the slice that
//! closed the last honest B2 gap).
//!
//! Pins the ported contract of the two-stage extraction -> resolution
//! engine (`resolution.rs` + `resolution_specs/`), per the ledger slice
//! `tb2-resolution-engine.yaml` (ported: true; ledger retired 2026-12; git
//! history). What
//! is pinned here is the engine's *shared* behaviour — the evidence rules,
//! the confidence lines, the negative gates, the tie-breaks, and the
//! 38-language static-exact coverage table. The per-language dynamic
//! synthesizers (~100 upstream TS files) are outside the honest port scope
//! (recorded boundary, not a defect).
//!
//! The invariant that runs through every case: **a wrong edge is worse
//! than a missing one** — a matcher commits to exactly one target at
//! confidence >= 0.9 (static_exact) or it parks (None).

use code_intelligence::resolution::{
    resolve_ref, static_exact_coverage, status_of, GoModule, ImportBinding, LocalBinding,
    LocalKind, ReferenceKind, ResolutionContext, ResolutionStatus, ResolvedBy, ResolvedRef,
    SymbolNode, UnresolvedRef, FUZZY_CAP, STATIC_EXACT_THRESHOLD, TIE_CONFIDENCE,
};

/// The Go cross-package call `pkga.FuncX(...)`: an import binding (not
/// shadowed) + an exported, non-method target in the EXACT package
/// directory + uniqueness -> 0.9, resolvedBy 'import' = static_exact.
#[test]
fn go_cross_package_committing_to_one_target_is_static_exact() {
    let ref_ = UnresolvedRef {
        from_node_id: "call-1".into(),
        reference_name: "pkga.FuncX".into(),
        reference_kind: ReferenceKind::Calls,
        line: 12,
        column: 0,
        file_path: "pkgb/main.go".into(),
        package_dir: "pkgb".into(),
        language: "go".into(),
    };
    let ctx = ResolutionContext {
        symbols: vec![
            SymbolNode {
                id: "funcx-a".into(),
                name: "FuncX".into(),
                qualified_name: "pkga.FuncX".into(),
                is_exported: true,
                is_method: false,
                file_path: "pkga/a.go".into(),
                package_dir: "pkga".into(),
            },
            // A same-named symbol in ANOTHER package: must not bind (the
            // target must be in the exact package directory).
            SymbolNode {
                id: "funcx-b".into(),
                name: "FuncX".into(),
                qualified_name: "pkgc.FuncX".into(),
                is_exported: true,
                is_method: false,
                file_path: "pkgc/c.go".into(),
                package_dir: "pkgc".into(),
            },
        ],
        imports: vec![ImportBinding {
            local_name: "pkga".into(),
            package_name: "pkga".into(),
            source_path: "example.com/mod/pkga".into(),
            package_dir: "pkga".into(),
        }],
        local_bindings: vec![],
    };
    let resolved =
        resolve_ref(&ref_, &ctx).unwrap_or_else(|| panic!("go cross-package must commit"));
    assert_eq!(resolved.target_node_id, "funcx-a");
    assert_eq!(resolved.confidence, 0.9);
    assert_eq!(resolved.resolved_by, ResolvedBy::Import);
    assert_eq!(resolved.status(), ResolutionStatus::StaticExact);
}

/// The Go same-package bare name: a unique declaration in the same package
/// directory -> 0.9, resolvedBy 'exact-match' = static_exact.
#[test]
fn go_same_package_bare_unique_is_static_exact() {
    let ref_ = UnresolvedRef {
        from_node_id: "call-2".into(),
        reference_name: "helper".into(),
        reference_kind: ReferenceKind::Calls,
        line: 5,
        column: 0,
        file_path: "pkga/x.go".into(),
        package_dir: "pkga".into(),
        language: "go".into(),
    };
    let ctx = ResolutionContext {
        symbols: vec![SymbolNode {
            id: "helper".into(),
            name: "helper".into(),
            qualified_name: "pkga.helper".into(),
            is_exported: false,
            is_method: false,
            file_path: "pkga/x.go".into(),
            package_dir: "pkga".into(),
        }],
        imports: vec![],
        local_bindings: vec![],
    };
    let resolved =
        resolve_ref(&ref_, &ctx).unwrap_or_else(|| panic!("go same-package bare must commit"));
    assert_eq!(resolved.target_node_id, "helper");
    assert_eq!(resolved.resolved_by, ResolvedBy::ExactMatch);
    assert_eq!(resolved.status(), ResolutionStatus::StaticExact);
}

/// Negative gate — local shadowing: a param/local named like the import
/// binding parks the reference (a wrong edge is worse than a missing one).
#[test]
fn go_import_shadowed_by_a_local_parks() {
    let ref_ = UnresolvedRef {
        from_node_id: "call-3".into(),
        reference_name: "pkga.FuncX".into(),
        reference_kind: ReferenceKind::Calls,
        line: 8,
        column: 0,
        file_path: "pkgb/main.go".into(),
        package_dir: "pkgb".into(),
        language: "go".into(),
    };
    let ctx = ResolutionContext {
        symbols: vec![SymbolNode {
            id: "funcx-a".into(),
            name: "FuncX".into(),
            qualified_name: "pkga.FuncX".into(),
            is_exported: true,
            is_method: false,
            file_path: "pkga/a.go".into(),
            package_dir: "pkga".into(),
        }],
        imports: vec![ImportBinding {
            local_name: "pkga".into(),
            package_name: "pkga".into(),
            source_path: "example.com/mod/pkga".into(),
            package_dir: "pkga".into(),
        }],
        local_bindings: vec![LocalBinding {
            name: "pkga".into(),
            kind: LocalKind::Param,
        }],
    };
    assert!(
        resolve_ref(&ref_, &ctx).is_none(),
        "a shadowed import must park, not guess"
    );
}

/// Negative gate — non-exported: an unexported target never binds
/// cross-package.
#[test]
fn go_unexported_target_parks() {
    let ref_ = UnresolvedRef {
        from_node_id: "call-4".into(),
        reference_name: "pkga.inner".into(),
        reference_kind: ReferenceKind::Calls,
        line: 9,
        column: 0,
        file_path: "pkgb/main.go".into(),
        package_dir: "pkgb".into(),
        language: "go".into(),
    };
    let ctx = ResolutionContext {
        symbols: vec![SymbolNode {
            id: "inner".into(),
            name: "inner".into(),
            qualified_name: "pkga.inner".into(),
            is_exported: false,
            is_method: false,
            file_path: "pkga/a.go".into(),
            package_dir: "pkga".into(),
        }],
        imports: vec![ImportBinding {
            local_name: "pkga".into(),
            package_name: "pkga".into(),
            source_path: "example.com/mod/pkga".into(),
            package_dir: "pkga".into(),
        }],
        local_bindings: vec![],
    };
    assert!(
        resolve_ref(&ref_, &ctx).is_none(),
        "an unexported target must park"
    );
}

/// Negative gate — non-uniqueness: two exported candidates in the exact
/// package directory -> park (a tie is never guessed).
#[test]
fn go_two_candidates_park() {
    let ref_ = UnresolvedRef {
        from_node_id: "call-5".into(),
        reference_name: "pkga.FuncX".into(),
        reference_kind: ReferenceKind::Calls,
        line: 10,
        column: 0,
        file_path: "pkgb/main.go".into(),
        package_dir: "pkgb".into(),
        language: "go".into(),
    };
    // Two non-method candidates of the same name in the exact package dir:
    let ctx_tie = ResolutionContext {
        symbols: vec![
            SymbolNode {
                id: "funcx-1".into(),
                name: "FuncX".into(),
                qualified_name: "pkga.FuncX".into(),
                is_exported: true,
                is_method: false,
                file_path: "pkga/a.go".into(),
                package_dir: "pkga".into(),
            },
            SymbolNode {
                id: "funcx-2".into(),
                name: "FuncX".into(),
                qualified_name: "pkga.FuncX".into(),
                is_exported: true,
                is_method: false,
                file_path: "pkga/b.go".into(),
                package_dir: "pkga".into(),
            },
        ],
        imports: vec![ImportBinding {
            local_name: "pkga".into(),
            package_name: "pkga".into(),
            source_path: "example.com/mod/pkga".into(),
            package_dir: "pkga".into(),
        }],
        local_bindings: vec![],
    };
    assert!(
        resolve_ref(&ref_, &ctx_tie).is_none(),
        "a tie must park — a wrong edge is worse than a missing one"
    );
}

/// A Go cross-package reference whose qualifier is NOT an import binding
/// parks — Go is fully static dispatch; there is no generic fallback.
#[test]
fn go_qualified_without_an_import_parks() {
    let ref_ = UnresolvedRef {
        from_node_id: "call-6".into(),
        reference_name: "unknown.FuncX".into(),
        reference_kind: ReferenceKind::Calls,
        line: 11,
        column: 0,
        file_path: "pkgb/main.go".into(),
        package_dir: "pkgb".into(),
        language: "go".into(),
    };
    let ctx = ResolutionContext {
        symbols: vec![SymbolNode {
            id: "funcx-a".into(),
            name: "FuncX".into(),
            qualified_name: "pkga.FuncX".into(),
            is_exported: true,
            is_method: false,
            file_path: "pkga/a.go".into(),
            package_dir: "pkga".into(),
        }],
        imports: vec![],
        local_bindings: vec![],
    };
    assert!(
        resolve_ref(&ref_, &ctx).is_none(),
        "a non-import qualifier must park (no generic fallback)"
    );
}

/// The Rust cross-module call `a::b::func(...)`: a crate-relative module
/// path to a visible, non-method, unique target -> 0.9, resolvedBy
/// 'qualified-name' = static_exact.
#[test]
fn rust_qualified_crate_relative_is_static_exact() {
    let ref_ = UnresolvedRef {
        from_node_id: "call-7".into(),
        reference_name: "a::b::func".into(),
        reference_kind: ReferenceKind::Calls,
        line: 3,
        column: 0,
        file_path: "src/main.rs".into(),
        package_dir: "src".into(),
        language: "rust".into(),
    };
    let ctx = ResolutionContext {
        symbols: vec![SymbolNode {
            id: "ab-func".into(),
            name: "func".into(),
            qualified_name: "a::b::func".into(),
            is_exported: true,
            is_method: false,
            file_path: "src/a/b.rs".into(),
            package_dir: "src/a/b".into(),
        }],
        imports: vec![],
        local_bindings: vec![],
    };
    let resolved = resolve_ref(&ref_, &ctx).unwrap_or_else(|| panic!("rust qualified must commit"));
    assert_eq!(resolved.target_node_id, "ab-func");
    assert_eq!(resolved.confidence, 0.9);
    assert_eq!(resolved.resolved_by, ResolvedBy::QualifiedName);
    assert_eq!(resolved.status(), ResolutionStatus::StaticExact);
}

/// The Rust `use ...::func` import: a bare name bound by an import commits
/// to the imported item (0.9, resolvedBy 'import'), subject to the
/// shadowing gate.
#[test]
fn rust_imported_bare_name_is_static_exact_and_shadowing_parks() {
    let mut ctx = ResolutionContext {
        symbols: vec![SymbolNode {
            id: "imported-func".into(),
            name: "func".into(),
            qualified_name: "other::func".into(),
            is_exported: true,
            is_method: false,
            file_path: "src/other.rs".into(),
            package_dir: "src/other".into(),
        }],
        imports: vec![ImportBinding {
            local_name: "func".into(),
            package_name: "other".into(),
            source_path: "other::func".into(),
            package_dir: "src/other".into(),
        }],
        local_bindings: vec![],
    };
    let ref_ = UnresolvedRef {
        from_node_id: "call-8".into(),
        reference_name: "func".into(),
        reference_kind: ReferenceKind::Calls,
        line: 4,
        column: 0,
        file_path: "src/main.rs".into(),
        package_dir: "src".into(),
        language: "rust".into(),
    };
    let resolved =
        resolve_ref(&ref_, &ctx).unwrap_or_else(|| panic!("rust imported bare name must commit"));
    assert_eq!(resolved.resolved_by, ResolvedBy::Import);
    assert_eq!(resolved.status(), ResolutionStatus::StaticExact);

    // The shadowing gate: a local named like the import parks.
    ctx.local_bindings.push(LocalBinding {
        name: "func".into(),
        kind: LocalKind::Var,
    });
    assert!(
        resolve_ref(&ref_, &ctx).is_none(),
        "a shadowed rust import must park"
    );
}

/// A spec-driven static language (python, dot-qualified) resolves a
/// cross-module call through the shared spec pipeline (0.9) and parks a
/// miss — a static language never falls back to a generic name match.
#[test]
fn spec_driven_static_language_commits_or_parks() {
    let ref_ = UnresolvedRef {
        from_node_id: "call-9".into(),
        reference_name: "utils.parse".into(),
        reference_kind: ReferenceKind::Calls,
        line: 1,
        column: 0,
        file_path: "app/main.py".into(),
        package_dir: "app".into(),
        language: "python".into(),
    };
    let ctx = ResolutionContext {
        symbols: vec![SymbolNode {
            id: "utils-parse".into(),
            name: "parse".into(),
            qualified_name: "utils.parse".into(),
            is_exported: true,
            is_method: false,
            file_path: "utils.py".into(),
            package_dir: "utils".into(),
        }],
        imports: vec![ImportBinding {
            local_name: "utils".into(),
            package_name: "utils".into(),
            source_path: "utils".into(),
            package_dir: "utils".into(),
        }],
        local_bindings: vec![],
    };
    let resolved =
        resolve_ref(&ref_, &ctx).unwrap_or_else(|| panic!("python cross-module must commit"));
    assert_eq!(resolved.target_node_id, "utils-parse");
    assert_eq!(resolved.confidence, 0.9);
    assert_eq!(resolved.status(), ResolutionStatus::StaticExact);

    // A miss: a python reference whose qualifier is not an import binding
    // parks (no generic fallback for a static language).
    let miss = UnresolvedRef {
        from_node_id: "call-10".into(),
        reference_name: "missing.parse".into(),
        reference_kind: ReferenceKind::Calls,
        line: 2,
        column: 0,
        file_path: "app/main.py".into(),
        package_dir: "app".into(),
        language: "python".into(),
    };
    assert!(
        resolve_ref(&miss, &ctx).is_none(),
        "a static-language miss must park"
    );
}

/// A dynamic language (lua) goes through the generic exact-name match:
/// a unique name commits at 0.9, a tie parks.
#[test]
fn dynamic_language_generic_name_match_commits_unique_and_parks_ties() {
    let unique = UnresolvedRef {
        from_node_id: "call-11".into(),
        reference_name: "loadData".into(),
        reference_kind: ReferenceKind::Calls,
        line: 1,
        column: 0,
        file_path: "main.lua".into(),
        package_dir: ".".into(),
        language: "lua".into(),
    };
    let ctx = ResolutionContext {
        symbols: vec![SymbolNode {
            id: "loaddata".into(),
            name: "loadData".into(),
            qualified_name: "loadData".into(),
            is_exported: true,
            is_method: false,
            file_path: "io.lua".into(),
            package_dir: ".".into(),
        }],
        imports: vec![],
        local_bindings: vec![],
    };
    let resolved =
        resolve_ref(&unique, &ctx).unwrap_or_else(|| panic!("unique dynamic name must commit"));
    assert_eq!(resolved.confidence, 0.9);
    assert_eq!(resolved.resolved_by, ResolvedBy::ExactMatch);

    // A tie parks (the generic path never guesses either).
    let tie_ctx = ResolutionContext {
        symbols: vec![
            SymbolNode {
                id: "loaddata-a".into(),
                name: "loadData".into(),
                qualified_name: "a.loadData".into(),
                is_exported: true,
                is_method: false,
                file_path: "a.lua".into(),
                package_dir: ".".into(),
            },
            SymbolNode {
                id: "loaddata-b".into(),
                name: "loadData".into(),
                qualified_name: "b.loadData".into(),
                is_exported: true,
                is_method: false,
                file_path: "b.lua".into(),
                package_dir: ".".into(),
            },
        ],
        imports: vec![],
        local_bindings: vec![],
    };
    assert!(resolve_ref(&unique, &tie_ctx).is_none(), "a tie must park");
}

/// The confidence lines: the status map is deterministic — >= 0.9 with
/// evidence is static_exact; 0.3..0.9 is static_possible; a guess (fuzzy)
/// is capped and is NEVER static_exact; below 0.3 parks.
#[test]
fn the_confidence_lines_are_deterministic() {
    assert_eq!(
        status_of(0.9, ResolvedBy::Import),
        ResolutionStatus::StaticExact
    );
    assert_eq!(
        status_of(0.85, ResolvedBy::QualifiedName),
        ResolutionStatus::StaticPossible
    );
    // A fuzzy guess is never static_exact, even at a high score.
    assert_eq!(
        status_of(0.9, ResolvedBy::Fuzzy),
        ResolutionStatus::StaticPossible
    );
    assert_eq!(
        status_of(FUZZY_CAP, ResolvedBy::Fuzzy),
        ResolutionStatus::StaticPossible
    );
    assert_eq!(
        status_of(TIE_CONFIDENCE, ResolvedBy::Fuzzy),
        ResolutionStatus::StaticPossible
    );
    assert_eq!(
        status_of(0.2, ResolvedBy::Import),
        ResolutionStatus::Unresolved
    );
    // The line itself is the commitment.
    assert_eq!(
        status_of(STATIC_EXACT_THRESHOLD, ResolvedBy::ExactMatch),
        ResolutionStatus::StaticExact
    );
}

/// The 38-language static-exact coverage table: derived from the spec
/// registry, it must cover all 38 registry languages and classify go and
/// rust as static (their dedicated engine matchers) while the dynamic
/// languages (lua, perl, r, bash, ...) are honestly recorded as false.
#[test]
fn the_static_exact_coverage_table_is_honest() {
    let table = static_exact_coverage();
    assert_eq!(
        table.len(),
        38,
        "the coverage table must cover the 38 registry languages"
    );
    let is_static = |lang: &str| table.iter().any(|(l, v)| *l == lang && *v);
    let is_dynamic = |lang: &str| table.iter().any(|(l, v)| *l == lang && !*v);
    assert!(is_static("go"), "go must be static (dedicated matcher)");
    assert!(is_static("rust"), "rust must be static (dedicated matcher)");
    assert!(is_static("python"), "python must be static (spec)");
    assert!(is_static("typescript"), "typescript must be static (spec)");
    assert!(is_dynamic("lua"), "lua is dynamic dispatch (honest false)");
    assert!(
        is_dynamic("perl"),
        "perl is dynamic dispatch (honest false)"
    );
    assert!(is_dynamic("r"), "r is dynamic dispatch (honest false)");
    // No language may appear twice in the table.
    let mut langs: Vec<&str> = table.iter().map(|(l, _)| *l).collect();
    langs.sort_unstable();
    langs.dedup();
    assert_eq!(
        langs.len(),
        38,
        "the table must have no duplicate language rows"
    );
}

/// The Go module model: `go.mod` -> module path; package = module dir +
/// the rest of the import path; stdlib / third-party never bind.
#[test]
fn the_go_module_model_maps_import_paths_to_package_dirs() {
    let module = GoModule {
        module_path: "example.com/mod".into(),
        module_dir: "mod".into(),
    };
    assert_eq!(
        module.package_dir("example.com/mod/pkga").as_deref(),
        Some("mod/pkga")
    );
    assert_eq!(
        module.package_dir("example.com/mod").as_deref(),
        Some("mod")
    );
    // A foreign module: not under this module -> never binds to a project
    // symbol.
    assert_eq!(module.package_dir("github.com/other/pkg").as_deref(), None);
}

/// A resolved reference reports its status from the confidence + evidence
/// pair (the public surface of the contract).
#[test]
fn a_resolved_ref_reports_its_status() {
    let exact = ResolvedRef {
        target_node_id: "x".into(),
        confidence: 0.9,
        resolved_by: ResolvedBy::Import,
    };
    assert_eq!(exact.status(), ResolutionStatus::StaticExact);
    let guess = ResolvedRef {
        target_node_id: "x".into(),
        confidence: 0.4,
        resolved_by: ResolvedBy::Fuzzy,
    };
    assert_eq!(guess.status(), ResolutionStatus::StaticPossible);
}
