//! W-2.11 fine-grained ACL (W-2.11, ADR-INT-002): `namespace.acl_get` /
//! `namespace.acl_set` are the per-namespace ACL (deny-by-default). A
//! `viking://` ref is `INVALID_ARGUMENT` (D4: `ukma://` only); an unknown
//! namespace is `NOT_FOUND` on a read. `acl_set` is a write (scope
//! `namespace:write`, `concurrency: expected_etag`, `idempotency:
//! required`): a stale `expected_etag` is `ETAG_MISMATCH`, a same-key
//! different-rules is `IDEMPOTENCY_CONFLICT`. The **effective** ACL is
//! `inherited ∪ direct` (inherited = the direct rules of the namespace's
//! ancestor path prefixes, root-first), `direct` under `restricted` — the
//! three states (direct/inherited/effective) are asserted via inheritance.

use memory_domain::domain::{AclGet, AclSet, MemoryError};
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

/// A context that may read a namespace ACL (`namespace:read`).
fn read_ctx() -> RequestContext {
    context(&["namespace:read"], None, None)
}

/// A context that may set a namespace ACL (`namespace:write`).
fn write_ctx(key: Option<&str>, etag: Option<&str>) -> RequestContext {
    context(&["namespace:write"], key, etag)
}

/// Set the direct rules of a namespace and return the result.
fn set(
    service: &MemoryService,
    ctx: &RequestContext,
    namespace_ref: &str,
    rules: &[&str],
) -> memory_domain::domain::AclSetResult {
    service
        .acl_set(
            ctx,
            &AclSet {
                namespace_ref: namespace_ref.to_string(),
                rules: rules.iter().map(|r| (*r).to_string()).collect(),
            },
        )
        .expect("acl_set")
}

/// Read a namespace's effective ACL rules.
fn get(service: &MemoryService, namespace_ref: &str) -> memory_domain::domain::AclGetResult {
    service
        .acl_get(
            &read_ctx(),
            &AclGet {
                namespace_ref: namespace_ref.to_string(),
            },
        )
        .expect("acl_get")
}

/// A `viking://` ref is `INVALID_ARGUMENT` on a read.
#[test]
fn a_viking_scheme_ref_is_an_invalid_argument_on_get() {
    let service = MemoryService::new();
    let err = service
        .acl_get(
            &read_ctx(),
            &AclGet {
                namespace_ref: "viking://memory/x".to_string(),
            },
        )
        .expect_err("must refuse");
    assert!(
        matches!(err, MemoryError::InvalidArgument { .. }),
        "expected InvalidArgument, got {err:?}"
    );
}

/// A `viking://` ref is `INVALID_ARGUMENT` on a write.
#[test]
fn a_viking_scheme_ref_is_an_invalid_argument_on_set() {
    let service = MemoryService::new();
    let err = service
        .acl_set(
            &write_ctx(None, None),
            &AclSet {
                namespace_ref: "viking://memory/x".to_string(),
                rules: vec!["a".to_string()],
            },
        )
        .expect_err("must refuse");
    assert!(
        matches!(err, MemoryError::InvalidArgument { .. }),
        "expected InvalidArgument, got {err:?}"
    );
}

/// An unknown namespace is `NOT_FOUND` on a read (deny-by-default).
#[test]
fn an_unknown_namespace_is_not_found_on_get() {
    let service = MemoryService::new();
    let err = service
        .acl_get(
            &read_ctx(),
            &AclGet {
                namespace_ref: "a".to_string(),
            },
        )
        .expect_err("must refuse");
    assert!(
        matches!(err, MemoryError::NotFound { .. }),
        "expected NotFound, got {err:?}"
    );
}

/// A `set` then `get` round trip: with no ancestors, the effective rules
/// are the direct rules (version 1; `rule_count` echoed).
#[test]
fn a_set_then_get_round_trip() {
    let service = MemoryService::new();
    let set_result = set(&service, &write_ctx(None, None), "a", &["a-rule"]);
    assert_eq!(set_result.version, 1, "a fresh set is version 1");
    assert_eq!(set_result.rule_count, 1, "rule_count is echoed");
    let get_result = get(&service, "a");
    assert_eq!(
        get_result.rules,
        vec!["a-rule".to_string()],
        "no ancestors: effective = direct"
    );
}

/// A child inherits its parent's rules: the effective ACL is
/// `inherited ∪ direct` (root-first), so the parent's rule precedes the
/// child's own rule.
#[test]
fn a_child_inherits_its_parent_rules() {
    let service = MemoryService::new();
    set(&service, &write_ctx(None, None), "a", &["parent-rule"]);
    set(&service, &write_ctx(None, None), "a/b", &["child-rule"]);
    let get_result = get(&service, "a/b");
    assert_eq!(
        get_result.rules,
        vec!["parent-rule".to_string(), "child-rule".to_string()],
        "effective = inherited (parent) ∪ direct (child), root-first"
    );
}

/// A same-key different-rules request is an `IDEMPOTENCY_CONFLICT`.
#[test]
fn a_same_key_different_rules_is_a_conflict() {
    let service = MemoryService::new();
    set(&service, &write_ctx(Some("key-1"), None), "a", &["a-rule"]);
    let err = service
        .acl_set(
            &write_ctx(Some("key-1"), None),
            &AclSet {
                namespace_ref: "a".to_string(),
                rules: vec!["b-rule".to_string()],
            },
        )
        .expect_err("must refuse");
    assert!(
        matches!(err, MemoryError::IdempotencyConflict { .. }),
        "expected IdempotencyConflict, got {err:?}"
    );
}

/// A stale `expected_etag` is `ETAG_MISMATCH`.
#[test]
fn a_stale_expected_etag_is_a_mismatch() {
    let service = MemoryService::new();
    set(&service, &write_ctx(None, None), "a", &["a-rule"]);
    let err = service
        .acl_set(
            &write_ctx(None, Some("stale-etag")),
            &AclSet {
                namespace_ref: "a".to_string(),
                rules: vec!["a-rule".to_string()],
            },
        )
        .expect_err("must refuse");
    assert!(
        matches!(err, MemoryError::EtagMismatch { .. }),
        "expected EtagMismatch, got {err:?}"
    );
}

/// A caller without `namespace:write` is refused (FORBIDDEN).
#[test]
fn a_missing_write_scope_is_forbidden() {
    let service = MemoryService::new();
    let err = service
        .acl_set(
            &context(&["namespace:read"], None, None),
            &AclSet {
                namespace_ref: "a".to_string(),
                rules: vec!["a-rule".to_string()],
            },
        )
        .expect_err("must refuse");
    assert!(
        matches!(err, MemoryError::Forbidden { .. }),
        "expected Forbidden, got {err:?}"
    );
}
