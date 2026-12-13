//! W-2.10 session auto-commit policy (W-2.10, ADR-INT-014):
//! `memory.session_auto_commit_policy_set` is a write
//! (`state_machine: update`, scope `memory:session_manage`,
//! `concurrency: expected_etag`, `idempotency: required`). A fresh set
//! bumps the version, applies the policy and mints an etag. A replay
//! (same idempotency key plus the same `(enabled, trigger, min_turns)`)
//! returns the original version without re-incrementing. An
//! `expected_etag` that does not match the current etag is a lost-update
//! guard (ETAG_MISMATCH); a matching one is accepted. A caller without
//! `memory:session_manage` is `FORBIDDEN`.

use memory_domain::domain::{MemoryError, SessionAutoCommitPolicySet, SessionAutoCommitTrigger};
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

/// A context that may set the session auto-commit policy.
fn manage_ctx(key: Option<&str>, etag: Option<&str>) -> RequestContext {
    context(&["memory:session_manage"], key, etag)
}

/// Set the session auto-commit policy and return the result.
fn set(
    service: &MemoryService,
    ctx: &RequestContext,
    enabled: bool,
    trigger: SessionAutoCommitTrigger,
    min_turns: Option<i64>,
) -> memory_domain::domain::SessionAutoCommitPolicySetResult {
    service
        .session_auto_commit_policy_set(
            ctx,
            &SessionAutoCommitPolicySet {
                enabled,
                trigger,
                min_turns,
            },
        )
        .expect("session_auto_commit_policy_set")
}

/// A fresh `set` applies the policy (version 1; `enabled` + `trigger`
/// echoed back).
#[test]
fn a_fresh_set_applies_the_policy() {
    let service = MemoryService::new();
    let result = set(
        &service,
        &manage_ctx(None, None),
        true,
        SessionAutoCommitTrigger::TurnEnd,
        Some(3),
    );
    assert_eq!(result.version, 1, "a fresh set is version 1");
    assert!(result.enabled, "the policy is applied");
    assert_eq!(result.trigger, SessionAutoCommitTrigger::TurnEnd);
}

/// A replay — same idempotency key plus the same `(enabled, trigger,
/// min_turns)` — returns the original version without re-incrementing.
#[test]
fn a_replay_does_not_reincrement_the_version() {
    let service = MemoryService::new();
    let first = set(
        &service,
        &manage_ctx(Some("key-1"), None),
        true,
        SessionAutoCommitTrigger::SessionEnd,
        None,
    );
    let replay = set(
        &service,
        &manage_ctx(Some("key-1"), None),
        true,
        SessionAutoCommitTrigger::SessionEnd,
        None,
    );
    assert_eq!(
        first.version, replay.version,
        "a replay returns the original version"
    );
    assert_eq!(replay.version, 1, "a replay does not re-increment");
}

/// A second, different `set` (no idempotency key) increments the version.
#[test]
fn a_second_set_increments_the_version() {
    let service = MemoryService::new();
    let first = set(
        &service,
        &manage_ctx(None, None),
        false,
        SessionAutoCommitTrigger::Explicit,
        None,
    );
    let second = set(
        &service,
        &manage_ctx(None, None),
        true,
        SessionAutoCommitTrigger::SessionEnd,
        Some(5),
    );
    assert_eq!(first.version, 1);
    assert_eq!(second.version, 2, "a fresh set bumps the version");
}

/// A `expected_etag` that does not match the current etag is a lost-update
/// guard (ETAG_MISMATCH).
#[test]
fn a_stale_expected_etag_is_a_mismatch() {
    let service = MemoryService::new();
    set(
        &service,
        &manage_ctx(None, None),
        true,
        SessionAutoCommitTrigger::TurnEnd,
        None,
    );
    let err = service
        .session_auto_commit_policy_set(
            &manage_ctx(None, Some("stale-etag")),
            &SessionAutoCommitPolicySet {
                enabled: false,
                trigger: SessionAutoCommitTrigger::Explicit,
                min_turns: None,
            },
        )
        .expect_err("must refuse");
    assert!(
        matches!(err, MemoryError::EtagMismatch { .. }),
        "expected EtagMismatch, got {err:?}"
    );
}

/// A `expected_etag` that matches the current etag is accepted (no
/// ETAG_MISMATCH) and proceeds to the next version.
#[test]
fn a_matching_expected_etag_passes() {
    let service = MemoryService::new();
    set(
        &service,
        &manage_ctx(None, None),
        true,
        SessionAutoCommitTrigger::TurnEnd,
        None,
    );
    // The etag after version 1 is `session-auto-commit-policy-v1`.
    let second = set(
        &service,
        &manage_ctx(None, Some("session-auto-commit-policy-v1")),
        true,
        SessionAutoCommitTrigger::TurnEnd,
        None,
    );
    assert_eq!(
        second.version, 2,
        "a matching CAS proceeds to the next version"
    );
}

/// A caller without `memory:session_manage` is refused (FORBIDDEN).
#[test]
fn a_missing_session_manage_scope_is_forbidden() {
    let service = MemoryService::new();
    let err = service
        .session_auto_commit_policy_set(
            &context(&["memory:read"], None, None),
            &SessionAutoCommitPolicySet {
                enabled: true,
                trigger: SessionAutoCommitTrigger::TurnEnd,
                min_turns: None,
            },
        )
        .expect_err("must refuse");
    assert!(
        matches!(err, MemoryError::Forbidden { .. }),
        "expected Forbidden, got {err:?}"
    );
}
