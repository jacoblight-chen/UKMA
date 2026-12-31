//! Graph-store wiring on the source-bound `Services` profiles.
//!
//! `Services::in_memory` carries the in-process shared code graph. The
//! profiles that re-bind the code domain to source snapshots
//! (`with_code_sources`, `with_code_sources_policy`,
//! `with_embedding_backend_and_parser`) must carry it too — otherwise
//! `code.graph_status` answers `CAPABILITY_UNAVAILABLE` on exactly the
//! serve path `ukma-server --index-cwd` uses (the gap the dev profile
//! surfaced as "no code graph store is wired in this build").
//!
//! Paths not re-pinned here: the no-store `CAPABILITY_UNAVAILABLE` shape,
//! the scope refusal and the backend-name / zero-state assertions are the
//! service-level tests in `code-intelligence`; the `api_version` check is
//! the gateway-level `the_api_version_and_operation_name_are_validated`.

use std::sync::Arc;

use code_intelligence::parsers::engine::UnifiedParser;
use code_intelligence::search::SearchPolicy;
use code_intelligence::service::{CodeIntelligenceService, InMemorySources, SourceSnapshotPort};
use serde_json::{json, Value};
use ukma_contracts::{Consistency, RequestContext, RequestEnvelope, ScopeRef};
use ukma_mcp::{build, BackendMode, Gateway, Services};

const PRINCIPAL: &str = "principal";

fn sources() -> Arc<dyn SourceSnapshotPort> {
    Arc::new(InMemorySources::new())
}

fn envelope(operation: &str, scopes: &[&str], input: Value) -> RequestEnvelope<Value> {
    RequestEnvelope {
        api_version: "1.2.3".into(),
        operation: operation.into(),
        context: RequestContext {
            request_id: format!("req-{operation}"),
            trace_id: "trace-wiring".into(),
            scope: ScopeRef {
                tenant_id: "tenant-a".into(),
                project_id: "project-b".into(),
                repo_id: None,
                workspace_id: None,
                agent_id: None,
                session_id: None,
            },
            principal_id: PRINCIPAL.into(),
            scopes: scopes.iter().map(|scope| scope.to_string()).collect(),
            deadline_at: None,
            consistency: Consistency::Eventual,
            required_generation: None,
            snapshot_id: None,
            idempotency_key: Some(format!("idem-{operation}")),
            expected_etag: None,
            delegation_token: None,
        },
        input,
    }
}

/// Local-trusted profile: the gateway default grants nothing, and these tests
/// drive it with an envelope that names the scopes it expects.
fn trusted(gateway: Gateway) -> Gateway {
    ukma_mcp::gateway::local_trusted(gateway)
}

fn dispatch(gateway: &Gateway, operation: &str, scopes: &[&str], input: Value) -> Value {
    let response = gateway.dispatch(envelope(operation, scopes, input));
    serde_json::to_value(response).expect("the response serialises")
}

#[test]
fn the_source_bound_profiles_carry_the_shared_graph() {
    let gateways: Vec<Gateway> = vec![
        trusted(build(&Services::with_code_sources(sources())).expect("wires")),
        trusted(
            build(&Services::with_code_sources_policy(
                sources(),
                SearchPolicy::default(),
            ))
            .expect("wires"),
        ),
        trusted(
            build(&Services::with_embedding_backend_and_parser(
                sources(),
                SearchPolicy::default(),
                None,
                BackendMode::GraphOnly,
                None,
            ))
            .expect("wires"),
        ),
    ];

    for (index, gateway) in gateways.iter().enumerate() {
        let response = dispatch(gateway, "code.graph_status", &["code:read"], json!({}));
        assert_eq!(
            response["status"], "ok",
            "profile {index}: `code.graph_status` answers on the source-bound \
             profile (no `CAPABILITY_UNAVAILABLE`), got {response}"
        );
        assert_eq!(
            response["data"]["backend"], "memory",
            "profile {index}: the wired store is the in-process graph"
        );
        assert_eq!(
            response["data"]["in_memory_revisions"], 0,
            "profile {index}: a fresh store has no revisions yet"
        );
    }
}

#[test]
fn graph_status_without_the_read_scope_is_refused_on_the_wired_profiles() {
    let gateway = trusted(
        build(&Services::with_code_sources_policy(
            sources(),
            SearchPolicy::default(),
        ))
        .expect("wires"),
    );
    let response = dispatch(&gateway, "code.graph_status", &["code:write"], json!({}));
    assert_eq!(
        response["status"], "error",
        "a principal without `code:read` cannot read the graph status"
    );
    assert_eq!(response["error"]["code"], "FORBIDDEN");
}

#[test]
fn a_service_without_a_store_still_answers_capability_unavailable() {
    // The honest shape is preserved for a deployment that deliberately does
    // not wire a store: the refusal names the missing capability, it does
    // not fabricate an empty graph.
    let mut services = Services::in_memory();
    services.code = Arc::new(CodeIntelligenceService::new(
        Arc::new(UnifiedParser::new()),
        sources(),
    ));
    let gateway = trusted(build(&services).expect("wires"));
    let response = dispatch(&gateway, "code.graph_status", &["code:read"], json!({}));
    assert_eq!(response["status"], "error");
    assert_eq!(response["error"]["code"], "CAPABILITY_UNAVAILABLE");
}
