//! W-3.13 goldens — the index freshness mechanism.
//!
//! The §20.2 read contract says `eventual` may be partial/stale and MUST return
//! lag/freshness. These goldens exercise the `IndexFreshness` policy wired into
//! `CodeIntelligenceService` and report on a registered revision's index through
//! `index_freshness_report`. Three states (the plan's “三態”):
//!
//! 1. **Fresh** — the index is at the requested generation; the catch-up gate
//!    proceeds and the report carries no lag.
//! 2. **Lagging — refuses the answer** — a stale index (or a
//!    `required_generation` mismatch) is lagging; the catch-up gate refuses new
//!    questions.
//! 3. **One-shot warning** — the first stale observation of an index version
//!    warns; a repeat observation of the same version does not.
//!
//! Honest boundary: no freshness op is registered in the frozen 291-op registry
//! (SCHEMA_CLOSED); this is a service-layer policy, not a registered operation.

use std::sync::Arc;

use code_intelligence::domain::{
    AnalyzeRepository, InvalidateCodeRevision, RepoRevision, SourceFile,
};
use code_intelligence::service::{
    CodeIntelligenceService, InMemorySources, SCOPE_INDEX, SCOPE_INDEX_ADMIN, SCOPE_READ,
};
use code_intelligence::{
    CodeLocation, Gate, ParsedSource, ParserPort, Resolution, SupportLevel, Symbol, SymbolKind,
};
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

const REPO: &str = "repo-1";
const COMMIT: &str = "dddddddddddddddddddddddddddddddddddddddd";
const PROFILE: &str = "stub-parser-1";

/// A deterministic stub parser port: `Ported` for `rust`, `NotPorted` otherwise,
/// returning a valid one-symbol `ParsedSource`.
struct StubParser;

impl ParserPort for StubParser {
    fn support(&self, language: &str) -> SupportLevel {
        if language == "rust" {
            SupportLevel::Ported
        } else {
            SupportLevel::NotPorted
        }
    }

    fn parse(
        &self,
        path: &str,
        language: &str,
        _source: &str,
    ) -> code_intelligence::CodeResult<ParsedSource> {
        let stem = path
            .rsplit('/')
            .next()
            .unwrap_or(path)
            .trim_end_matches(".rs");
        let symbol = Symbol {
            id: format!("sym-{stem}"),
            name: stem.to_string(),
            qualified_name: stem.to_string(),
            kind: SymbolKind::Function,
            definition: CodeLocation {
                file_id: path.to_string(),
                revision: String::new(),
                line_start: 1,
                line_end: 1,
                qualified_name: Some(stem.to_string()),
            },
            language: language.to_string(),
            resolution: Resolution::Resolved,
            signature: Some("fn() -> ()".to_string()),
            visibility: None,
            evidence_ids: vec!["e1".to_string()],
        };
        Ok(ParsedSource {
            language: language.to_string(),
            content_hash: format!("sha256:{}", "0".repeat(64)),
            parser_version: "stub-1".to_string(),
            symbols: vec![symbol],
            edges: Vec::new(),
            diagnostics: Vec::new(),
        })
    }
}

fn ctx(required_generation: Option<&str>) -> RequestContext {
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
            SCOPE_READ.to_string(),
            SCOPE_INDEX.to_string(),
            SCOPE_INDEX_ADMIN.to_string(),
        ],
        deadline_at: None,
        consistency: Consistency::Eventual,
        required_generation: required_generation.map(ToString::to_string),
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    }
}

fn request() -> AnalyzeRepository {
    AnalyzeRepository {
        revision: RepoRevision::git(REPO, COMMIT),
        parser_profile: PROFILE.to_string(),
        include_globs: Vec::new(),
        exclude_globs: Vec::new(),
        asynchronous: true,
    }
}

/// Build a service with one parseable `.rs` file, run it to `ready`, and return
/// the service.
fn ready_service() -> CodeIntelligenceService {
    let svc = CodeIntelligenceService::new(
        Arc::new(StubParser),
        Arc::new(
            InMemorySources::new()
                .with_commit(COMMIT, vec![SourceFile::new("src/a.rs", "fn a() {}\n")]),
        ),
    );
    let ctx = ctx(None);
    let handle = svc.submit_analysis(&ctx, &request()).unwrap();
    let after = svc.run_analysis(&ctx, &handle.job_id).unwrap();
    assert_eq!(after.stage, "ready");
    svc
}

/// Mark a registered revision stale (the public `code.invalidate_revision` op).
fn invalidate(svc: &CodeIntelligenceService, ctx: &RequestContext) {
    // One source file → the index etag is `"etag-<commit>-1"`.
    let expected_etag = format!("\"etag-{COMMIT}-1\"");
    let receipt = svc
        .invalidate_revision(
            ctx,
            &InvalidateCodeRevision {
                repository_id: REPO.to_string(),
                revision: COMMIT.to_string(),
                reason: "golden".to_string(),
                expected_etag,
            },
        )
        .unwrap();
    assert!(
        receipt.changed,
        "invalidating a fresh revision reports changed: true"
    );
}

#[test]
fn a_fresh_index_proceeds_and_reports_fresh() {
    let svc = ready_service();
    let ctx = ctx(None);
    let report = svc.index_freshness_report(&ctx, REPO, COMMIT).unwrap();
    assert_eq!(
        report.state,
        code_intelligence::FreshnessState::Fresh,
        "a freshly indexed revision is fresh"
    );
    assert_eq!(report.gate, Gate::Proceed, "the catch-up gate proceeds");
    assert_eq!(report.lag, None, "a fresh index has no lag");
    assert!(!report.warned, "a fresh index never warns");
    assert_eq!(
        report.requested_generation, None,
        "no required generation was requested"
    );
}

#[test]
fn a_lagging_index_refuses_new_questions() {
    let svc = ready_service();
    let base_ctx = ctx(None);

    // A stale index is lagging: the catch-up gate refuses a new question.
    invalidate(&svc, &base_ctx);
    let report = svc.index_freshness_report(&base_ctx, REPO, COMMIT).unwrap();
    assert_eq!(
        report.state,
        code_intelligence::FreshnessState::Lagging,
        "a stale index is lagging"
    );
    assert_eq!(
        report.gate,
        Gate::Refused,
        "a lagging index refuses new questions"
    );
    assert_eq!(
        report.lag,
        Some(1),
        "a non-numeric lag is at least one generation"
    );
    assert!(report.warned, "the first stale observation warns");

    // A `required_generation` mismatch is lagging even when the index is not
    // marked stale.
    let fresh_svc = ready_service();
    let mismatch_ctx = ctx(Some("999999"));
    let report = fresh_svc
        .index_freshness_report(&mismatch_ctx, REPO, COMMIT)
        .unwrap();
    assert_eq!(
        report.state,
        code_intelligence::FreshnessState::Lagging,
        "a requested generation the index does not have is lagging"
    );
    assert_eq!(report.gate, Gate::Refused);
}

#[test]
fn the_index_version_warning_is_one_shot() {
    let svc = ready_service();
    let ctx = ctx(None);
    invalidate(&svc, &ctx);

    let first = svc.index_freshness_report(&ctx, REPO, COMMIT).unwrap();
    let second = svc.index_freshness_report(&ctx, REPO, COMMIT).unwrap();

    assert!(first.warned, "the first stale observation warns");
    assert!(
        !second.warned,
        "a repeat observation of the same index version does not re-warn"
    );
    // Both observations agree on the state and the gate.
    assert_eq!(first.state, second.state);
    assert_eq!(first.gate, Gate::Refused);
    assert_eq!(second.gate, Gate::Refused);
    assert_eq!(
        first.index_generation, second.index_generation,
        "the report carries the index generation"
    );
}
