//! G-104: Profile C end-to-end + multi-node (S04, ADR-093).
//!
//! The memory domain is persisted through the canonical PostgreSQL store
//! (metadata + outbox via the composition bridge), with the vector projection
//! in Qdrant and the graph in Neo4j. The scenarios demonstrate:
//!
//! (1) fail-closed: with the services absent the postgres profile fails closed
//!     and names the missing service (deterministic — runs on every machine,
//!     including runners without Docker);
//! (2) read_your_writes across "processes": node A commits an episode through
//!     the Profile C gateway, A is dropped (modelling process exit), and fresh
//!     nodes B and C restore from the same canonical store and must read A's
//!     write — the reader side does not depend on the writer process being
//!     alive (the multi-node read pattern, ADR-093).
//!
//! Scenario (2) is DSN-gated: on a machine without the three services the run
//! records a skip (the CI `profile_c.yml` job is the evidence — G-104). A
//! service-less machine must not fail the build, and it must not fabricate a
//! parity claim.

use serde_json::{json, Value};
use std::sync::Arc;

use ukma_composition::{
    build as compose_build, memory_service, profile_c_probe, AdapterProfileConfig,
    AdapterProfileKind,
};
use ukma_contracts::{Consistency, RequestContext, RequestEnvelope, ResponseStatus, ScopeRef};
use ukma_mcp::{build, Services};

const TENANT: &str = "tenant-profile-c";
const PROJECT: &str = "project-profile-c";
const SESSION: &str = "session-c";
const AGENT: &str = "agent-c";

/// The DSN-gate: all three Profile C services must be configured for the
/// end-to-end scenario to run (mirrors `three_way_parity.rs`).
fn profile_c_config() -> Option<AdapterProfileConfig> {
    let dsn = std::env::var("UKMA_POSTGRES_DSN")
        .ok()
        .filter(|d| !d.trim().is_empty());
    let qdrant = std::env::var("UKMA_QDRANT_URL")
        .ok()
        .filter(|u| !u.trim().is_empty());
    let neo4j = std::env::var("UKMA_NEO4J_URL")
        .ok()
        .filter(|u| !u.trim().is_empty());
    if dsn.is_none() || qdrant.is_none() || neo4j.is_none() {
        return None;
    }
    Some(AdapterProfileConfig {
        kind: AdapterProfileKind::Postgres {
            url: dsn.unwrap(),
            qdrant_url: qdrant.unwrap(),
        },
        tenant_id: TENANT.into(),
        project_id: PROJECT.into(),
    })
}

fn context() -> RequestContext {
    RequestContext {
        request_id: "req-profile-c".into(),
        trace_id: "trace-profile-c".into(),
        scope: ScopeRef {
            tenant_id: TENANT.into(),
            project_id: PROJECT.into(),
            repo_id: None,
            workspace_id: None,
            agent_id: Some(AGENT.into()),
            session_id: Some(SESSION.into()),
        },
        principal_id: "tester".into(),
        scopes: vec!["memory:read".into(), "memory:write".into()],
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: Some("idem-profile-c".into()),
        expected_etag: None,
        delegation_token: None,
    }
}

fn envelope(operation: &str, input: Value) -> RequestEnvelope<Value> {
    RequestEnvelope {
        api_version: "1".into(),
        operation: operation.into(),
        context: context(),
        input,
    }
}

fn gateway(config: &AdapterProfileConfig) -> ukma_mcp::Gateway {
    let service = memory_service(config).expect("the profile C service is ready");
    let services = Services::in_memory().with_memory(Arc::new(service));
    // Local-trusted profile: the test drives the gateway directly with an
    // envelope that names the scopes it expects (the gateway default denies).
    ukma_mcp::gateway::local_trusted(build(&services).expect("the gateway builds"))
}

/// (1) Fail-closed: with no services the bridge connects to nothing and fails
/// closed, naming the first missing service. Deterministic (closed-port DSNs),
/// so it runs on every machine, including the CI runner without Docker.
#[test]
fn postgres_bridge_fails_closed_and_names_the_missing_service() {
    let error = match compose_build(&AdapterProfileConfig {
        kind: AdapterProfileKind::Postgres {
            // DSNs that cannot reach any service: connection refused, not a
            // capability of the adapter — the bridge must fail closed.
            url: "postgres://127.0.0.1:1/ukma".into(),
            qdrant_url: "http://127.0.0.1:1".into(),
        },
        tenant_id: TENANT.into(),
        project_id: PROJECT.into(),
    }) {
        Ok(_) => panic!("an unreachable Profile C must fail closed"),
        Err(error) => error,
    };

    assert!(
        error.contains("CAPABILITY_UNAVAILABLE") && error.contains("postgres"),
        "the error must be fail-closed and name the missing service: {error}"
    );
    assert!(
        !error.contains("not built"),
        "the postgres bridge is implemented, not a placeholder: {error}"
    );
}

/// The probe itself is fail-closed and orders its checks postgres → qdrant →
/// neo4j, naming the first service that cannot be reached.
#[test]
fn profile_c_probe_fails_closed_and_orders_its_checks() {
    for (dsn, qdrant) in [
        (None, None),
        (Some("postgres://127.0.0.1:1/ukma"), None),
        (
            Some("postgres://127.0.0.1:1/ukma"),
            Some("http://127.0.0.1:1"),
        ),
    ] {
        let error = match profile_c_probe(dsn, qdrant) {
            Ok(_) => panic!("an unreachable service must fail the probe"),
            Err(error) => error,
        };
        assert!(
            error.contains("postgres"),
            "expected the probe to name `postgres` first, got: {error}"
        );
    }
}

/// (2) read_your_writes across "processes" + the multi-node read pattern:
/// node A commits an episode (durability is the gateway's post-commit hook,
/// ADR-021/ADR-037), A is dropped, and two fresh, independent nodes B and C
/// restore from the same canonical store and read A's write — proving the
/// reader side does not depend on the writer process being alive.
#[test]
fn profile_c_multi_node_read_your_writes() {
    let config = match profile_c_config() {
        Some(c) => c,
        None => {
            eprintln!(
                "skipped: Profile C end-to-end needs UKMA_POSTGRES_DSN, UKMA_QDRANT_URL and \
                 UKMA_NEO4J_URL (the CI profile_c.yml job is the evidence — G-104)"
            );
            return;
        }
    };

    // Node A: write through the Profile C gateway (the post-commit hook
    // persists to the canonical store).
    let writer = gateway(&config);
    let stored = writer.dispatch(envelope(
        "memory.store_episode",
        json!({
            "input": {
                "session_id": SESSION,
                "agent_id": AGENT,
                "agent_depth": 0,
                "episode_type": "conversation_turn",
                "summary": "a committed fact that must survive the writer exiting",
                "full_text_ref": null,
                "key_facts": ["profile-c", "read-your-writes"],
                "outcome": "success",
                "source_refs": [],
                "importance_score": 0.8,
                "language": "en",
                "evidence": []
            }
        }),
    ));
    assert!(
        matches!(stored.status, ResponseStatus::Ok | ResponseStatus::Partial),
        "store_episode must succeed: {:?}",
        stored.error
    );

    // Drop the writer (modelling process exit). Its persistence already went
    // through the post-commit hook, so the canonical store holds the episode.
    drop(writer);

    // Nodes B and C: fresh processes (a fresh probe + restore from the same
    // store), each an independent read-only node. Both must read A's write.
    for node in ["node-b", "node-c"] {
        let reader = gateway(&config);
        let found = reader.dispatch(envelope(
            "memory.search",
            json!({
                "query": {
                    "query": "committed fact survive writer",
                    "kinds": [],
                    "language": null,
                    "after": null,
                    "before": null,
                    "min_trust": null,
                    "max_results": 10,
                    "detail": "summary",
                    "max_tokens": 1000
                }
            }),
        ));
        assert!(
            matches!(found.status, ResponseStatus::Ok | ResponseStatus::Partial),
            "{node} search must succeed: {:?}",
            found.error
        );
        let rendered = serde_json::to_string(&found.data).expect("json");
        assert!(
            rendered.contains("committed fact"),
            "{node} (a fresh process) must read node A's committed episode; got: {rendered}"
        );
    }
}
