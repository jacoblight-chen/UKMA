//! W-2.9 remember (W-2.9, ADR-INT-014): `memory.remember` is a create
//! (`state_machine: create`, scope `memory:write`, `idempotency: required`,
//! `concurrency: not_applicable`) that stores a memory. The same
//! `(scope, kind, content)` maps to exactly one record (dedup — the ref is
//! stable across re-recording; the internal version is bumped, though it is
//! not exposed on the wire, which returns only `memory_ref` + `kind`). A
//! replay (same idempotency key plus the same `(scope, kind, content)`)
//! returns the original result; a same-key different-content is
//! `IDEMPOTENCY_CONFLICT`. A caller without `memory:write` is `FORBIDDEN`.

use memory_domain::domain::{MemoryError, Remember, RememberKind};
use memory_domain::service::MemoryService;
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

fn context(scopes: &[&str], key: Option<&str>) -> RequestContext {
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
        expected_etag: None,
        delegation_token: None,
    }
}

/// A context that may store memories (`memory:write`).
fn write_ctx(key: Option<&str>) -> RequestContext {
    context(&["memory:write"], key)
}

/// Store a memory and return the result.
fn remember(
    service: &MemoryService,
    ctx: &RequestContext,
    content: &str,
    kind: RememberKind,
) -> memory_domain::domain::RememberResult {
    service
        .remember(
            ctx,
            &Remember {
                content: content.to_string(),
                kind,
                confidence: None,
                scope: None,
            },
        )
        .expect("remember")
}

/// A fresh `remember` stores a new memory (a non-empty ref, the kind echoed).
#[test]
fn a_fresh_remember_stores_a_new_ref() {
    let service = MemoryService::new();
    let result = remember(
        &service,
        &write_ctx(None),
        "the sky is blue",
        RememberKind::Semantic,
    );
    assert!(!result.memory_ref.is_empty(), "a stored memory has a ref");
    assert_eq!(result.kind, RememberKind::Semantic);
}

/// Dedup: the same `(scope, kind, content)` re-recorded maps to the same
/// record (a stable ref; the internal version is bumped, not the ref).
#[test]
fn a_remember_dedups_the_same_content() {
    let service = MemoryService::new();
    let first = remember(
        &service,
        &write_ctx(None),
        "the sky is blue",
        RememberKind::Semantic,
    );
    let second = remember(
        &service,
        &write_ctx(None),
        "the sky is blue",
        RememberKind::Semantic,
    );
    assert_eq!(
        first.memory_ref, second.memory_ref,
        "the same (scope, kind, content) is one record (dedup)"
    );
}

/// A different content is a different record.
#[test]
fn a_different_content_gets_a_different_ref() {
    let service = MemoryService::new();
    let a = remember(
        &service,
        &write_ctx(None),
        "the sky is blue",
        RememberKind::Semantic,
    );
    let b = remember(
        &service,
        &write_ctx(None),
        "the grass is green",
        RememberKind::Semantic,
    );
    assert_ne!(
        a.memory_ref, b.memory_ref,
        "different content is a different record"
    );
}

/// The same content of a different kind is a different record.
#[test]
fn a_different_kind_gets_a_different_ref() {
    let service = MemoryService::new();
    let a = remember(
        &service,
        &write_ctx(None),
        "the sky is blue",
        RememberKind::Semantic,
    );
    let b = remember(
        &service,
        &write_ctx(None),
        "the sky is blue",
        RememberKind::Episodic,
    );
    assert_ne!(
        a.memory_ref, b.memory_ref,
        "the same content of a different kind is a different record"
    );
}

/// A replay — same idempotency key plus the same `(scope, kind, content)` —
/// returns the original ref (no new record).
#[test]
fn a_replay_with_the_same_key_and_content_reuses_the_ref() {
    let service = MemoryService::new();
    let first = remember(
        &service,
        &write_ctx(Some("key-1")),
        "the sky is blue",
        RememberKind::Semantic,
    );
    let replay = remember(
        &service,
        &write_ctx(Some("key-1")),
        "the sky is blue",
        RememberKind::Semantic,
    );
    assert_eq!(
        first.memory_ref, replay.memory_ref,
        "a replay returns the original record"
    );
}

/// A same-key different-content is an `IDEMPOTENCY_CONFLICT`.
#[test]
fn a_same_key_different_content_is_a_conflict() {
    let service = MemoryService::new();
    remember(
        &service,
        &write_ctx(Some("key-1")),
        "the sky is blue",
        RememberKind::Semantic,
    );
    let err = service
        .remember(
            &write_ctx(Some("key-1")),
            &Remember {
                content: "the grass is green".to_string(),
                kind: RememberKind::Semantic,
                confidence: None,
                scope: None,
            },
        )
        .expect_err("must refuse");
    assert!(
        matches!(err, MemoryError::IdempotencyConflict { .. }),
        "expected IdempotencyConflict, got {err:?}"
    );
}

/// A caller without `memory:write` is refused (`FORBIDDEN`).
#[test]
fn a_missing_write_scope_is_forbidden() {
    let service = MemoryService::new();
    let err = service
        .remember(
            &context(&["memory:read"], None),
            &Remember {
                content: "the sky is blue".to_string(),
                kind: RememberKind::Semantic,
                confidence: None,
                scope: None,
            },
        )
        .expect_err("must refuse");
    assert!(
        matches!(err, MemoryError::Forbidden { .. }),
        "expected Forbidden, got {err:?}"
    );
}
