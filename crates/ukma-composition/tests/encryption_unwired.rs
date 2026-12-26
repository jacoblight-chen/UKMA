//! The negative half of the encryption-wiring contract (INV-06), in its own
//! test binary because the environment is process-global: this file must
//! observe an **unconfigured** encryption environment, which
//! `encryption_wired.rs` deliberately configures.
//!
//! Contract: without a key, a gateway secret write fails closed with
//! `GATEWAY_UNAVAILABLE` naming `UKMA_ENCRYPTION_KEY` — it never stores
//! plaintext, and the refusal is typed (a variant match, not a string guess).

use memory_domain::domain::{KeyIssue, MemoryError};
use ukma_composition::{memory_service, AdapterProfileConfig, AdapterProfileKind};
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

fn temp_db(name: &str) -> String {
    let dir = std::env::temp_dir().join(format!("ukma-enc-unwired-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir.join(format!("{name}.sqlite"))
        .to_string_lossy()
        .into_owned()
}

fn context() -> RequestContext {
    RequestContext {
        request_id: "req-1".into(),
        trace_id: "trace-1".into(),
        scope: ScopeRef {
            tenant_id: "t1".into(),
            project_id: "p1".into(),
            repo_id: None,
            workspace_id: None,
            agent_id: None,
            session_id: None,
        },
        principal_id: "tester".into(),
        scopes: vec!["gateway:write".into(), "gateway:read".into()],
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    }
}

#[test]
fn without_a_key_a_gateway_secret_write_fails_closed() {
    // A shell that exports the key would fail this file loudly rather than
    // silently passing for the wrong reason.
    assert!(
        std::env::var("UKMA_ENCRYPTION_KEY")
            .ok()
            .filter(|k| !k.trim().is_empty())
            .is_none()
            && std::env::var("UKMA_ENCRYPTION_KEY_ID")
                .ok()
                .filter(|k| !k.trim().is_empty())
                .is_none(),
        "this binary must run without a configured encryption key (run it alone \
         if your shell exports one)"
    );

    let path = temp_db("unwired");
    let _ = std::fs::remove_file(&path);
    let service = memory_service(&AdapterProfileConfig {
        kind: AdapterProfileKind::Sqlite { path: path.clone() },
        tenant_id: "t1".into(),
        project_id: "p1".into(),
    })
    .expect("the service builds without encryption; the write is what fails");

    let error = service
        .key_issue(
            &context(),
            &KeyIssue {
                label: Some("unwired".into()),
                capture_enabled: None,
            },
        )
        .expect_err("a gateway secret write must fail closed without a key");
    match &error {
        MemoryError::GatewayUnavailable { detail } => {
            assert!(
                detail.contains("UKMA_ENCRYPTION_KEY"),
                "the refusal must name the missing key, got: {detail}"
            );
        }
        other => panic!("expected GATEWAY_UNAVAILABLE, got: {other:?}"),
    }

    let _ = std::fs::remove_file(&path);
}
