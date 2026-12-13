//! W-2.12 (ADR-INT-002): `namespace.render_path_vars` golden tests.
//!
//! A pure read that renders a path template with variables. `{name}`
//! placeholders are substituted from `vars` (absent ⇒ left as-is);
//! `{calendar:today}` is rendered server-side to the current date.

use std::collections::BTreeMap;
use std::sync::Arc;

use memory_domain::domain::{MemoryError, RenderPathVars};
use memory_domain::service::{FixedClock, MemoryService};
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

fn read_ctx(idem: &str) -> RequestContext {
    RequestContext {
        request_id: "req-w212".into(),
        trace_id: "tr-w212".into(),
        scope: ScopeRef {
            tenant_id: "t1".into(),
            project_id: "p1".into(),
            repo_id: None,
            workspace_id: None,
            agent_id: None,
            session_id: Some("s1".into()),
        },
        principal_id: "user".into(),
        scopes: vec!["namespace:read".into()],
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: Some(idem.into()),
        expected_etag: None,
        delegation_token: None,
    }
}

#[test]
fn simple_var_rendered() {
    let service = MemoryService::new();
    let req = RenderPathVars {
        template: "ukma://test/p/{entity}".into(),
        vars: BTreeMap::from([("entity".to_string(), "e1".to_string())]),
    };
    let res = service.render_path_vars(&read_ctx("k1"), &req).unwrap();
    assert_eq!(res.rendered, "ukma://test/p/e1");
}

#[test]
fn multiple_vars_rendered() {
    let service = MemoryService::new();
    let req = RenderPathVars {
        template: "ukma://{a}/{b}/{c}".into(),
        vars: BTreeMap::from([
            ("a".to_string(), "x".to_string()),
            ("b".to_string(), "y".to_string()),
            ("c".to_string(), "z".to_string()),
        ]),
    };
    let res = service.render_path_vars(&read_ctx("k2"), &req).unwrap();
    assert_eq!(res.rendered, "ukma://x/y/z");
}

#[test]
fn absent_var_is_named_refusal() {
    let service = MemoryService::new();
    let req = RenderPathVars {
        template: "ukma://test/{present}/{missing}".into(),
        vars: BTreeMap::from([("present".to_string(), "ok".to_string())]),
    };
    let err = service.render_path_vars(&read_ctx("k3"), &req).unwrap_err();
    match &err {
        MemoryError::InvalidArgument { field, reason } => {
            assert_eq!(field, "vars.missing");
            assert!(reason.contains("missing"), "reason: {reason}");
        }
        other => panic!("expected InvalidArgument, got {other:?}"),
    }
}

#[test]
fn circular_reference_is_refused() {
    let service = MemoryService::new();
    let req = RenderPathVars {
        template: "ukma://test/{a}".into(),
        vars: BTreeMap::from([
            ("a".to_string(), "{b}".to_string()),
            ("b".to_string(), "{a}".to_string()),
        ]),
    };
    let err = service.render_path_vars(&read_ctx("k7"), &req).unwrap_err();
    match &err {
        MemoryError::InvalidArgument { reason, .. } => {
            assert!(reason.contains("circular"), "reason: {reason}");
        }
        other => panic!("expected InvalidArgument, got {other:?}"),
    }
}

#[test]
fn nested_var_value_is_rendered_recursively() {
    let service = MemoryService::new();
    let req = RenderPathVars {
        template: "ukma://test/{outer}".into(),
        vars: BTreeMap::from([
            ("outer".to_string(), "mid/{inner}".to_string()),
            ("inner".to_string(), "leaf".to_string()),
        ]),
    };
    let res = service.render_path_vars(&read_ctx("k8"), &req).unwrap();
    assert_eq!(res.rendered, "ukma://test/mid/leaf");
}

#[test]
fn calendar_today_deterministic_with_fixed_clock() {
    // `FixedClock::new(0)` ⇒ Unix epoch ⇒ `1970-01-01` (deterministic).
    let service = MemoryService::new().with_clock(Arc::new(FixedClock::new(0)));
    let req = RenderPathVars {
        template: "ukma://log/{calendar:today}".into(),
        vars: BTreeMap::new(),
    };
    let res = service.render_path_vars(&read_ctx("k4"), &req).unwrap();
    assert_eq!(res.rendered, "ukma://log/1970-01-01");
}

#[test]
fn calendar_today_format_is_iso_date() {
    // With the default clock the value is the current date; assert only the
    // `YYYY-MM-DD` shape (10 chars: digits with dashes in position 4 and 7).
    let service = MemoryService::new();
    let req = RenderPathVars {
        template: "ukma://log/{calendar:today}".into(),
        vars: BTreeMap::new(),
    };
    let res = service.render_path_vars(&read_ctx("k5"), &req).unwrap();
    let tail = res.rendered.strip_prefix("ukma://log/").expect("prefix");
    assert_eq!(tail.len(), 10);
    let b = tail.as_bytes();
    for i in [0, 1, 2, 3, 5, 6, 8, 9] {
        assert!(b[i].is_ascii_digit(), "digit expected at {i}");
    }
    assert_eq!(b[4], b'-');
    assert_eq!(b[7], b'-');
}

#[test]
fn missing_namespace_read_scope_forbidden() {
    let mut ctx = read_ctx("k6");
    ctx.scopes = vec![];
    let service = MemoryService::new();
    let req = RenderPathVars {
        template: "ukma://test/{entity}".into(),
        vars: BTreeMap::new(),
    };
    let err = service.render_path_vars(&ctx, &req).unwrap_err();
    assert!(
        matches!(err, MemoryError::Forbidden { .. }),
        "expected Forbidden, got {err:?}"
    );
}
