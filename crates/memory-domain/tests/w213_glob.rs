//! W-2.13 (ADR-INT-002): `namespace.glob` golden tests.
//!
//! A read-only glob over the namespace path tree (scope `namespace:read`,
//! storage `MetadataStore`). The candidate set is every namespace node in
//! the caller's own scope; `root` restricts it to nodes under that root.
//! The result is the matching canonical paths, sorted. An empty `pattern`
//! is `INVALID_ARGUMENT`; a non-matching pattern is an empty result.

use memory_domain::domain::{MemoryError, NamespaceGlob, NamespaceMkdir, NamespaceRef};
use memory_domain::service::MemoryService;
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

/// A context that may write namespaces (to create test nodes) and read them
/// (to glob).
fn rw_ctx() -> RequestContext {
    RequestContext {
        request_id: "req-w213".into(),
        trace_id: "tr-w213".into(),
        scope: ScopeRef {
            tenant_id: "t1".into(),
            project_id: "p1".into(),
            repo_id: None,
            workspace_id: None,
            agent_id: Some("a1".into()),
            session_id: None,
        },
        principal_id: "user".into(),
        scopes: vec!["namespace:write".into(), "namespace:read".into()],
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    }
}

/// Create a directory (collection) node.
fn mkdir(service: &MemoryService, ctx: &RequestContext, path: &str, domain: &str, entity: &str) {
    let req = NamespaceMkdir {
        resource: NamespaceRef {
            path: path.to_string(),
            domain: domain.to_string(),
            entity_id: entity.to_string(),
        },
        expected_etag: None,
    };
    service.namespace_mkdir(ctx, &req).expect("mkdir succeeds");
}

/// Seed the four canonical test nodes (three `memory`, one `rule`).
fn seed(service: &MemoryService, ctx: &RequestContext) {
    mkdir(service, ctx, "ukma://t1/p1/memory/facts/f1", "memory", "f1");
    mkdir(service, ctx, "ukma://t1/p1/memory/facts/f2", "memory", "f2");
    mkdir(
        service,
        ctx,
        "ukma://t1/p1/memory/blocks/b1",
        "memory",
        "b1",
    );
    mkdir(service, ctx, "ukma://t1/p1/rule/rules/r1", "rule", "r1");
}

#[test]
fn glob_matches_paths_by_pattern() {
    let service = MemoryService::new();
    let ctx = rw_ctx();
    seed(&service, &ctx);
    let res = service
        .namespace_glob(
            &ctx,
            &NamespaceGlob {
                pattern: "ukma://t1/p1/memory/**".into(),
                root: None,
            },
        )
        .unwrap();
    assert_eq!(res.count, 3);
    assert_eq!(
        res.matches,
        vec![
            "ukma://t1/p1/memory/blocks/b1",
            "ukma://t1/p1/memory/facts/f1",
            "ukma://t1/p1/memory/facts/f2",
        ]
    );
}

#[test]
fn glob_root_restricts_candidates() {
    let service = MemoryService::new();
    let ctx = rw_ctx();
    seed(&service, &ctx);
    // `*` matches every path; `root` narrows it to the `rule` subtree.
    let res = service
        .namespace_glob(
            &ctx,
            &NamespaceGlob {
                pattern: "*".into(),
                root: Some("ukma://t1/p1/rule".into()),
            },
        )
        .unwrap();
    assert_eq!(res.count, 1);
    assert_eq!(res.matches, vec!["ukma://t1/p1/rule/rules/r1"]);
}

#[test]
fn glob_question_mark_matches_single_char() {
    let service = MemoryService::new();
    let ctx = rw_ctx();
    seed(&service, &ctx);
    let res = service
        .namespace_glob(
            &ctx,
            &NamespaceGlob {
                pattern: "ukma://t1/p1/memory/facts/f?".into(),
                root: None,
            },
        )
        .unwrap();
    assert_eq!(res.count, 2);
    assert_eq!(
        res.matches,
        vec![
            "ukma://t1/p1/memory/facts/f1",
            "ukma://t1/p1/memory/facts/f2"
        ]
    );
}

#[test]
fn glob_empty_pattern_is_invalid_argument() {
    let service = MemoryService::new();
    let ctx = rw_ctx();
    let err = service
        .namespace_glob(
            &ctx,
            &NamespaceGlob {
                pattern: "   ".into(),
                root: None,
            },
        )
        .unwrap_err();
    match err {
        MemoryError::InvalidArgument { field, .. } => assert_eq!(field, "pattern"),
        other => panic!("expected InvalidArgument, got {other:?}"),
    }
}

#[test]
fn glob_non_matching_pattern_is_empty_not_error() {
    let service = MemoryService::new();
    let ctx = rw_ctx();
    seed(&service, &ctx);
    let res = service
        .namespace_glob(
            &ctx,
            &NamespaceGlob {
                pattern: "ukma://t1/p1/doesnotexist/**".into(),
                root: None,
            },
        )
        .unwrap();
    assert_eq!(res.count, 0);
    assert!(res.matches.is_empty());
}

#[test]
fn glob_missing_read_scope_forbidden() {
    let service = MemoryService::new();
    let mut ctx = rw_ctx();
    ctx.scopes = vec!["namespace:write".into()];
    let err = service
        .namespace_glob(
            &ctx,
            &NamespaceGlob {
                pattern: "*".into(),
                root: None,
            },
        )
        .unwrap_err();
    assert!(
        matches!(err, MemoryError::Forbidden { .. }),
        "expected Forbidden, got {err:?}"
    );
}
