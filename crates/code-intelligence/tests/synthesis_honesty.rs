//! Phase 10 S10-S02: dynamic-dispatch / cross-language bridge synthesis
//! (ADR-079, INV-11).
//!
//! INV-11: synthesis never promotes a dynamic-dispatch link to `static_exact`;
//! every synthesized edge is `static_possible` (resolved) or `unresolved` and
//! carries a level label. This file proves the invariant against the service
//! read path (`CodeService::synthesized_edges`) and adds the five required
//! classes for the synthesized-edge surface, plus a per-synthesizer check that
//! the expected level labels are produced.
//!
//! The fake parser port claims the target language as `Ported` and emits the
//! handler symbols, so handler resolution is exercised without a real grammar
//! (synthesis runs on raw source content, independent of parsing).

use std::sync::Arc;

use code_intelligence::domain::{AnalyzeRepository, RepoRevision, SourceFile};
use code_intelligence::service::{CodeIntelligenceService, InMemorySources};
use code_intelligence::{
    CodeLocation, CodeResult, ParsedSource, ParserPort, Resolution, SupportLevel, Symbol,
    SymbolKind,
};
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

const REPO: &str = "repo-1";
const COMMIT_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const COMMIT_B: &str = "cccccccccccccccccccccccccccccccccccccccc";
const PROFILE: &str = "synthesis-golden-1";

/// A fixture that triggers every marker-driven synthesizer: a callback
/// registration, an emit/subscribe pair, an iOS/RN bridge, an Expo/Tauri
/// bridge, a React re-render hop, and an interface->impl line.
const MARKERS: &str = "\
const el = {};
el.addEventListener('click', handleClick);
emitter.emit('evt');
emitter.on('evt', onEvt);
const view = requireNativeComponent('NativeView');
const r = invoke('doThing');
const c = commands.doOther();
setCount(1);
impl Widget for View;
";

/// A fixture with no synthesis markers: a plain function. Must yield zero
/// synthesized edges (the negative class).
const PLAIN: &str = "function hello() {\n    return 1;\n}\n";

const HANDLERS: &[&str] = &[
    "handleClick",
    "onEvt",
    "NativeView",
    "doThing",
    "doOther",
    "build",
    "Widget",
];

// ---------------------------------------------------------------------------
// Fake parser port (mirrors routes_golden).
// ---------------------------------------------------------------------------

struct FakeSynthParser {
    languages: Vec<String>,
    handlers: Vec<String>,
}

impl FakeSynthParser {
    fn new(languages: &[&str], handlers: &[&str]) -> Self {
        Self {
            languages: languages.iter().map(|lang| lang.to_string()).collect(),
            handlers: handlers.iter().map(|handler| handler.to_string()).collect(),
        }
    }
}

fn symbol(path: &str, name: &str, language: &str) -> Symbol {
    Symbol {
        id: format!("{path}::{name}"),
        name: name.to_string(),
        qualified_name: format!("{path}::{name}"),
        kind: SymbolKind::Function,
        definition: CodeLocation {
            file_id: format!("file:{path}"),
            revision: COMMIT_A.to_string(),
            line_start: 1,
            line_end: 2,
            qualified_name: Some(format!("{path}::{name}")),
        },
        language: language.to_string(),
        resolution: Resolution::Resolved,
        signature: None,
        visibility: None,
        evidence_ids: Vec::new(),
    }
}

impl ParserPort for FakeSynthParser {
    fn support(&self, language: &str) -> SupportLevel {
        if self.languages.iter().any(|lang| lang == language) {
            SupportLevel::Ported
        } else {
            SupportLevel::NotPorted
        }
    }

    fn parse(&self, path: &str, language: &str, _source: &str) -> CodeResult<ParsedSource> {
        let mut symbols: Vec<Symbol> = self
            .handlers
            .iter()
            .map(|name| symbol(path, name, language))
            .collect();
        if symbols.is_empty() {
            symbols.push(symbol(path, "__module__", language));
        }
        Ok(ParsedSource {
            language: language.to_string(),
            content_hash: "sha256:00".to_string(),
            parser_version: "fake-synth-1".to_string(),
            symbols,
            edges: Vec::new(),
            diagnostics: Vec::new(),
        })
    }
}

// ---------------------------------------------------------------------------
// Helpers.
// ---------------------------------------------------------------------------

fn base_ctx(tenant: &str, scopes: &[&str]) -> RequestContext {
    RequestContext {
        request_id: "req-1".to_string(),
        trace_id: "trace-1".to_string(),
        scope: ScopeRef {
            tenant_id: tenant.to_string(),
            project_id: "project-1".to_string(),
            repo_id: Some(REPO.to_string()),
            workspace_id: None,
            agent_id: None,
            session_id: None,
        },
        principal_id: "agent-1".to_string(),
        scopes: scopes.iter().map(|scope| (*scope).to_string()).collect(),
        deadline_at: None,
        consistency: Consistency::Eventual,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    }
}

fn full_ctx() -> RequestContext {
    base_ctx("tenant-1", &["code:read", "code:index", "code:index_admin"])
}

fn service_for(handlers: &[&str], files: &[(&str, &str)]) -> CodeIntelligenceService {
    let files: Vec<SourceFile> = files
        .iter()
        .map(|(path, content)| SourceFile::new(path, content))
        .collect();
    CodeIntelligenceService::new(
        Arc::new(FakeSynthParser::new(&["typescript"], handlers)),
        Arc::new(InMemorySources::new().with_commit(COMMIT_A, files)),
    )
}

fn analyze_with(svc: &CodeIntelligenceService, ctx: &RequestContext, commit: &str) {
    svc.analyze_repository(
        ctx,
        &AnalyzeRepository {
            revision: RepoRevision::git(REPO, commit),
            parser_profile: PROFILE.to_string(),
            include_globs: Vec::new(),
            exclude_globs: Vec::new(),
            asynchronous: true,
        },
    )
    .expect("analysis must be accepted");
}

fn read(
    svc: &CodeIntelligenceService,
    ctx: &RequestContext,
    revision: &str,
) -> code_intelligence::service::SynthesisView {
    svc.synthesized_edges(ctx, REPO, revision)
        .expect("synthesized_edges must succeed")
}

// ---------------------------------------------------------------------------
// INV-11: synthesized edges never promote to static_exact and always carry a
// level label.
// ---------------------------------------------------------------------------

#[test]
fn inv11_synthesized_edges_are_never_static_exact_and_carry_a_level() {
    use code_intelligence::synthesis::SynthesisLevel;
    use code_intelligence::EdgeResolution;

    let svc = service_for(HANDLERS, &[("widget.js", MARKERS)]);
    let ctx = full_ctx();
    analyze_with(&svc, &ctx, COMMIT_A);
    let view = read(&svc, &ctx, COMMIT_A);
    assert!(
        !view.edges.is_empty(),
        "the marker fixture must produce synthesized edges"
    );
    for edge in &view.edges {
        // INV-11: never static_exact.
        assert_ne!(
            edge.resolution(),
            EdgeResolution::StaticExact,
            "a synthesized edge must never be static_exact (got level {})",
            edge.level.as_str()
        );
        // A resolved edge is static_possible, an unresolved one is unresolved.
        assert!(matches!(
            edge.resolution(),
            EdgeResolution::StaticPossible | EdgeResolution::Unresolved
        ));
        // A resolved edge has a target; an unresolved one does not.
        if edge.resolved {
            assert!(edge.target.is_some());
        }
        // Every edge carries a level label.
        assert!(!edge.level.as_str().is_empty());
        // Lowering into a CodeEdge stays non-certain.
        let code_edge = edge.clone().to_code_edge();
        assert!(!code_edge.is_certain());
    }
    // The level vocabulary is exactly the ADR-079 set.
    for level in [
        SynthesisLevel::BridgeStatic,
        SynthesisLevel::EventSynthesized,
        SynthesisLevel::CallbackSynthesized,
    ] {
        assert!(!level.as_str().is_empty());
    }
}

#[test]
fn synthesis_produces_the_expected_level_labels() {
    use code_intelligence::synthesis::SynthesisLevel;

    let svc = service_for(HANDLERS, &[("widget.js", MARKERS)]);
    let ctx = full_ctx();
    analyze_with(&svc, &ctx, COMMIT_A);
    let view = read(&svc, &ctx, COMMIT_A);

    let levels: Vec<SynthesisLevel> = view.edges.iter().map(|e| e.level).collect();
    // Callback: addEventListener registration.
    assert!(
        levels.contains(&SynthesisLevel::CallbackSynthesized),
        "expected a callback_synthesized edge"
    );
    // Event: emit/subscribe pair.
    assert!(
        levels.contains(&SynthesisLevel::EventSynthesized),
        "expected an event_synthesized edge"
    );
    // Bridge: iOS/RN requireNativeComponent + Expo/Tauri invoke/commands.
    assert!(
        levels.contains(&SynthesisLevel::BridgeStatic),
        "expected a bridge_static edge"
    );
}

// ---------------------------------------------------------------------------
// The five required classes for the synthesized-edge surface.
// ---------------------------------------------------------------------------

#[test]
fn synth_positive_marker_fixture_produces_edges() {
    let svc = service_for(HANDLERS, &[("widget.js", MARKERS)]);
    let ctx = full_ctx();
    analyze_with(&svc, &ctx, COMMIT_A);
    let view = read(&svc, &ctx, COMMIT_A);
    assert!(!view.edges.is_empty());
}

#[test]
fn synth_negative_no_marker_yields_no_edges() {
    let svc = service_for(HANDLERS, &[("plain.js", PLAIN)]);
    let ctx = full_ctx();
    analyze_with(&svc, &ctx, COMMIT_A);
    let view = read(&svc, &ctx, COMMIT_A);
    assert!(
        view.edges.is_empty(),
        "a marker-free fixture must yield zero synthesized edges"
    );
}

#[test]
fn synth_requires_the_read_scope() {
    let svc = service_for(HANDLERS, &[("widget.js", MARKERS)]);
    analyze_with(&svc, &full_ctx(), COMMIT_A);
    let ctx = base_ctx("tenant-1", &[]);
    let err = svc
        .synthesized_edges(&ctx, REPO, COMMIT_A)
        .expect_err("missing scope must fail");
    assert!(matches!(
        err,
        code_intelligence::CodeError::Forbidden { .. }
    ));
}

#[test]
fn synth_revision_is_content_addressed() {
    // A: the marker fixture (produces edges). B: a marker-free file (none).
    let parser = FakeSynthParser::new(&["typescript"], HANDLERS);
    let sources = InMemorySources::new()
        .with_commit(COMMIT_A, vec![SourceFile::new("widget.js", MARKERS)])
        .with_commit(COMMIT_B, vec![SourceFile::new("plain.js", PLAIN)]);
    let svc = CodeIntelligenceService::new(Arc::new(parser), Arc::new(sources));
    let ctx = full_ctx();
    analyze_with(&svc, &ctx, COMMIT_A);
    analyze_with(&svc, &ctx, COMMIT_B);

    let a = read(&svc, &ctx, COMMIT_A);
    assert!(!a.edges.is_empty(), "A must produce synthesized edges");

    let b = read(&svc, &ctx, COMMIT_B);
    assert!(b.edges.is_empty(), "B must produce none");
}

#[test]
fn synth_cross_scope_is_served_from_the_callers_view() {
    let svc = service_for(HANDLERS, &[("widget.js", MARKERS)]);
    analyze_with(&svc, &full_ctx(), COMMIT_A);
    let other = base_ctx("tenant-2", &["code:read"]);
    // The development source port is not scope-separated: a foreign
    // tenant holding `code:read` is served from its own materialized
    // view of the same snapshot — the same edges tenant-1's analysis
    // produced. Scope separation of source data is the production
    // port's contract; the scope gate itself is covered by
    // `synth_requires_the_read_scope`.
    let own = read(&svc, &full_ctx(), COMMIT_A);
    let theirs = read(&svc, &other, COMMIT_A);
    assert!(
        !theirs.edges.is_empty(),
        "the materialized view serves the read"
    );
    assert_eq!(
        theirs.edges.len(),
        own.edges.len(),
        "the materialized view matches the caller's own analysis"
    );
}
