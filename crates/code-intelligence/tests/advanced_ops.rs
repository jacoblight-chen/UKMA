//! W-3.5 advanced analysis operations: `code.dead_code` (CAPI-43), the
//! transitive `code.find_implementors` (CAPI-28), `code.parameter_flow`
//! (CAPI-44), and the W-3.6 `code.find_by_imports` (CAPI-42).
//!
//! A fake parser port fabricates a fixed graph per operation (no grammar
//! dependency). Goldens: dead judgment (main exclusion, used vs dead,
//! kind filter, dead vs live import), transitive hierarchy (two-deep chain,
//! the 1000-descendant cap, unknown target), and the forward / backward
//! call-chain flow (plus the empty-parameter and unknown-symbol edges).

#![cfg(feature = "parser-rust")]

use std::sync::Arc;

use code_intelligence::domain::{
    AnalyzeRepository, DeadCodeKind, DeadCodeQuery, FindByImportsQuery, FindImplementorsQuery,
    FlowDirection, PageRequest, ParameterFlowQuery, RepoRevision, SourceFile, SymbolQuery,
};
use code_intelligence::service::{CodeIntelligenceService, InMemorySources, MAX_DESCENDANTS};
use code_intelligence::{
    CodeEdge, CodeEdgeKind, CodeError, CodeLocation, CodeResult, EdgeResolution, ParsedSource,
    ParserPort, Resolution, SupportLevel, Symbol, SymbolKind,
};
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

const REPO: &str = "repo-1";
const COMMIT_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const PROFILE: &str = "tree-sitter-rust-0.24.2/ts-0.25.10";
const FILE: &str = "src/lib.rs";

// ---------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------

fn symbol_at(id: &str, name: &str, qualified: &str, kind: SymbolKind) -> Symbol {
    Symbol {
        id: id.to_string(),
        name: name.to_string(),
        qualified_name: qualified.to_string(),
        kind,
        definition: CodeLocation {
            file_id: format!("file:{FILE}"),
            revision: COMMIT_A.to_string(),
            line_start: 1,
            line_end: 2,
            qualified_name: Some(qualified.to_string()),
        },
        language: "rust".to_string(),
        resolution: Resolution::Resolved,
        signature: None,
        visibility: None,
        evidence_ids: vec![format!("ev-{id}")],
    }
}

fn edge(source: &str, target: &str, kind: CodeEdgeKind) -> CodeEdge {
    CodeEdge {
        source: source.to_string(),
        target: Some(target.to_string()),
        kind,
        resolution: EdgeResolution::StaticExact,
        confidence: None,
        evidence_ids: vec![format!("ev-{source}->{target}")],
        import_path: None,
    }
}

fn import_edge(source: &str, target: &str, import_path: &str) -> CodeEdge {
    CodeEdge {
        source: source.to_string(),
        target: Some(target.to_string()),
        kind: CodeEdgeKind::Imports,
        resolution: EdgeResolution::StaticExact,
        confidence: None,
        evidence_ids: vec![format!("ev-{source}->{target}")],
        import_path: Some(import_path.to_string()),
    }
}

fn empty(language: &str) -> ParsedSource {
    ParsedSource {
        language: language.to_string(),
        content_hash: "sha256:empty".to_string(),
        parser_version: "fake-1".to_string(),
        symbols: Vec::new(),
        edges: Vec::new(),
        diagnostics: Vec::new(),
    }
}

fn service(parser: impl ParserPort + 'static) -> CodeIntelligenceService {
    CodeIntelligenceService::new(
        Arc::new(parser),
        Arc::new(
            InMemorySources::new()
                .with_commit(COMMIT_A, vec![SourceFile::new(FILE, "fn _() {}\n")]),
        ),
    )
}

fn ctx() -> RequestContext {
    RequestContext {
        request_id: "req-1".to_string(),
        trace_id: "trace-1".to_string(),
        scope: ScopeRef {
            tenant_id: "tenant-1".to_string(),
            project_id: "project-1".to_string(),
            repo_id: Some(REPO.to_string()),
            workspace_id: None,
            agent_id: None,
            session_id: None,
        },
        principal_id: "agent-1".to_string(),
        scopes: vec![
            "code:read".to_string(),
            "code:index".to_string(),
            "code:index_admin".to_string(),
        ],
        deadline_at: None,
        consistency: Consistency::Eventual,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    }
}

fn analyze(svc: &CodeIntelligenceService, ctx: &RequestContext) {
    svc.analyze_repository(
        ctx,
        &AnalyzeRepository {
            revision: RepoRevision::git(REPO, COMMIT_A),
            parser_profile: PROFILE.to_string(),
            include_globs: Vec::new(),
            exclude_globs: Vec::new(),
            asynchronous: true,
        },
    )
    .expect("analysis must be accepted");
}

/// The service remaps parser ids to version-scoped ids; look the stored
/// id up by exact symbol name.
fn name_id(svc: &CodeIntelligenceService, ctx: &RequestContext, name: &str) -> String {
    let page = svc
        .find_symbols(
            ctx,
            &SymbolQuery {
                repository_id: REPO.to_string(),
                revision: COMMIT_A.to_string(),
                query: name.to_string(),
                kinds: Vec::new(),
                path_glob: None,
                language: None,
                page: PageRequest::new(200),
            },
        )
        .expect("search must succeed");
    page.items
        .iter()
        .find(|symbol| symbol.name == name)
        .map(|symbol| symbol.id.clone())
        .unwrap_or_else(|| panic!("symbol {name} not found"))
}

// ---------------------------------------------------------------------------
// CAPI-43 code.dead_code
// ---------------------------------------------------------------------------

/// Graph (source --kind--> target):
/// `main` (entry point, never dead) calls `used_fn`, `importer_a` and
/// `importer_b`, and references `used_struct` and `used_const`.
/// `importer_b` calls `live_fn` (so live_fn is used and its import is
/// live); `importer_a` only imports `lib_fn` (lib_fn is unused, so its
/// import is dead). Dead: `dead_fn` (function), `lib_fn` (function),
/// `DeadStruct` (class), `dead_const` (variable) and the `lib` import.
#[derive(Debug, Default)]
struct DeadCodeParser;

impl ParserPort for DeadCodeParser {
    fn support(&self, _language: &str) -> SupportLevel {
        SupportLevel::Ported
    }

    fn parse(&self, path: &str, language: &str, _source: &str) -> CodeResult<ParsedSource> {
        if path != FILE {
            return Ok(empty(language));
        }
        Ok(ParsedSource {
            language: language.to_string(),
            content_hash: "sha256:dead".to_string(),
            parser_version: "fake-dead-1".to_string(),
            symbols: vec![
                symbol_at("s-main", "main", "crate::main", SymbolKind::Function),
                symbol_at("s-used", "used_fn", "crate::used_fn", SymbolKind::Function),
                symbol_at("s-dfn", "dead_fn", "crate::dead_fn", SymbolKind::Function),
                symbol_at(
                    "s-ust",
                    "UsedStruct",
                    "crate::UsedStruct",
                    SymbolKind::Struct,
                ),
                symbol_at(
                    "s-dst",
                    "DeadStruct",
                    "crate::DeadStruct",
                    SymbolKind::Struct,
                ),
                symbol_at(
                    "s-ucst",
                    "used_const",
                    "crate::used_const",
                    SymbolKind::Constant,
                ),
                symbol_at(
                    "s-dcst",
                    "dead_const",
                    "crate::dead_const",
                    SymbolKind::Constant,
                ),
                symbol_at("s-lib", "lib_fn", "crate::lib_fn", SymbolKind::Function),
                symbol_at("s-live", "live_fn", "crate::live_fn", SymbolKind::Function),
                symbol_at(
                    "s-imp_a",
                    "importer_a",
                    "crate::importer_a",
                    SymbolKind::Function,
                ),
                symbol_at(
                    "s-imp_b",
                    "importer_b",
                    "crate::importer_b",
                    SymbolKind::Function,
                ),
            ],
            edges: vec![
                edge("s-main", "s-used", CodeEdgeKind::Calls),
                edge("s-main", "s-imp_a", CodeEdgeKind::Calls),
                edge("s-main", "s-imp_b", CodeEdgeKind::Calls),
                edge("s-main", "s-ust", CodeEdgeKind::References),
                edge("s-main", "s-ucst", CodeEdgeKind::References),
                edge("s-imp_b", "s-live", CodeEdgeKind::Calls),
                import_edge("s-imp_a", "s-lib", "lib"),
                import_edge("s-imp_b", "s-live", "live"),
            ],
            diagnostics: Vec::new(),
        })
    }
}

fn dead_query(kind: Option<DeadCodeKind>) -> DeadCodeQuery {
    DeadCodeQuery {
        repository_id: REPO.to_string(),
        revision: COMMIT_A.to_string(),
        kind,
        page: PageRequest::new(200),
    }
}

#[test]
fn capi43_dead_code_flags_unused_symbols_and_excludes_main() {
    let svc = service(DeadCodeParser);
    let ctx = ctx();
    analyze(&svc, &ctx);

    let page = svc.dead_code(&ctx, &dead_query(None)).unwrap();

    // (kind, name) in deterministic order: function, class, variable, import.
    let found: Vec<(&DeadCodeKind, &str)> = page
        .items
        .iter()
        .map(|item| (&item.kind, item.symbol.as_str()))
        .collect();
    assert_eq!(
        found,
        vec![
            (&DeadCodeKind::Function, "dead_fn"),
            (&DeadCodeKind::Function, "lib_fn"),
            (&DeadCodeKind::Class, "DeadStruct"),
            (&DeadCodeKind::Variable, "dead_const"),
            (&DeadCodeKind::Import, "lib"),
        ],
        "unexpected dead set: {found:?}"
    );
    // `main` is an entry point and never flagged, even with zero uses.
    assert!(
        !page.items.iter().any(|item| item.symbol == "main"),
        "main must never be dead"
    );
    // Used symbols are not flagged.
    for live in [
        "used_fn",
        "importer_a",
        "importer_b",
        "live_fn",
        "UsedStruct",
        "used_const",
    ] {
        assert!(
            !page.items.iter().any(|item| item.symbol == live),
            "{live} is used and must not be dead"
        );
    }
    // The definition site is reported.
    let item = &page.items[0];
    assert_eq!(item.file.as_deref(), Some(FILE));
    assert_eq!(item.line, Some(1));
}

#[test]
fn capi43_dead_code_kind_filter_limits_the_result() {
    let svc = service(DeadCodeParser);
    let ctx = ctx();
    analyze(&svc, &ctx);

    let only_imports = svc
        .dead_code(&ctx, &dead_query(Some(DeadCodeKind::Import)))
        .unwrap();
    assert_eq!(only_imports.items.len(), 1);
    assert_eq!(only_imports.items[0].kind, DeadCodeKind::Import);
    assert_eq!(only_imports.items[0].symbol, "lib");
    // The import finding points at the importing symbol's file.
    assert_eq!(only_imports.items[0].file.as_deref(), Some(FILE));

    let only_functions = svc
        .dead_code(&ctx, &dead_query(Some(DeadCodeKind::Function)))
        .unwrap();
    let names: Vec<&str> = only_functions
        .items
        .iter()
        .map(|item| item.symbol.as_str())
        .collect();
    assert_eq!(names, vec!["dead_fn", "lib_fn"]);

    let only_classes = svc
        .dead_code(&ctx, &dead_query(Some(DeadCodeKind::Class)))
        .unwrap();
    assert_eq!(only_classes.items.len(), 1);
    assert_eq!(only_classes.items[0].symbol, "DeadStruct");

    let only_variables = svc
        .dead_code(&ctx, &dead_query(Some(DeadCodeKind::Variable)))
        .unwrap();
    assert_eq!(only_variables.items.len(), 1);
    assert_eq!(only_variables.items[0].symbol, "dead_const");
}

#[test]
fn capi43_dead_code_requires_the_read_scope() {
    let svc = service(DeadCodeParser);
    let full = ctx();
    analyze(&svc, &full);

    // A caller without `code:read` is denied before any result.
    let mut denied = ctx();
    denied.scopes = Vec::new();
    let err = svc.dead_code(&denied, &dead_query(None)).unwrap_err();
    assert!(
        matches!(err, CodeError::Forbidden { .. }),
        "expected a scope denial, got {err:?}"
    );
}

// ---------------------------------------------------------------------------
// CAPI-28 code.find_implementors (transitive, W-3.5)
// ---------------------------------------------------------------------------

/// `PetDog` implements `Dog`, which implements `IAnimal`: the whole
/// hierarchy below the target is reported, not just the direct hop.
#[derive(Debug, Default)]
struct HierarchyParser;

impl ParserPort for HierarchyParser {
    fn support(&self, _language: &str) -> SupportLevel {
        SupportLevel::Ported
    }

    fn parse(&self, path: &str, language: &str, _source: &str) -> CodeResult<ParsedSource> {
        if path != FILE {
            return Ok(empty(language));
        }
        Ok(ParsedSource {
            language: language.to_string(),
            content_hash: "sha256:hier".to_string(),
            parser_version: "fake-hier-1".to_string(),
            symbols: vec![
                symbol_at("s-trait", "IAnimal", "crate::IAnimal", SymbolKind::Trait),
                symbol_at("s-dog", "Dog", "crate::Dog", SymbolKind::Struct),
                symbol_at("s-pet", "PetDog", "crate::PetDog", SymbolKind::Struct),
            ],
            edges: vec![
                edge("s-dog", "s-trait", CodeEdgeKind::Implements),
                edge("s-pet", "s-dog", CodeEdgeKind::Implements),
            ],
            diagnostics: Vec::new(),
        })
    }
}

fn impl_query(target_id: &str) -> FindImplementorsQuery {
    FindImplementorsQuery {
        repository_id: REPO.to_string(),
        revision: COMMIT_A.to_string(),
        target_symbol_id: target_id.to_string(),
        page: PageRequest::new(200),
    }
}

#[test]
fn capi28_find_implementors_is_transitive_over_the_hierarchy() {
    let svc = service(HierarchyParser);
    let ctx = ctx();
    analyze(&svc, &ctx);

    let target = name_id(&svc, &ctx, "IAnimal");
    let page = svc.find_implementors(&ctx, &impl_query(&target)).unwrap();

    let names: Vec<&str> = page.items.iter().map(|item| item.name.as_str()).collect();
    // Both the direct implementor (Dog) and the implementor-of-
    // implementor (PetDog) are reported.
    assert!(
        names.contains(&"Dog"),
        "direct implementor missing: {names:?}"
    );
    assert!(
        names.contains(&"PetDog"),
        "transitive implementor missing: {names:?}"
    );
    assert_eq!(names.len(), 2, "unexpected set: {names:?}");
}

/// 1005 direct implementors of one trait: the walk is capped at
/// `MAX_DESCENDANTS` (1000) descendants.
#[derive(Debug, Default)]
struct BigHierarchyParser;

impl ParserPort for BigHierarchyParser {
    fn support(&self, _language: &str) -> SupportLevel {
        SupportLevel::Ported
    }

    fn parse(&self, path: &str, language: &str, _source: &str) -> CodeResult<ParsedSource> {
        if path != FILE {
            return Ok(empty(language));
        }
        let mut symbols = vec![symbol_at("s-trait", "Big", "crate::Big", SymbolKind::Trait)];
        let mut edges = Vec::new();
        for index in 0..1005u32 {
            let id = format!("s-impl-{index}");
            let name = format!("Impl{index}");
            symbols.push(symbol_at(
                &id,
                &name,
                &format!("crate::{name}"),
                SymbolKind::Struct,
            ));
            edges.push(edge(&id, "s-trait", CodeEdgeKind::Implements));
        }
        Ok(ParsedSource {
            language: language.to_string(),
            content_hash: "sha256:big".to_string(),
            parser_version: "fake-big-1".to_string(),
            symbols,
            edges,
            diagnostics: Vec::new(),
        })
    }
}

#[test]
fn capi28_find_implementors_caps_at_max_descendants() {
    assert_eq!(MAX_DESCENDANTS, 1000, "cap drift breaks this golden");
    let svc = service(BigHierarchyParser);
    let ctx = ctx();
    analyze(&svc, &ctx);

    let target = name_id(&svc, &ctx, "Big");
    // Page through the (capped) result set with the max page size.
    let mut total = 0usize;
    let mut cursor = None;
    loop {
        let page = svc
            .find_implementors(
                &ctx,
                &FindImplementorsQuery {
                    page: PageRequest {
                        cursor: cursor.clone(),
                        limit: 200,
                    },
                    ..impl_query(&target)
                },
            )
            .unwrap();
        total += page.items.len();
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(
        total, MAX_DESCENDANTS as usize,
        "the walk must stop at the descendant cap"
    );
}

#[test]
fn capi28_find_implementors_unknown_target_is_not_found() {
    let svc = service(HierarchyParser);
    let ctx = ctx();
    analyze(&svc, &ctx);

    let err = svc
        .find_implementors(&ctx, &impl_query("does-not-exist"))
        .unwrap_err();
    assert!(
        matches!(err, CodeError::NotFound { .. }),
        "expected NotFound, got {err:?}"
    );
}

// ---------------------------------------------------------------------------
// CAPI-44 code.parameter_flow
// ---------------------------------------------------------------------------

/// Call chain: e --calls--> a --calls--> b --calls--> c --calls--> d.
#[derive(Debug, Default)]
struct FlowParser;

impl ParserPort for FlowParser {
    fn support(&self, _language: &str) -> SupportLevel {
        SupportLevel::Ported
    }

    fn parse(&self, path: &str, language: &str, _source: &str) -> CodeResult<ParsedSource> {
        if path != FILE {
            return Ok(empty(language));
        }
        let names = ["a", "b", "c", "d", "e"];
        let symbols = names
            .iter()
            .enumerate()
            .map(|(index, name)| {
                symbol_at(
                    &format!("s-{index}"),
                    name,
                    &format!("crate::{name}"),
                    SymbolKind::Function,
                )
            })
            .collect();
        Ok(ParsedSource {
            language: language.to_string(),
            content_hash: "sha256:flow".to_string(),
            parser_version: "fake-flow-1".to_string(),
            symbols,
            edges: vec![
                edge("s-0", "s-1", CodeEdgeKind::Calls), // a -> b
                edge("s-1", "s-2", CodeEdgeKind::Calls), // b -> c
                edge("s-2", "s-3", CodeEdgeKind::Calls), // c -> d
                edge("s-4", "s-0", CodeEdgeKind::Calls), // e -> a
            ],
            diagnostics: Vec::new(),
        })
    }
}

fn flow_query(
    symbol: &str,
    parameter: &str,
    direction: Option<FlowDirection>,
) -> ParameterFlowQuery {
    ParameterFlowQuery {
        repository_id: REPO.to_string(),
        revision: COMMIT_A.to_string(),
        symbol: symbol.to_string(),
        parameter: parameter.to_string(),
        direction,
    }
}

fn hops(result: &code_intelligence::domain::ParameterFlowResult) -> Vec<(String, String)> {
    result
        .flows
        .iter()
        .map(|step| (step.from_symbol.clone(), step.to_symbol.clone()))
        .collect()
}

#[test]
fn capi44_parameter_flow_forward_follows_callees() {
    let svc = service(FlowParser);
    let ctx = ctx();
    analyze(&svc, &ctx);

    let result = svc
        .parameter_flow(&ctx, &flow_query("a", "value", None))
        .unwrap();

    assert_eq!(result.symbol, "a");
    assert_eq!(result.parameter, "value");
    assert_eq!(
        hops(&result),
        vec![
            ("a".to_string(), "b".to_string()),
            ("b".to_string(), "c".to_string()),
            ("c".to_string(), "d".to_string()),
        ],
    );
    assert_eq!(result.sinks, vec!["d".to_string()]);
}

#[test]
fn capi44_parameter_flow_backward_follows_callers() {
    let svc = service(FlowParser);
    let ctx = ctx();
    analyze(&svc, &ctx);

    let result = svc
        .parameter_flow(
            &ctx,
            &flow_query("d", "value", Some(FlowDirection::Backward)),
        )
        .unwrap();

    assert_eq!(
        hops(&result),
        vec![
            ("d".to_string(), "c".to_string()),
            ("c".to_string(), "b".to_string()),
            ("b".to_string(), "a".to_string()),
            ("a".to_string(), "e".to_string()),
        ],
    );
    assert_eq!(result.sinks, vec!["e".to_string()]);
}

#[test]
fn capi44_parameter_flow_unknown_symbol_is_an_empty_flow() {
    let svc = service(FlowParser);
    let ctx = ctx();
    analyze(&svc, &ctx);

    // No NOT_FOUND is declared for CAPI-44: an unknown symbol yields an
    // empty flow, not an error.
    let result = svc
        .parameter_flow(&ctx, &flow_query("ghost", "value", None))
        .unwrap();
    assert!(result.flows.is_empty());
    assert!(result.sinks.is_empty());
}

#[test]
fn capi44_parameter_flow_rejects_an_empty_parameter() {
    let svc = service(FlowParser);
    let ctx = ctx();
    analyze(&svc, &ctx);

    let err = svc
        .parameter_flow(&ctx, &flow_query("a", "", None))
        .unwrap_err();
    assert!(
        matches!(err, CodeError::InvalidArgument { field, .. } if field == "parameter"),
        "expected an InvalidArgument on `parameter`, got {err:?}"
    );
}

// ---------------------------------------------------------------------------
// CAPI-42 code.find_by_imports (W-3.6)
// ---------------------------------------------------------------------------

/// `mod_a` imports `lib` and `mod_b` imports `library` (both in `FILE`,
/// line 0). A query for `lib` matches both import paths by `contains`;
/// an unknown target is a valid empty page, and an empty target is
/// rejected.
#[derive(Debug, Default)]
struct ImportSourcesParser;

impl ParserPort for ImportSourcesParser {
    fn support(&self, _language: &str) -> SupportLevel {
        SupportLevel::Ported
    }

    fn parse(&self, path: &str, language: &str, _source: &str) -> CodeResult<ParsedSource> {
        if path != FILE {
            return Ok(empty(language));
        }
        Ok(ParsedSource {
            language: language.to_string(),
            content_hash: "sha256:imports".to_string(),
            parser_version: "fake-imports-1".to_string(),
            symbols: vec![
                symbol_at("s-mod_a", "mod_a", "crate::mod_a", SymbolKind::Function),
                symbol_at("s-mod_b", "mod_b", "crate::mod_b", SymbolKind::Function),
                symbol_at("s-lib", "lib_fn", "crate::lib_fn", SymbolKind::Function),
                symbol_at(
                    "s-lib2",
                    "library_fn",
                    "crate::library_fn",
                    SymbolKind::Function,
                ),
            ],
            edges: vec![
                import_edge("s-mod_a", "s-lib", "lib"),
                import_edge("s-mod_b", "s-lib2", "library"),
            ],
            diagnostics: Vec::new(),
        })
    }
}

fn by_imports_query(imported: &str, limit: Option<u32>) -> FindByImportsQuery {
    FindByImportsQuery {
        repository_id: REPO.to_string(),
        revision: COMMIT_A.to_string(),
        imported: imported.to_string(),
        limit,
    }
}

#[test]
fn capi42_find_by_imports_lists_the_importing_modules() {
    let svc = service(ImportSourcesParser);
    let ctx = ctx();
    analyze(&svc, &ctx);

    // `contains("lib")` matches both `lib` and `library`.
    let page = svc
        .find_by_imports(&ctx, &by_imports_query("lib", None))
        .unwrap();

    let found: Vec<(&str, u32, &str)> = page
        .items
        .iter()
        .map(|item| (item.file.as_str(), item.line, item.imported.as_str()))
        .collect();
    assert_eq!(
        found,
        vec![(FILE, 0, "lib"), (FILE, 0, "library")],
        "unexpected import sources: {found:?}"
    );
    assert!(page.next_cursor.is_none(), "a single page must not page");
}

#[test]
fn capi42_find_by_imports_unknown_target_is_an_empty_page() {
    let svc = service(ImportSourcesParser);
    let ctx = ctx();
    analyze(&svc, &ctx);

    // No NOT_FOUND is declared for CAPI-42: an unknown target yields an
    // empty page, not an error.
    let page = svc
        .find_by_imports(&ctx, &by_imports_query("zzz", None))
        .unwrap();
    assert!(page.items.is_empty());
    assert!(page.next_cursor.is_none());
}

#[test]
fn capi42_find_by_imports_limit_caps_the_page() {
    let svc = service(ImportSourcesParser);
    let ctx = ctx();
    analyze(&svc, &ctx);

    // Two matching import paths, but the limit caps the page to one and
    // a cursor is issued for the remainder.
    let page = svc
        .find_by_imports(&ctx, &by_imports_query("lib", Some(1)))
        .unwrap();
    assert_eq!(page.items.len(), 1);
    assert!(page.next_cursor.is_some(), "a truncated page must page");
}

#[test]
fn capi42_find_by_imports_rejects_an_empty_target() {
    let svc = service(ImportSourcesParser);
    let ctx = ctx();
    analyze(&svc, &ctx);

    let err = svc
        .find_by_imports(&ctx, &by_imports_query("  ", None))
        .unwrap_err();
    assert!(
        matches!(err, CodeError::InvalidArgument { field, .. } if field == "imported"),
        "expected an InvalidArgument on `imported`, got {err:?}"
    );
}
