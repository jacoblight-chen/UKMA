//! On-demand revision materialization: a fresh service over a registered
//! source snapshot answers reads (and registers the revision) without a
//! separate `code.analyze_repository` call — the cross-invocation shape
//! of the `--index-cwd` CLI flow. The revision index and the job
//! registry are per-process, so a second invocation of the tool (a
//! second GitHub Action step) cannot inherit the first invocation's
//! analysis; the indexed tree is the only record it can rebuild from.
//! A source port without the snapshot (the default gateway) keeps the
//! original NOT_FOUND behaviour.

#![cfg(feature = "parser-rust")]

use std::sync::Arc;

use code_intelligence::domain::{InvalidateCodeRevision, PageRequest, SourceFile, SymbolQuery};
use code_intelligence::parsers::rust::RustParser;
use code_intelligence::service::{
    CodeIntelligenceService, InMemorySources, SCOPE_INDEX, SCOPE_INDEX_ADMIN, SCOPE_READ,
};
use code_intelligence::CodeError;
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

const SHA: &str = "09c36ad32052016c6fcc6376e89655b55b02427a";
const UNREGISTERED_SHA: &str = "1111111111111111111111111111111111111111";

const LIB_RS: &str = "\
mod core {
    pub fn add(a: i32, b: i32) -> i32 {
        a + b
    }
}

fn main() {
    let _ = core::add(1, 2);
}
";

fn ctx_with(scopes: &[&str], tenant: &str) -> RequestContext {
    RequestContext {
        request_id: "req-1".to_string(),
        trace_id: "trace-1".to_string(),
        scope: ScopeRef {
            tenant_id: tenant.to_string(),
            project_id: "project-1".to_string(),
            repo_id: None,
            workspace_id: None,
            agent_id: None,
            session_id: None,
        },
        principal_id: "agent-1".to_string(),
        scopes: scopes.iter().map(|scope| scope.to_string()).collect(),
        deadline_at: None,
        consistency: Consistency::Eventual,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    }
}

fn ctx() -> RequestContext {
    ctx_with(&[SCOPE_READ, SCOPE_INDEX, SCOPE_INDEX_ADMIN], "tenant-1")
}

fn service(sources: InMemorySources) -> CodeIntelligenceService {
    CodeIntelligenceService::new(Arc::new(RustParser::new()), Arc::new(sources))
}

fn sources() -> InMemorySources {
    InMemorySources::new()
        .with_commit(SHA, vec![SourceFile::new("src/lib.rs", LIB_RS)])
        .with_alias("@cwd", SHA)
}

fn query(repository_id: &str, revision: &str) -> SymbolQuery {
    SymbolQuery {
        repository_id: repository_id.to_string(),
        revision: revision.to_string(),
        query: "add".to_string(),
        kinds: Vec::new(),
        page: PageRequest::default(),
        path_glob: None,
        language: None,
    }
}

// -- positive -----------------------------------------------------------------

#[test]
fn a_fresh_service_answers_a_read_for_any_repository_id() {
    let svc = service(sources());
    let ctx = ctx();

    // The alias form resolves through the service layer and the
    // revision materializes on demand.
    let page = svc
        .find_symbols(&ctx, &query("pr-checkout", "@cwd"))
        .unwrap();
    assert!(
        page.items.iter().any(|symbol| symbol.name == "add"),
        "the symbol is found through the alias"
    );

    // A second, differently-named repository over the same commit
    // materializes its own index (the source port keys snapshots by
    // commit sha only), so the repository id the caller binds the
    // revision to is free-form.
    let page = svc.find_symbols(&ctx, &query("another-repo", SHA)).unwrap();
    assert!(
        page.items.iter().any(|symbol| symbol.name == "add"),
        "the symbol is found under the second repository id"
    );
}

// -- negative -----------------------------------------------------------------

#[test]
fn a_revision_the_sources_do_not_carry_stays_not_found() {
    let svc = service(sources());
    let ctx = ctx();
    let error = svc
        .find_symbols(&ctx, &query("pr-checkout", UNREGISTERED_SHA))
        .unwrap_err();
    assert!(
        matches!(error, CodeError::NotFound { .. }),
        "no source snapshot, no materialization: {error}"
    );

    // The default gateway (no snapshots at all) is unchanged.
    let bare = service(InMemorySources::new());
    let error = bare
        .find_symbols(&ctx, &query("pr-checkout", SHA))
        .unwrap_err();
    assert!(
        matches!(error, CodeError::NotFound { .. }),
        "the bare gateway keeps its NOT_FOUND behaviour: {error}"
    );
}

// -- authorization ------------------------------------------------------------

#[test]
fn a_read_without_the_scope_is_forbidden_before_any_materialization() {
    let svc = service(sources());
    let unscoped = ctx_with(&[], "tenant-1");
    let error = svc
        .find_symbols(&unscoped, &query("pr-checkout", "@cwd"))
        .unwrap_err();
    assert!(
        matches!(error, CodeError::Forbidden { .. }),
        "the scope check precedes the lookup: {error}"
    );

    // The denied call did not materialize (and did not corrupt the
    // service): the authorized read that follows succeeds, parsing the
    // revision exactly once on the way.
    let ctx = ctx();
    let page = svc
        .find_symbols(&ctx, &query("pr-checkout", "@cwd"))
        .unwrap();
    assert!(
        page.items.iter().any(|symbol| symbol.name == "add"),
        "the authorized read succeeds after the denied one"
    );
}

// -- version ------------------------------------------------------------------

#[test]
fn a_materialized_revision_carries_a_generation_and_honours_the_stale_gate() {
    let svc = service(sources());
    let context = ctx();

    // Materialize.
    svc.find_symbols(&context, &query("repo-1", SHA)).unwrap();

    // A required generation that does not match the materialized index's
    // is rejected as stale: the index carries its own generation.
    let mut stale_ctx = ctx();
    stale_ctx.required_generation = Some("gen-bogus".to_string());
    let error = svc
        .find_symbols(&stale_ctx, &query("repo-1", SHA))
        .unwrap_err();
    assert!(
        matches!(error, CodeError::IndexStale { .. }),
        "the stale gate applies to materialized revisions: {error}"
    );

    // Invalidation works on the materialized revision (it is registered,
    // with the manifest etag the build path records).
    let receipt = svc
        .invalidate_revision(
            &context,
            &InvalidateCodeRevision {
                repository_id: "repo-1".to_string(),
                revision: SHA.to_string(),
                reason: "test".to_string(),
                expected_etag: format!("\"etag-{SHA}-1\""),
            },
        )
        .unwrap();
    assert!(
        receipt.changed,
        "the revision was fresh before invalidation"
    );
    let error = svc
        .find_symbols(&context, &query("repo-1", SHA))
        .unwrap_err();
    assert!(
        matches!(error, CodeError::IndexStale { .. }),
        "an invalidated revision is stale: {error}"
    );
}

// -- failure ------------------------------------------------------------------

#[test]
fn a_revision_without_ported_sources_registers_nothing() {
    let svc = service(
        InMemorySources::new()
            .with_commit(SHA, vec![SourceFile::new("notes.txt", "not source code")])
            .with_alias("@cwd", SHA),
    );
    let ctx = ctx();
    let error = svc
        .find_symbols(&ctx, &query("repo-1", "@cwd"))
        .unwrap_err();
    assert!(
        matches!(error, CodeError::NotFound { .. }),
        "no ported grammar means the revision stays unregistered: {error}"
    );
    // Nothing half-registered: the admin path (which sees only
    // registered revisions) cannot find it either.
    let error = svc
        .invalidate_revision(
            &ctx,
            &InvalidateCodeRevision {
                repository_id: "repo-1".to_string(),
                revision: SHA.to_string(),
                reason: "test".to_string(),
                expected_etag: "bogus".to_string(),
            },
        )
        .unwrap_err();
    assert!(
        matches!(error, CodeError::NotFound { .. }),
        "no half-built index is registered: {error}"
    );
}
