//! At-rest encryption wiring for the durable `MemoryService` (K5 browser-test
//! finding): when `UKMA_ENCRYPTION_KEY` + `UKMA_ENCRYPTION_KEY_ID` are
//! configured, `memory_service` must attach the gateway's `AtRestEncryption`
//! port — otherwise every gateway secret write fails closed
//! (`GATEWAY_UNAVAILABLE`) *even with a configured key*, and the refusal
//! blames a key the deployment did set.
//!
//! The environment is process-global, so every phase runs inside one test
//! function, sequentially. The unwired (fail-closed) negative path lives in a
//! **separate** test binary (`encryption_unwired.rs`) because this binary must
//! never observe an unconfigured environment: each integration-test file is
//! compiled and run as its own process.

use memory_domain::domain::{KeyIssue, KeyList};
use ukma_composition::{memory_service, AdapterProfileConfig, AdapterProfileKind};
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

const KEY_HEX: &str = "1111111111111111111111111111111111111111111111111111111111111111";
const KEY_ID: &str = "wiring-test";

fn temp_db(name: &str) -> String {
    let dir = std::env::temp_dir().join(format!("ukma-enc-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir.join(format!("{name}.sqlite"))
        .to_string_lossy()
        .into_owned()
}

fn config(path: &str) -> AdapterProfileConfig {
    AdapterProfileConfig {
        kind: AdapterProfileKind::Sqlite {
            path: path.to_string(),
        },
        tenant_id: "t1".into(),
        project_id: "p1".into(),
    }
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

/// One function, sequential phases: a misconfigured environment is named; a
/// configured one issues a sealed key whose one-time secret renders; the wire
/// view never renders the secret; an idempotent replay re-renders the receipt
/// without it; and the issued key survives a restart with its identifier
/// sequence continuing (the durability pin added with the persistence fix).
#[test]
fn a_configured_key_wires_the_gateway_encryption_port() {
    // This binary hosts the only test; the phases mutate the environment in a
    // deliberate sequence (edition 2021: `set_var` is safe).
    std::env::set_var("UKMA_ENCRYPTION_KEY", KEY_HEX);
    std::env::remove_var("UKMA_ENCRYPTION_KEY_ID");

    // Phase 1 (failure path): a key without an id is a misconfiguration,
    // named — never a silent fallback to the unwired state.
    let misconfigured = temp_db("misconfigured");
    let _ = std::fs::remove_file(&misconfigured);
    let error = memory_service(&config(&misconfigured))
        .expect_err("a key without an id must refuse to build");
    assert!(
        error.contains("misconfigured") || error.contains("UKMA_ENCRYPTION_KEY_ID"),
        "the refusal must name the missing key id, got: {error}"
    );

    // Phase 2 (positive path): both variables set — the service builds and a
    // gateway key issues with its one-time secret.
    std::env::set_var("UKMA_ENCRYPTION_KEY_ID", KEY_ID);
    let path = temp_db("wired");
    let _ = std::fs::remove_file(&path);
    let service = memory_service(&config(&path)).expect("service with a configured key");
    let mut ctx = context();
    ctx.idempotency_key = Some("issue-1".into());
    let receipt = service
        .key_issue(
            &ctx,
            &KeyIssue {
                label: Some("wired".into()),
                capture_enabled: None,
            },
        )
        .expect("key_issue must not fail closed with a configured key");
    let secret = receipt
        .secret
        .as_deref()
        .expect("the secret is rendered exactly once, at issue");
    assert!(
        secret.starts_with(&receipt.prefix),
        "the prefix must be of the secret"
    );

    // Phase 3 (wire view): the list surface shows the issued key and never
    // renders a secret.
    let listed = service
        .key_list(&context(), &KeyList::default())
        .expect("key_list");
    assert_eq!(listed.keys.len(), 1, "the issued key is listed");
    assert_eq!(listed.keys[0].key_id, receipt.key_id);

    // Phase 4 (idempotency): a replay of the same idempotency key
    // re-renders the receipt without the secret.
    let mut replay = context();
    replay.idempotency_key = Some("issue-1".into());
    let replayed = service
        .key_issue(
            &replay,
            &KeyIssue {
                label: Some("wired".into()),
                capture_enabled: None,
            },
        )
        .expect("a replay re-renders the receipt");
    assert_eq!(replayed.key_id, receipt.key_id);
    assert!(
        replayed.secret.is_none(),
        "a replay never re-renders the secret"
    );

    // Phase 5 (durability): flush, reopen, list — the issued key survives a
    // restart and the identifier sequence continues (the next issue must not
    // reuse `gk-000000`).
    service.flush().expect("flush");
    let reopened = memory_service(&config(&path)).expect("service after restart");
    let after_restart = reopened
        .key_list(&context(), &KeyList::default())
        .expect("key_list after restart");
    assert_eq!(
        after_restart.keys.len(),
        1,
        "the issued key must survive a restart"
    );
    assert_eq!(after_restart.keys[0].key_id, receipt.key_id);
    let mut next = context();
    next.idempotency_key = Some("issue-2".into());
    let second = reopened
        .key_issue(
            &next,
            &KeyIssue {
                label: Some("after restart".into()),
                capture_enabled: None,
            },
        )
        .expect("issue after restart");
    assert_ne!(
        second.key_id, receipt.key_id,
        "the sequence must continue across restarts, never reuse an id"
    );

    std::env::remove_var("UKMA_ENCRYPTION_KEY");
    std::env::remove_var("UKMA_ENCRYPTION_KEY_ID");
    let _ = std::fs::remove_file(&misconfigured);
    let _ = std::fs::remove_file(&path);
}
