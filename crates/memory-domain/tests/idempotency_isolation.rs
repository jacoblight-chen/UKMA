//! RM-B1: the domain's replay ledger is ONE map shared by every operation,
//! and it is keyed by `RequestContext::idempotency_key`.
//!
//! The tenant/project prefix is applied once, at the gateway projection
//! (`ukma_mcp::context::OpContext::to_request_context` → the same string as
//! `scoped_idempotency_key`, `tenant ␟ project ␟ key`). These tests pin the
//! domain half of that contract: a key that carries the scope prefix never
//! replays or conflicts with another scope's entry, while a same-scope replay
//! still returns the original receipt.
//!
//! - positive: same scope + same key + same input → replay of the receipt;
//! - negative: two tenants with the SAME raw key are two independent entries;
//! - authorization: a refused call (missing scope) never touches the ledger;
//! - version: a different key in the same scope is a separate entry;
//! - failure: same scope + same key + a different fingerprint → conflict.

use memory_domain::domain::{
    ChangeReceipt, EpisodeInput, EpisodeOutcome, EpisodeType, Evidence, StoreEpisode,
};
use memory_domain::service::MemoryService;
use memory_domain::MemoryError;
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

const TENANT_A: &str = "tenant-a";
const TENANT_B: &str = "tenant-b";
const PROJECT: &str = "project-b";
const SESSION: &str = "session-x";
const AGENT: &str = "agent-x";

/// The scoped key shape the gateway projection produces:
/// `tenant ␟ project ␟ raw key` (U+001F separator).
fn scoped(tenant: &str, raw: &str) -> String {
    format!("{tenant}\u{1f}{PROJECT}\u{1f}{raw}")
}

fn context(tenant: &str, scopes: &[&str], key: Option<String>) -> RequestContext {
    RequestContext {
        request_id: "req-1".into(),
        trace_id: "trace-1".into(),
        scope: ScopeRef {
            tenant_id: tenant.into(),
            project_id: PROJECT.into(),
            repo_id: None,
            workspace_id: None,
            agent_id: Some(AGENT.into()),
            session_id: Some(SESSION.into()),
        },
        principal_id: "tester".into(),
        scopes: scopes.iter().map(|scope| (*scope).to_string()).collect(),
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: key,
        expected_etag: None,
        delegation_token: None,
    }
}

fn writer(tenant: &str, key: &str) -> RequestContext {
    context(
        tenant,
        &["memory:read", "memory:write"],
        Some(scoped(tenant, key)),
    )
}

fn store_episode(
    service: &MemoryService,
    ctx: &RequestContext,
    summary: &str,
) -> Result<ChangeReceipt, MemoryError> {
    service.store_episode(
        ctx,
        &StoreEpisode {
            input: EpisodeInput {
                session_id: SESSION.into(),
                agent_id: AGENT.into(),
                agent_depth: 0,
                episode_type: EpisodeType::ConversationTurn,
                summary: summary.into(),
                full_text_ref: None,
                key_facts: vec!["the sky is blue".into()],
                outcome: EpisodeOutcome::Success,
                source_refs: vec!["artifact:sha256:aa".into()],
                importance_score: 0.6,
                language: "en".into(),
                evidence: vec![Evidence {
                    evidence_id: "e1".into(),
                    source_ref: "artifact:sha256:aa".into(),
                    confidence: 0.9,
                    source_group: "doc-a".into(),
                }],
            },
        },
    )
}

/// Positive: the same scope, key and input replays the original receipt.
#[test]
fn a_same_scope_replay_returns_the_original_receipt() {
    let service = MemoryService::new();
    let ctx = writer(TENANT_A, "k1");
    let first = store_episode(&service, &ctx, "the parser shipped").expect("first store");
    assert!(first.changed);
    let replay = store_episode(&service, &ctx, "the parser shipped").expect("replay");
    assert!(!replay.changed, "a replay is not a second write");
    assert_eq!(replay.resource_id, first.resource_id);
    assert_eq!(replay.etag, first.etag);
}

/// Negative: two tenants that both pick `k1` get two independent entries —
/// the second tenant neither replays the first tenant's receipt nor sees its
/// resource id.
#[test]
fn two_tenants_picking_the_same_key_never_share_a_receipt() {
    let service = MemoryService::new();
    let a = writer(TENANT_A, "k1");
    let b = writer(TENANT_B, "k1");
    let first = store_episode(&service, &a, "tenant a's note").expect("a store");
    let second = store_episode(&service, &b, "tenant b's note").expect("b store");
    assert!(
        second.changed,
        "tenant-b's write must not be answered with tenant-a's receipt"
    );
    assert_ne!(
        second.resource_id, first.resource_id,
        "the two scopes own different records"
    );
    // And tenant-b's key did not overwrite tenant-a's entry: a replay of
    // tenant-a still answers with tenant-a's receipt.
    let replay = store_episode(&service, &a, "tenant a's note").expect("a replay");
    assert_eq!(replay.resource_id, first.resource_id);
    assert_eq!(replay.etag, first.etag);
}

/// Failure: same scope, same key, different arguments → IDEMPOTENCY_CONFLICT.
#[test]
fn a_same_key_different_payload_is_a_conflict() {
    let service = MemoryService::new();
    let ctx = writer(TENANT_A, "k1");
    store_episode(&service, &ctx, "the parser shipped").expect("first store");
    let error = store_episode(&service, &ctx, "something else entirely").expect_err("conflict");
    assert_eq!(error.code(), "IDEMPOTENCY_CONFLICT");
}

/// Version: another key in the same scope is a separate entry (not a replay,
/// not a conflict).
#[test]
fn a_different_key_in_the_same_scope_is_a_new_write() {
    let service = MemoryService::new();
    let first = store_episode(&service, &writer(TENANT_A, "k1"), "note one").expect("first");
    let second = store_episode(&service, &writer(TENANT_A, "k2"), "note two").expect("second");
    assert!(second.changed);
    assert_ne!(first.resource_id, second.resource_id);
}

/// Authorization: a refused call (missing `memory:write`) is rejected before
/// the ledger is consulted — and it writes nothing, so a later authorized call
/// with the same key and different arguments is not a conflict.
#[test]
fn an_unauthorized_call_never_writes_the_ledger() {
    let service = MemoryService::new();
    let refused = context(TENANT_A, &["memory:read"], Some(scoped(TENANT_A, "k1")));
    let error = store_episode(&service, &refused, "first attempt").expect_err("forbidden");
    assert_eq!(error.code(), "FORBIDDEN");
    let allowed = store_episode(
        &service,
        &writer(TENANT_A, "k1"),
        "a different payload after the refusal",
    )
    .expect("the ledger held nothing for k1");
    assert!(allowed.changed);
}
