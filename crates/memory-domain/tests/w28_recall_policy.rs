//! W-2.8 recall policy (U10, ADR-INT-014): `memory.recall_policy_set` is a
//! write (`state_machine: update`, scope `memory:manage`,
//! `concurrency: expected_etag`, `idempotency: required`) that sets the
//! recall policy — `exact_identity` (deterministic; no fallback by default)
//! or `relevance` — and returns the mode plus a monotonic version. A
//! present `expected_etag` that does not match the current policy's etag
//! is a lost-update guard (ETAG_MISMATCH); a replay (same idempotency key
//! plus the same `(mode, fallback_allowed)`) returns the original version
//! without re-incrementing. This op's closed error set names no
//! `IDEMPOTENCY_CONFLICT`, so a same-key different-fingerprint request is
//! a fresh set (the CAS still guards the write).

use memory_domain::domain::{MemoryError, RecallMode, RecallPolicySet, RecallPolicySetResult};
use memory_domain::service::MemoryService;
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

fn context(scopes: &[&str], key: Option<&str>, etag: Option<&str>) -> RequestContext {
    RequestContext {
        request_id: "req-1".into(),
        trace_id: "trace-1".into(),
        scope: ScopeRef {
            tenant_id: "tenant-a".into(),
            project_id: "project-b".into(),
            repo_id: None,
            workspace_id: Some("task-1".into()),
            agent_id: Some("agent-main".into()),
            session_id: Some("s1".into()),
        },
        principal_id: "principal".into(),
        scopes: scopes.iter().map(|s| (*s).to_string()).collect(),
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: key.map(|k| k.to_string()),
        expected_etag: etag.map(|e| e.to_string()),
        delegation_token: None,
    }
}

/// A context that may set the recall policy (`memory:manage`).
fn set_ctx(key: Option<&str>, etag: Option<&str>) -> RequestContext {
    context(&["memory:manage"], key, etag)
}

/// Set the recall policy and return the result.
fn set(
    service: &MemoryService,
    ctx: &RequestContext,
    mode: RecallMode,
    fallback: Option<bool>,
) -> RecallPolicySetResult {
    service
        .recall_policy_set(
            ctx,
            &RecallPolicySet {
                mode,
                fallback_allowed: fallback,
            },
        )
        .expect("set")
}

/// A fresh set increments the version (0 → 1 → 2).
#[test]
fn a_fresh_set_increments_the_version() {
    let service = MemoryService::new();
    let first = set(&service, &set_ctx(None, None), RecallMode::Relevance, None);
    assert_eq!(first.version, 1, "the first set is version 1");
    assert_eq!(first.mode, RecallMode::Relevance);
    let second = set(
        &service,
        &set_ctx(None, None),
        RecallMode::Relevance,
        Some(true),
    );
    assert_eq!(second.version, 2, "a second set bumps to version 2");
}

/// A replay — same idempotency key plus the same `(mode, fallback)` —
/// returns the original version without re-incrementing.
#[test]
fn a_replay_with_the_same_key_and_args_reuses_the_version() {
    let service = MemoryService::new();
    let first = set(
        &service,
        &set_ctx(Some("key-1"), None),
        RecallMode::Relevance,
        None,
    );
    assert_eq!(first.version, 1);
    // Same key + same (mode, fallback) -> replay, no re-increment.
    let replay = set(
        &service,
        &set_ctx(Some("key-1"), None),
        RecallMode::Relevance,
        None,
    );
    assert_eq!(replay.version, 1, "a replay returns the original version");
    assert_eq!(replay.mode, RecallMode::Relevance);
}

/// Same idempotency key but a different `(mode, fallback)` is a different
/// fingerprint -> a fresh set (this op has no `IDEMPOTENCY_CONFLICT` in its
/// closed error set, so it is not a refusal).
#[test]
fn a_different_arg_with_the_same_key_is_a_fresh_set() {
    let service = MemoryService::new();
    let first = set(
        &service,
        &set_ctx(Some("key-1"), None),
        RecallMode::Relevance,
        None,
    );
    assert_eq!(first.version, 1);
    // Same key, different mode -> a fresh set.
    let second = set(
        &service,
        &set_ctx(Some("key-1"), None),
        RecallMode::ExactIdentity,
        None,
    );
    assert_eq!(
        second.version, 2,
        "a different (mode, fallback) is a fresh set"
    );
}

/// A present `expected_etag` that does not match the current policy's etag
/// is a lost-update guard (ETAG_MISMATCH).
#[test]
fn a_stale_expected_etag_is_refused() {
    let service = MemoryService::new();
    // The first set mints etag "recall-policy-v1".
    set(&service, &set_ctx(None, None), RecallMode::Relevance, None);
    // A stale `expected_etag` (not "recall-policy-v1") is refused.
    let err = service
        .recall_policy_set(
            &set_ctx(None, Some("recall-policy-v0")),
            &RecallPolicySet {
                mode: RecallMode::Relevance,
                fallback_allowed: None,
            },
        )
        .expect_err("must refuse");
    assert!(
        matches!(err, MemoryError::EtagMismatch { .. }),
        "expected EtagMismatch, got {err:?}"
    );
}

/// A `expected_etag` matching the current policy's etag passes the CAS.
#[test]
fn a_matching_expected_etag_passes() {
    let service = MemoryService::new();
    let first = set(&service, &set_ctx(None, None), RecallMode::Relevance, None);
    assert_eq!(first.version, 1);
    // The current etag is "recall-policy-v1"; a matching `expected_etag`
    // passes and the set applies.
    let second = set(
        &service,
        &set_ctx(None, Some("recall-policy-v1")),
        RecallMode::ExactIdentity,
        None,
    );
    assert_eq!(second.version, 2, "a CAS-matching set applies");
}

/// A caller without `memory:manage` is refused (`FORBIDDEN`).
#[test]
fn a_missing_manage_scope_is_forbidden() {
    let service = MemoryService::new();
    let err = service
        .recall_policy_set(
            &context(&["memory:read"], None, None),
            &RecallPolicySet {
                mode: RecallMode::Relevance,
                fallback_allowed: None,
            },
        )
        .expect_err("must refuse");
    assert!(
        matches!(err, MemoryError::Forbidden { .. }),
        "expected Forbidden, got {err:?}"
    );
}
