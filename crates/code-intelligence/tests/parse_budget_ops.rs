//! W-3.11 goldens — worker recycling + per-file parse budget.
//!
//! Honest boundary: the concrete worker runtime lands at P8 (the service is the
//! single-process reference implementation today), and no checkpoint /
//! parse-budget op is registered in the frozen 291-op registry (SCHEMA_CLOSED).
//! These goldens exercise the `ParseBudget` state machine wired into
//! `CodeIntelligenceService`: the recycling cycle (worker generation) and the
//! per-file transparent fallback (a file that trips the timeout / cost budget,
//! or a parse failure, is skipped for that file only — the batch is not failed;
//! a batch in which no symbol could be extracted still fails, so the index is
//! never silently empty).

use std::sync::Arc;

use code_intelligence::domain::{AnalyzeRepository, GetJob, RepoRevision, SourceFile};
use code_intelligence::service::{
    CodeIntelligenceService, InMemorySources, SCOPE_INDEX, SCOPE_INDEX_ADMIN, SCOPE_READ,
};
use code_intelligence::{
    CodeError, CodeLocation, ParseBudget, ParseBudgetConfig, ParsedSource, ParserPort, Resolution,
    SupportLevel, Symbol, SymbolKind,
};
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

const REPO: &str = "repo-1";
const COMMIT: &str = "cccccccccccccccccccccccccccccccccccccccc";
const PROFILE: &str = "stub-parser-1";

/// A deterministic stub parser port: `Ported` for `rust`, `NotPorted` otherwise.
/// `parse` fails (typed `SourceParseFailed`) for the configured paths and returns
/// a valid one-symbol `ParsedSource` otherwise.
struct StubParser {
    fail_paths: Vec<String>,
}

impl StubParser {
    fn new(fail_paths: &[&str]) -> Self {
        Self {
            fail_paths: fail_paths.iter().map(|path| path.to_string()).collect(),
        }
    }
}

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
        if self.fail_paths.iter().any(|fail| fail == path) {
            return Err(CodeError::SourceParseFailed {
                message: format!("{path}: stub parse failure"),
            });
        }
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
            SCOPE_READ.to_string(),
            SCOPE_INDEX.to_string(),
            SCOPE_INDEX_ADMIN.to_string(),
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

fn request() -> AnalyzeRepository {
    AnalyzeRepository {
        revision: RepoRevision::git(REPO, COMMIT),
        parser_profile: PROFILE.to_string(),
        include_globs: Vec::new(),
        exclude_globs: Vec::new(),
        asynchronous: true,
    }
}

/// `n` small `.rs` files, none of which fail.
fn n_files(n: u32) -> Vec<SourceFile> {
    (0..n)
        .map(|i| SourceFile::new(&format!("src/f{i}.rs"), "fn f() {}\n"))
        .collect()
}

#[test]
fn the_recycle_cycle_recycles_the_worker_every_n_files() {
    // Recycle every 2 files; a generous timeout / cost budget so no file falls
    // back (the golden isolates the recycling cycle).
    let budget = ParseBudget::new(ParseBudgetConfig {
        recycle_every: 2,
        per_file_timeout_ms: 100_000,
        per_file_budget_cost: 1_000_000,
    });
    let svc = CodeIntelligenceService::new(
        Arc::new(StubParser::new(&[])),
        Arc::new(InMemorySources::new().with_commit(COMMIT, n_files(5))),
    )
    .with_parse_budget(budget);
    let ctx = ctx();
    let handle = svc.submit_analysis(&ctx, &request()).unwrap();
    let after = svc.run_analysis(&ctx, &handle.job_id).unwrap();
    assert_eq!(after.stage, "ready");
    // 5 files, recycle_every = 2 → the worker is recycled before file 3 (gen 1)
    // and before file 5 (gen 2).
    assert_eq!(
        svc.parse_worker_generation(),
        2,
        "the worker is recycled every recycle_every files"
    );
}

#[test]
fn a_parse_failure_is_a_per_file_fallback_not_a_batch_failure() {
    let budget = ParseBudget::new(ParseBudgetConfig {
        recycle_every: 250,
        per_file_timeout_ms: 100_000,
        per_file_budget_cost: 1_000_000,
    });
    let svc = CodeIntelligenceService::new(
        Arc::new(StubParser::new(&["src/bad.rs"])),
        Arc::new(InMemorySources::new().with_commit(
            COMMIT,
            vec![
                SourceFile::new("src/ok1.rs", "fn ok1() {}\n"),
                SourceFile::new("src/ok2.rs", "fn ok2() {}\n"),
                SourceFile::new("src/bad.rs", "fn bad() {}\n"),
            ],
        )),
    )
    .with_parse_budget(budget);
    let ctx = ctx();
    let handle = svc.submit_analysis(&ctx, &request()).unwrap();
    // The batch is NOT failed: the two good files still publish a revision.
    let after = svc.run_analysis(&ctx, &handle.job_id).unwrap();
    assert_eq!(
        after.stage, "ready",
        "a per-file parse failure must not fail the batch"
    );
    assert!(after.canonical_committed);
    let manifest = svc.analysis_manifest(&ctx, &handle.job_id).unwrap();
    assert_eq!(manifest.indexed_files, 2, "the two good files are indexed");
    assert_eq!(
        manifest.skipped_files, 1,
        "the failing file is skipped for that file only"
    );
    assert!(
        manifest
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "PARSE_FAILED"),
        "the per-file fallback is reported as a PARSE_FAILED diagnostic"
    );
}

#[test]
fn a_budget_timeout_fallback_fails_the_batch_when_every_file_falls_back() {
    // per_file_timeout_ms = 0 → every file's elapsed (>= 0) trips the timeout,
    // so every file falls back and no symbol is extracted: the batch fails
    // (the index is never silently empty).
    let budget = ParseBudget::new(ParseBudgetConfig {
        recycle_every: 250,
        per_file_timeout_ms: 0,
        per_file_budget_cost: 1_000_000,
    });
    let svc = CodeIntelligenceService::new(
        Arc::new(StubParser::new(&[])),
        Arc::new(InMemorySources::new().with_commit(COMMIT, n_files(2))),
    )
    .with_parse_budget(budget);
    let ctx = ctx();
    let handle = svc.submit_analysis(&ctx, &request()).unwrap();
    let error = svc.run_analysis(&ctx, &handle.job_id).unwrap_err();
    assert!(
        matches!(error, CodeError::SourceParseFailed { .. }),
        "a batch in which every file fell back still fails (no silent empty index)"
    );
    let view = svc
        .get_analysis_job(
            &ctx,
            &GetJob {
                job_id: handle.job_id.clone(),
            },
        )
        .unwrap();
    assert_eq!(view.stage, "failed");
}

#[test]
fn the_recycle_cycle_is_idempotent_and_observable() {
    let mut budget = ParseBudget::new(ParseBudgetConfig {
        recycle_every: 3,
        per_file_timeout_ms: 100_000,
        per_file_budget_cost: 1_000_000,
    });
    assert_eq!(budget.worker_generation(), 0);
    // 3 files → a recycle is due after the 3rd.
    for _ in 0..3 {
        let decision = budget.observe_parse(0, 1);
        assert!(!decision.fallback);
    }
    assert!(budget.should_recycle());
    budget.record_recycle();
    assert_eq!(budget.worker_generation(), 1);
    assert!(!budget.should_recycle());
    // Idempotent: no recycle due → no double increment.
    budget.record_recycle();
    assert_eq!(budget.worker_generation(), 1);
}
