//! CAPI-41 `code.affected_cross_tier` (W-3.3) golden tests.
//!
//! A fake parser port fabricates a fixed cross-tier graph (no grammar
//! dependency): a domain target, a five-deep service chain, two UI
//! symbols (one in range, one six hops out) and a persistence symbol
//! that hard-depends on the target.
//!
//! Goldens: cross-tier hit, depth truncation (6-deep chain cut at 5),
//! skipTiers exclusion, breaking impact, same-tier exclusion, not found,
//! and pure tier classification.

#![cfg(feature = "parser-rust")]

use std::sync::Arc;

use code_intelligence::domain::{
    AnalyzeRepository, CrossTierQuery, CrossTierResult, RepoRevision, SourceFile, Tier, TierImpact,
};
use code_intelligence::service::{classify_tier, CodeIntelligenceService, InMemorySources};
use code_intelligence::{
    CodeEdge, CodeEdgeKind, CodeLocation, CodeResult, EdgeResolution, ParsedSource, ParserPort,
    Resolution, SupportLevel, Symbol, SymbolKind,
};
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

const REPO: &str = "repo-1";
const COMMIT_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const PROFILE: &str = "tree-sitter-rust-0.24.2/ts-0.25.10";

/// Graph layout (source --kind--> target):
///
/// - `s-inc`  `domain/core/counter.rs`  domain  (target)
/// - `s-dec`  `domain/core/counter.rs`  domain  --calls--> s-inc
/// - `s-h`    `services/api/handler.rs` service --calls--> s-inc
/// - `s-h2`   `services/api/h2.rs`      service --calls--> s-h
/// - `s-h3`   `services/api/h3.rs`      service --calls--> s-h2
/// - `s-h4`   `services/api/h4.rs`      service --calls--> s-h3
/// - `s-h5`   `services/api/h5.rs`      service --calls--> s-h4
/// - `s-r`    `ui/views/page.rs`        ui      --calls--> s-h   (depth 2)
/// - `s-dr`   `ui/views/deep.rs`        ui      --calls--> s-h5  (depth 6)
/// - `s-save` `db/migrations/repo.rs`   persistence --depends_on--> s-inc
#[derive(Debug, Default)]
struct CrossTierParser;

fn symbol_at(id: &str, name: &str, qualified: &str, kind: SymbolKind, path: &str) -> Symbol {
    Symbol {
        id: id.to_string(),
        name: name.to_string(),
        qualified_name: qualified.to_string(),
        kind,
        definition: CodeLocation {
            file_id: format!("file:{path}"),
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

impl ParserPort for CrossTierParser {
    fn support(&self, language: &str) -> SupportLevel {
        if language == "rust" {
            SupportLevel::Ported
        } else {
            SupportLevel::NotPorted
        }
    }

    /// The whole graph is fabricated from the first file's parse so the
    /// per-file id remap can resolve every edge endpoint.
    fn parse(&self, path: &str, language: &str, _source: &str) -> CodeResult<ParsedSource> {
        if path != "domain/core/counter.rs" {
            return Ok(ParsedSource {
                language: language.to_string(),
                content_hash: "sha256:cross-tier".to_string(),
                parser_version: "fake-cross-tier-1".to_string(),
                symbols: Vec::new(),
                edges: Vec::new(),
                diagnostics: Vec::new(),
            });
        }
        let symbols = vec![
            symbol_at(
                "s-inc",
                "increment",
                "counter::increment",
                SymbolKind::Function,
                "domain/core/counter.rs",
            ),
            symbol_at(
                "s-dec",
                "decrement",
                "counter::decrement",
                SymbolKind::Function,
                "domain/core/counter.rs",
            ),
            symbol_at(
                "s-h",
                "handle",
                "handler::handle",
                SymbolKind::Function,
                "services/api/handler.rs",
            ),
            symbol_at(
                "s-h2",
                "step2",
                "h2::step2",
                SymbolKind::Function,
                "services/api/h2.rs",
            ),
            symbol_at(
                "s-h3",
                "step3",
                "h3::step3",
                SymbolKind::Function,
                "services/api/h3.rs",
            ),
            symbol_at(
                "s-h4",
                "step4",
                "h4::step4",
                SymbolKind::Function,
                "services/api/h4.rs",
            ),
            symbol_at(
                "s-h5",
                "step5",
                "h5::step5",
                SymbolKind::Function,
                "services/api/h5.rs",
            ),
            symbol_at(
                "s-r",
                "render",
                "page::render",
                SymbolKind::Function,
                "ui/views/page.rs",
            ),
            symbol_at(
                "s-dr",
                "deep_render",
                "page::deep_render",
                SymbolKind::Function,
                "ui/views/deep.rs",
            ),
            symbol_at(
                "s-save",
                "save",
                "repo::save",
                SymbolKind::Function,
                "db/migrations/repo.rs",
            ),
        ];
        let edges = vec![
            edge("s-dec", "s-inc", CodeEdgeKind::Calls),
            edge("s-h", "s-inc", CodeEdgeKind::Calls),
            edge("s-h2", "s-h", CodeEdgeKind::Calls),
            edge("s-h3", "s-h2", CodeEdgeKind::Calls),
            edge("s-h4", "s-h3", CodeEdgeKind::Calls),
            edge("s-h5", "s-h4", CodeEdgeKind::Calls),
            edge("s-r", "s-h", CodeEdgeKind::Calls),
            edge("s-dr", "s-h5", CodeEdgeKind::Calls),
            edge("s-save", "s-inc", CodeEdgeKind::DependsOn),
        ];
        Ok(ParsedSource {
            language: language.to_string(),
            content_hash: "sha256:cross-tier".to_string(),
            parser_version: "fake-cross-tier-1".to_string(),
            symbols,
            edges,
            diagnostics: Vec::new(),
        })
    }
}

fn service() -> CodeIntelligenceService {
    CodeIntelligenceService::new(
        Arc::new(CrossTierParser),
        Arc::new(
            InMemorySources::new().with_commit(
                COMMIT_A,
                [
                    "domain/core/counter.rs",
                    "services/api/handler.rs",
                    "services/api/h2.rs",
                    "services/api/h3.rs",
                    "services/api/h4.rs",
                    "services/api/h5.rs",
                    "ui/views/page.rs",
                    "ui/views/deep.rs",
                    "db/migrations/repo.rs",
                ]
                .iter()
                .map(|path| SourceFile::new(path, "fn _() {}\n"))
                .collect(),
            ),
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
            &code_intelligence::domain::SymbolQuery {
                repository_id: REPO.to_string(),
                revision: COMMIT_A.to_string(),
                query: name.to_string(),
                kinds: Vec::new(),
                path_glob: None,
                language: None,
                page: code_intelligence::domain::PageRequest::new(200),
            },
        )
        .expect("search must succeed");
    page.items
        .iter()
        .find(|symbol| symbol.name == name)
        .map(|symbol| symbol.id.clone())
        .unwrap_or_else(|| panic!("symbol {name} not found"))
}

fn query(target: &str, skip: Vec<Tier>) -> CrossTierQuery {
    CrossTierQuery {
        repository_id: REPO.to_string(),
        revision: COMMIT_A.to_string(),
        target: target.to_string(),
        skip_tiers: skip,
    }
}

fn symbol_of(result: &CrossTierResult, id: &str) {
    assert!(
        result
            .affected
            .iter()
            .any(|item| item.symbol.as_deref() == Some(id)),
        "missing {id}: {:?}",
        result
            .affected
            .iter()
            .map(|item| item.symbol.as_deref().unwrap_or("<unresolved>"))
            .collect::<Vec<_>>()
    );
}

// ---------------------------------------------------------------------------
// CAPI-41 code.affected_cross_tier
// ---------------------------------------------------------------------------

#[test]
fn capi41_cross_tier_hit_reports_every_other_tier_in_range() {
    let svc = service();
    let ctx = ctx();
    analyze(&svc, &ctx);

    let result = svc
        .affected_cross_tier(&ctx, &query("increment", Vec::new()))
        .unwrap();

    // target resolved by name (to its version-scoped id)
    assert_eq!(result.target, name_id(&svc, &ctx, "increment"));
    // seven symbols in other tiers within the depth cap
    assert_eq!(result.affected.len(), 7, "{:?}", result.affected);
    // direct (depth 1) + indirect (depth >= 2)
    let id_of = |name: &str| name_id(&svc, &ctx, name);
    for name in [
        "handle", "step2", "step3", "step4", "step5", "render", "save",
    ] {
        symbol_of(&result, &id_of(name));
    }
    let impact_of = |name: &str| {
        let id = id_of(name);
        result
            .affected
            .iter()
            .find(|item| item.symbol.as_deref() == Some(&id))
            .unwrap()
            .impact
    };
    assert_eq!(impact_of("handle"), TierImpact::Direct, "one hop is direct");
    assert_eq!(
        impact_of("step2"),
        TierImpact::Indirect,
        "two hops is indirect"
    );
    assert_eq!(
        impact_of("render"),
        TierImpact::Indirect,
        "two hops is indirect"
    );
    // distinct tiers, sorted
    assert_eq!(
        result.tiers_affected,
        vec![Tier::Ui, Tier::Service, Tier::Persistence]
    );
    // file paths are reported
    let handle = result
        .affected
        .iter()
        .find(|item| item.symbol.as_deref() == Some(&id_of("handle")))
        .unwrap();
    assert_eq!(handle.file.as_deref(), Some("services/api/handler.rs"));
}

#[test]
fn capi41_depth_six_symbol_is_truncated_at_depth_five() {
    let svc = service();
    let ctx = ctx();
    analyze(&svc, &ctx);

    let result = svc
        .affected_cross_tier(&ctx, &query("increment", Vec::new()))
        .unwrap();

    // depth 5 is the last hop reported
    let id_of = |name: &str| name_id(&svc, &ctx, name);
    symbol_of(&result, &id_of("step5"));
    let deep = id_of("deep_render");
    assert!(
        !result
            .affected
            .iter()
            .any(|item| item.symbol.as_deref() == Some(&deep)),
        "the depth-6 symbol must be truncated: {:?}",
        result.affected
    );
    // only the in-range ui symbol appears
    assert_eq!(
        result
            .affected
            .iter()
            .filter(|item| item.tier == Tier::Ui)
            .count(),
        1
    );
}

#[test]
fn capi41_skip_tiers_excludes_but_still_expands_through() {
    let svc = service();
    let ctx = ctx();
    analyze(&svc, &ctx);

    let result = svc
        .affected_cross_tier(&ctx, &query("increment", vec![Tier::Ui]))
        .unwrap();

    // both ui symbols excluded from the report
    assert!(
        !result.affected.iter().any(|item| item.tier == Tier::Ui),
        "skipped tier must not be reported: {:?}",
        result.affected
    );
    // the walk still expands through ui: the service chain stays intact
    assert_eq!(result.affected.len(), 6, "{:?}", result.affected);
    symbol_of(&result, &name_id(&svc, &ctx, "step5"));
    assert_eq!(
        result.tiers_affected,
        vec![Tier::Service, Tier::Persistence]
    );
}

#[test]
fn capi41_depends_on_edge_reports_breaking() {
    let svc = service();
    let ctx = ctx();
    analyze(&svc, &ctx);

    let result = svc
        .affected_cross_tier(&ctx, &query("increment", Vec::new()))
        .unwrap();
    let save_id = name_id(&svc, &ctx, "save");
    let save = result
        .affected
        .iter()
        .find(|item| item.symbol.as_deref() == Some(&save_id))
        .unwrap();
    assert_eq!(save.tier, Tier::Persistence);
    assert_eq!(
        save.impact,
        TierImpact::Breaking,
        "a hard dependency edge is breaking"
    );
}

#[test]
fn capi41_same_tier_as_target_is_not_reported() {
    let svc = service();
    let ctx = ctx();
    analyze(&svc, &ctx);

    let result = svc
        .affected_cross_tier(&ctx, &query("increment", Vec::new()))
        .unwrap();

    let dec = name_id(&svc, &ctx, "decrement");
    assert!(
        !result
            .affected
            .iter()
            .any(|item| item.symbol.as_deref() == Some(&dec)),
        "same-tier symbols are out of scope: {:?}",
        result.affected
    );
    assert!(
        !result.tiers_affected.contains(&Tier::Domain),
        "the target tier is not an affected tier"
    );
}

#[test]
fn capi41_unknown_target_is_not_found() {
    let svc = service();
    let ctx = ctx();
    analyze(&svc, &ctx);

    let error = svc
        .affected_cross_tier(&ctx, &query("nope", Vec::new()))
        .unwrap_err();
    assert_eq!(error.code(), "NOT_FOUND");
}

#[test]
fn capi41_target_resolves_by_symbol_id() {
    let svc = service();
    let ctx = ctx();
    analyze(&svc, &ctx);

    let id = name_id(&svc, &ctx, "increment");
    let result = svc
        .affected_cross_tier(&ctx, &query(&id, Vec::new()))
        .unwrap();
    assert_eq!(result.target, id);
    assert_eq!(result.affected.len(), 7);
}

#[test]
fn classify_tier_uses_path_language_and_name_with_documented_priority() {
    // priority order: infra -> persistence -> ui -> service -> domain
    assert_eq!(
        classify_tier(&fabricated("infra/Dockerfile", "dockerfile", "build")),
        Tier::Infra
    );
    assert_eq!(
        classify_tier(&fabricated("deploy/k8s.yaml", "rust", "deploy")),
        Tier::Infra
    );
    assert_eq!(
        classify_tier(&fabricated("db/migrations/001.rs", "rust", "migrate")),
        Tier::Persistence
    );
    assert_eq!(
        classify_tier(&fabricated("src/user.rs", "mybatis", "selectUser")),
        Tier::Persistence
    );
    assert_eq!(
        classify_tier(&fabricated("ui/views/page.rs", "rust", "render")),
        Tier::Ui
    );
    assert_eq!(
        classify_tier(&fabricated("src/App.vue", "vue", "App")),
        Tier::Ui
    );
    assert_eq!(
        classify_tier(&fabricated("services/api/handler.rs", "rust", "handle")),
        Tier::Service
    );
    assert_eq!(
        classify_tier(&fabricated(
            "src/auth_controller.rs",
            "rust",
            "AuthController"
        )),
        Tier::Service
    );
    assert_eq!(
        classify_tier(&fabricated("domain/core/counter.rs", "rust", "increment")),
        Tier::Domain
    );
}

fn fabricated(path: &str, language: &str, name: &str) -> Symbol {
    let mut symbol = symbol_at(
        format!("fab-{path}").as_str(),
        name,
        name,
        SymbolKind::Function,
        path,
    );
    symbol.language = language.to_string();
    symbol
}
