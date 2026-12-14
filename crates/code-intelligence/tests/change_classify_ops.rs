//! `code.change_classify` (CAPI-45) — the 4-stage git-diff classification
//! (§4.12). Golden coverage for the acceptance: the 4-stage pipeline (with the
//! CI detached-HEAD `origin/<ref>` fallback), the per-function three-state
//! classification (`unchanged` / `signature_changed` / `body_changed`),
//! "signature change drives risk" (body-only caps at `Low`), and the
//! idempotency of the (deterministic) marker-update input.

#![cfg(feature = "parser-rust")]

use std::sync::Arc;

use code_intelligence::domain::{
    AnalyzeRepository, ChangeClassifyQuery, ClassifyChangeKind, PageRequest, RepoRevision,
    RiskLevel, SourceFile, SymbolQuery,
};
use code_intelligence::parsers::rust::RustParser;
use code_intelligence::service::{
    CodeIntelligenceService, InMemorySources, SCOPE_INDEX, SCOPE_INDEX_ADMIN, SCOPE_READ,
};
use code_intelligence::CodeError;
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

const REPO: &str = "repo-1";
const PROFILE: &str = "tree-sitter-rust-0.24.2/ts-0.25.10";
const COMMIT_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const COMMIT_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const COMMIT_C: &str = "cccccccccccccccccccccccccccccccccccccccc";
const COMMIT_D: &str = "dddddddddddddddddddddddddddddddddddddddd";
const COMMIT_E: &str = "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee";
const COMMIT_F: &str = "ffffffffffffffffffffffffffffffffffffffff";

/// Base of the three-state / signature pair: `add` (i32), `same`, `kept`,
/// and `main` which calls `add`.
const A_LIB: &str = "\
mod core {
    pub fn add(a: i32, b: i32) -> i32 {
        a + b
    }

    pub fn same(x: i32) -> i32 {
        x
    }

    pub fn kept() {}
}

fn main() {
    let _ = core::add(1, 2);
}
";

/// Head of the three-state / signature pair: `add`'s signature changed
/// (i64), `same`'s body changed, `kept` was removed and `new_fn` was added,
/// while `main` (which still calls `add`) is untouched.
const B_LIB: &str = "\
mod core {
    pub fn add(a: i64, b: i64) -> i64 {
        a + b
    }

    pub fn same(x: i32) -> i32 {
        let _ = 1;
        x
    }

    pub fn new_fn() {}
}

fn main() {
    let _ = core::add(1, 2);
}
";

/// Base of the body-only pair: `f` returns `x`.
const C_LIB: &str = "\
mod core {
    pub fn f(x: i32) -> i32 {
        x
    }
}

fn main() {
    let _ = core::f(1);
}
";

/// Head of the body-only pair: `f`'s body changed, its signature is unchanged.
const D_LIB: &str = "\
mod core {
    pub fn f(x: i32) -> i32 {
        let _ = 2;
        x
    }
}

fn main() {
    let _ = core::f(1);
}
";

/// The no-change pair: `E` and `F` carry identical content.
const SAME_LIB: &str = "\
mod core {
    pub fn g() {}
}
";

fn sources() -> InMemorySources {
    InMemorySources::new()
        .with_commit(COMMIT_A, vec![SourceFile::new("src/lib.rs", A_LIB)])
        .with_commit(COMMIT_B, vec![SourceFile::new("src/lib.rs", B_LIB)])
        .with_commit(COMMIT_C, vec![SourceFile::new("src/lib.rs", C_LIB)])
        .with_commit(COMMIT_D, vec![SourceFile::new("src/lib.rs", D_LIB)])
        .with_commit(COMMIT_E, vec![SourceFile::new("src/lib.rs", SAME_LIB)])
        .with_commit(COMMIT_F, vec![SourceFile::new("src/lib.rs", SAME_LIB)])
}

fn service() -> CodeIntelligenceService {
    CodeIntelligenceService::new(Arc::new(RustParser::new()), Arc::new(sources()))
}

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

fn read_ctx() -> RequestContext {
    base_ctx("tenant-1", &[SCOPE_READ])
}

/// The index is always built by tenant-1's index-scoped principal; the
/// classification query then reads with its own context.
fn analyze(svc: &CodeIntelligenceService, commit: &str) {
    let ctx = base_ctx("tenant-1", &[SCOPE_READ, SCOPE_INDEX, SCOPE_INDEX_ADMIN]);
    svc.analyze_repository(
        &ctx,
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

/// Resolve a symbol's stable id in a specific revision by its simple name.
fn symbol_id(
    svc: &CodeIntelligenceService,
    ctx: &RequestContext,
    revision: &str,
    name: &str,
) -> Option<String> {
    let page = svc
        .find_symbols(
            ctx,
            &SymbolQuery {
                repository_id: REPO.to_string(),
                revision: revision.to_string(),
                query: name.to_string(),
                kinds: Vec::new(),
                path_glob: None,
                language: None,
                page: PageRequest::new(200),
            },
        )
        .ok()?;
    page.items
        .iter()
        .find(|symbol| symbol.qualified_name.ends_with(name))
        .map(|symbol| symbol.id.clone())
}

/// The changed symbol ids of the single `src/lib.rs` entry.
fn changed_symbols(result: &code_intelligence::domain::ChangeClassifyResult) -> &Vec<String> {
    let entry = result
        .changes
        .iter()
        .find(|entry| entry.file == "src/lib.rs")
        .expect("src/lib.rs is the only changed file");
    &entry.symbols
}

fn classify(
    svc: &CodeIntelligenceService,
    ctx: &RequestContext,
    base: &str,
    head: &str,
) -> code_intelligence::CodeResult<code_intelligence::domain::ChangeClassifyResult> {
    svc.change_classify(
        ctx,
        &ChangeClassifyQuery {
            repository_id: REPO.to_string(),
            base_revision: base.to_string(),
            head_revision: head.to_string(),
            paths: Vec::new(),
        },
    )
}

// ---------------------------------------------------------------------------
// 4-stage pipeline golden (incl. CI detached-HEAD fallback)
// ---------------------------------------------------------------------------

#[test]
fn change_classify_valid_reports_the_change() {
    let svc = service();
    let ctx = read_ctx();
    analyze(&svc, COMMIT_A);
    analyze(&svc, COMMIT_B);
    let result = classify(&svc, &ctx, COMMIT_A, COMMIT_B).expect("valid classification succeeds");
    // Stage 2 (`--numstat`) + stage 4: the one file differs.
    assert_eq!(result.changes.len(), 1, "exactly one file changed");
    let entry = &result.changes[0];
    assert_eq!(entry.file, "src/lib.rs");
    assert_eq!(entry.change_kind, ClassifyChangeKind::Modified);
    // `add` (signature), `same` (body), `kept` (removed), `new_fn` (added).
    assert!(!entry.symbols.is_empty(), "changed symbols are reported");
    // Stage 1 + risk: `add`'s signature changed and `main` calls it.
    assert_eq!(result.risk_level, RiskLevel::High);
    assert!(result.affected_modules.contains(&"src".to_string()));
}

#[test]
fn change_classify_detached_head_fallback_resolves_origin_ref() {
    // Only `origin/main` is registered as an alias; the bare `main` ref must
    // resolve through the CI detached-HEAD `origin/<ref>` fallback. Without
    // the fallback, `main` would be an unknown revision (NotFound).
    let sources = InMemorySources::new()
        .with_commit(COMMIT_A, vec![SourceFile::new("src/lib.rs", A_LIB)])
        .with_commit(COMMIT_B, vec![SourceFile::new("src/lib.rs", B_LIB)])
        .with_alias("origin/main", COMMIT_A);
    let svc = CodeIntelligenceService::new(Arc::new(RustParser::new()), Arc::new(sources));
    let ctx = read_ctx();
    analyze(&svc, COMMIT_A);
    analyze(&svc, COMMIT_B);
    let result = classify(&svc, &ctx, "main", COMMIT_B)
        .expect("the detached-HEAD `main` resolves via `origin/main`");
    // The fallback resolved `main` to `COMMIT_A`, so the diff matches A→B.
    assert_eq!(result.risk_level, RiskLevel::High);
    assert_eq!(result.changes.len(), 1);
}

// ---------------------------------------------------------------------------
// Per-function three-state classification
// ---------------------------------------------------------------------------

#[test]
fn change_classify_three_state_unchanged_is_absent() {
    let svc = service();
    let ctx = read_ctx();
    analyze(&svc, COMMIT_A);
    analyze(&svc, COMMIT_B);
    let result = classify(&svc, &ctx, COMMIT_A, COMMIT_B).expect("classification succeeds");
    let main_id =
        symbol_id(&svc, &ctx, COMMIT_B, "main").expect("`main` resolves in the head revision");
    let symbols = changed_symbols(&result);
    assert!(
        !symbols.contains(&main_id),
        "the unchanged `main` is not classified as changed"
    );
}

#[test]
fn change_classify_three_state_signature_and_body_are_present() {
    let svc = service();
    let ctx = read_ctx();
    analyze(&svc, COMMIT_A);
    analyze(&svc, COMMIT_B);
    let result = classify(&svc, &ctx, COMMIT_A, COMMIT_B).expect("classification succeeds");
    let symbols = changed_symbols(&result);
    let add_id =
        symbol_id(&svc, &ctx, COMMIT_B, "add").expect("`add` resolves in the head revision");
    let same_id =
        symbol_id(&svc, &ctx, COMMIT_B, "same").expect("`same` resolves in the head revision");
    let new_id =
        symbol_id(&svc, &ctx, COMMIT_B, "new_fn").expect("`new_fn` resolves in the head revision");
    assert!(
        symbols.contains(&add_id),
        "signature-changed `add` is reported"
    );
    assert!(
        symbols.contains(&same_id),
        "body-changed `same` is reported"
    );
    assert!(symbols.contains(&new_id), "added `new_fn` is reported");
}

#[test]
fn change_classify_three_state_removed_symbol_is_present() {
    let svc = service();
    let ctx = read_ctx();
    analyze(&svc, COMMIT_A);
    analyze(&svc, COMMIT_B);
    let result = classify(&svc, &ctx, COMMIT_A, COMMIT_B).expect("classification succeeds");
    let kept_id =
        symbol_id(&svc, &ctx, COMMIT_A, "kept").expect("`kept` resolves in the base revision");
    let symbols = changed_symbols(&result);
    assert!(
        symbols.contains(&kept_id),
        "removed `kept` is reported (from the base id)"
    );
}

// ---------------------------------------------------------------------------
// Only a signature change drives risk
// ---------------------------------------------------------------------------

#[test]
fn change_classify_body_only_change_is_low_risk() {
    let svc = service();
    let ctx = read_ctx();
    analyze(&svc, COMMIT_C);
    analyze(&svc, COMMIT_D);
    let result = classify(&svc, &ctx, COMMIT_C, COMMIT_D).expect("classification succeeds");
    let symbols = changed_symbols(&result);
    let f_id = symbol_id(&svc, &ctx, COMMIT_D, "f").expect("`f` resolves in the head revision");
    assert!(symbols.contains(&f_id), "body-changed `f` is reported");
    // No signature change: `main` calls `f`, but risk is driven only by
    // signatures, so a body-only change caps at `Low`.
    assert_eq!(result.risk_level, RiskLevel::Low);
}

#[test]
fn change_classify_signature_change_drives_high_risk() {
    let svc = service();
    let ctx = read_ctx();
    analyze(&svc, COMMIT_A);
    analyze(&svc, COMMIT_B);
    let result = classify(&svc, &ctx, COMMIT_A, COMMIT_B).expect("classification succeeds");
    // `add`'s signature changed and `main` calls it (a real `Calls` edge),
    // so the change escalates to `High`.
    assert_eq!(result.risk_level, RiskLevel::High);
}

#[test]
fn change_classify_no_change_is_none_risk() {
    let svc = service();
    let ctx = read_ctx();
    analyze(&svc, COMMIT_E);
    analyze(&svc, COMMIT_F);
    let result = classify(&svc, &ctx, COMMIT_E, COMMIT_F).expect("classification succeeds");
    assert!(
        result.changes.is_empty(),
        "identical revisions produce no changes"
    );
    assert_eq!(result.risk_level, RiskLevel::None);
}

// ---------------------------------------------------------------------------
// Negative paths (contract §41.4 sub-cases)
// ---------------------------------------------------------------------------

#[test]
fn change_classify_unknown_head_revision_is_not_found() {
    let svc = service();
    let ctx = read_ctx();
    analyze(&svc, COMMIT_A);
    let error = classify(
        &svc,
        &ctx,
        COMMIT_A,
        "zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz",
    )
    .expect_err("an unindexed head revision is not found");
    assert!(matches!(error, CodeError::NotFound { .. }));
}

#[test]
fn change_classify_requires_the_read_scope() {
    let svc = service();
    analyze(&svc, COMMIT_A);
    analyze(&svc, COMMIT_B);
    let error = classify(&svc, &base_ctx("tenant-1", &[]), COMMIT_A, COMMIT_B)
        .expect_err("missing scope is forbidden");
    assert!(matches!(error, CodeError::Forbidden { .. }));
}

// ---------------------------------------------------------------------------
// Marker-update idempotency (deterministic classification)
// ---------------------------------------------------------------------------

#[test]
fn change_classify_marker_update_is_idempotent() {
    let svc = service();
    let ctx = read_ctx();
    analyze(&svc, COMMIT_A);
    analyze(&svc, COMMIT_B);
    // The classification is a pure read: re-running it on the same revisions
    // yields a byte-identical report, which is what makes the CI marker
    // comment update idempotent (the content — and so the marker — is stable
    // across re-runs).
    let first = classify(&svc, &ctx, COMMIT_A, COMMIT_B).expect("first run succeeds");
    let second = classify(&svc, &ctx, COMMIT_A, COMMIT_B).expect("second run succeeds");
    assert_eq!(first, second, "re-classification is deterministic");
}
