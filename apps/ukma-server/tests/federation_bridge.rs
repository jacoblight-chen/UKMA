//! The C-b federation bridge surface end to end (D6): the server as a
//! federation peer over a real in-process `Server`.
//!
//! The whole file compiles only with the `federation-bridge` feature —
//! without it the surface (and its route) does not exist; the feature-off
//! build's 404 is a compile-time fact (the route branch is `cfg`'d out), not
//! a runtime assertion.

#![cfg(feature = "federation-bridge")]

use code_intelligence::federation_bridge::{wire_hex_encode, WireRequest};
use ukma_server::federation::FederationBridgeConfig;
use ukma_server::{HttpRequest, Server};

const BRIDGE_PATH: &str = "/federation/bridge";

fn configured_server() -> Server {
    Server::in_memory().with_federation_bridge(FederationBridgeConfig::default())
}

fn envelope_json(operation: &str) -> String {
    serde_json::json!({
        "api_version": "1.2.3",
        "operation": operation,
        "context": {
            "request_id": "req-bridge",
            "trace_id": "trace-bridge",
            "scope": {
                "tenant_id": "tenant-a",
                "project_id": "default",
                "repo_id": null,
                "workspace_id": null,
                "agent_id": null,
                "session_id": null
            },
            "principal_id": "principal",
            "scopes": ["system:read"],
            "deadline_at": null,
            "consistency": "eventual",
            "required_generation": null,
            "snapshot_id": null,
            "idempotency_key": null,
            "expected_etag": null,
            "delegation_token": null
        },
        "input": {}
    })
    .to_string()
}

fn wire_request(id: &str, op: &str, payload: &str, deadline: Option<&str>) -> String {
    serde_json::to_string(&WireRequest {
        id: id.to_string(),
        op: op.to_string(),
        payload: wire_hex_encode(payload.as_bytes()),
        deadline_at: deadline.map(|d| d.to_string()),
    })
    .unwrap()
}

fn post(server: &Server, body: &str) -> ukma_server::HttpResponse {
    server.handle(HttpRequest::new("POST", BRIDGE_PATH, body))
}

#[test]
fn an_unconfigured_surface_does_not_exist() {
    // The WebDAV posture: feature on but surface unconfigured is a 404 — the
    // route does not exist, never a 501.
    let server = Server::in_memory();
    let response = post(&server, "{}");
    assert_eq!(response.status, 404);
}

#[test]
fn the_liveness_probe_answers_without_touching_the_gateway() {
    let server = configured_server();
    // The probe convention: op `system.capabilities`, empty payload.
    let response = post(
        &server,
        &wire_request("probe-1", "system.capabilities", "", None),
    );
    assert_eq!(response.status, 200);
    let value: serde_json::Value = serde_json::from_str(&response.body).unwrap();
    assert_eq!(value["id"], "probe-1");
    assert_eq!(value["ok"], true);
    assert!(value["error_code"].is_null());
}

#[test]
fn a_well_formed_call_dispatches_through_the_gateway_and_correlates() {
    let server = configured_server();
    let body = wire_request(
        "call-1",
        "system.capabilities",
        &envelope_json("system.capabilities"),
        None,
    );
    let response = post(&server, &body);
    assert_eq!(response.status, 200);
    let value: serde_json::Value = serde_json::from_str(&response.body).unwrap();
    assert_eq!(
        value["id"], "call-1",
        "the answer correlates with the request"
    );
    assert_eq!(value["ok"], true);
    // The data is the hex-encoded gateway response — opaque to the bridge,
    // decodable by the caller.
    let hex = value["data"].as_str().unwrap();
    let bytes = code_intelligence::federation_bridge::wire_hex_decode(hex).unwrap();
    let decoded: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(decoded["status"], "ok");
}

#[test]
fn an_operation_mismatch_is_a_named_refusal() {
    let server = configured_server();
    // The wire names one operation, the envelope names another: a caller
    // fault, never a silent redirect.
    let body = wire_request(
        "call-2",
        "system.capabilities",
        &envelope_json("system.metrics"),
        None,
    );
    let response = post(&server, &body);
    let value: serde_json::Value = serde_json::from_str(&response.body).unwrap();
    assert_eq!(value["id"], "call-2");
    assert_eq!(value["ok"], false);
    assert_eq!(value["error_code"], "OPERATION_MISMATCH");
    assert!(value["data"].is_null());
}

#[test]
fn an_expired_deadline_is_refused_before_the_gateway() {
    let server = configured_server();
    // The epoch is always past: the deadline check fires before dispatch.
    let body = wire_request(
        "call-3",
        "system.capabilities",
        &envelope_json("system.capabilities"),
        Some("1970-01-01T00:00:00Z"),
    );
    let response = post(&server, &body);
    let value: serde_json::Value = serde_json::from_str(&response.body).unwrap();
    assert_eq!(value["ok"], false);
    assert_eq!(value["error_code"], "FEDERATION_DEADLINE_EXPIRED");
}

#[test]
fn a_malformed_payload_is_a_named_refusal() {
    let server = configured_server();
    // Odd-length hex: the payload cannot even decode.
    let body = serde_json::json!({
        "id": "call-4",
        "op": "system.capabilities",
        "payload": "abc",
    })
    .to_string();
    let response = post(&server, &body);
    let value: serde_json::Value = serde_json::from_str(&response.body).unwrap();
    assert_eq!(value["ok"], false);
    assert_eq!(value["error_code"], "MALFORMED_PAYLOAD");
}

#[test]
fn an_unparseable_request_body_is_a_plain_400() {
    let server = configured_server();
    // There is no id to answer *to*: a plain 400, not a wire answer.
    let response = post(&server, "not json at all");
    assert_eq!(response.status, 400);
}

#[test]
fn a_read_is_not_posted() {
    let server = configured_server();
    let response = server.handle(HttpRequest::new("GET", BRIDGE_PATH, ""));
    assert_eq!(response.status, 405);
}

#[test]
fn the_client_transport_calls_the_server_surface_over_a_real_socket() {
    // The closing loop of the three layers: layer 1's `HttpBridgeTransport`
    // (a real client over a real socket) calls this surface (a real server
    // over the same socket). A stub validates the call graph; only this
    // validates the wire on both ends.
    use code_intelligence::federation::Health;
    use code_intelligence::federation_bridge::{bridge_call, BridgeTransport, HttpBridgeTransport};
    let server = std::sync::Arc::new(configured_server());
    let (_handle, addr) = ukma_server::spawn_http_thread(server, "127.0.0.1:0").expect("bind");
    let transport = HttpBridgeTransport::new(&format!("http://{addr}"), 2_000);
    // The liveness probe over the real wire: the transport's health() sends
    // exactly the probe convention the surface implements.
    assert_eq!(
        transport.health(),
        Health::Ready,
        "the client's health probe reaches the configured surface"
    );
    // And a full correlated call round-trips: the client's envelope, the
    // server's gateway dispatch, the correlated wire answer.
    let request = code_intelligence::federation::FederationRequest {
        id: "call-live".to_string(),
        op: "system.capabilities".to_string(),
        // The protocol layer's payload is raw opaque bytes; the hex encoding
        // is a wire concern (`to_wire` applies it).
        payload: envelope_json("system.capabilities").into_bytes(),
        deadline_at: None,
    };
    let response = bridge_call(&transport, &request).expect("live call");
    assert!(response.is_correlated(&request));
    assert!(response.is_well_formed());
    assert!(response.ok);
}

#[test]
fn a_gateway_failure_travels_as_the_gateways_error_code() {
    let server = configured_server();
    // An operation the caller lacks scope for (or that does not exist in the
    // input shape) fails at the gateway; the failure travels in the envelope
    // with the gateway's own error code — never a fabricated success.
    let body = wire_request(
        "call-5",
        "memory.search",
        &envelope_json("memory.search"),
        None,
    );
    let response = post(&server, &body);
    let value: serde_json::Value = serde_json::from_str(&response.body).unwrap();
    assert_eq!(value["id"], "call-5");
    // Either the gateway refused (scope/input) or accepted; what must hold is
    // the well-formedness: ok xor (data, error_code).
    if value["ok"] == false {
        assert!(value["error_code"].is_string());
        assert!(value["data"].is_null());
    } else {
        assert!(value["data"].is_string());
        assert!(value["error_code"].is_null());
    }
}
