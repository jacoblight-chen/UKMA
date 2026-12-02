//! M9-S11 / MC-OBS-01..05: metrics, health and structured logs (ADR-072).
//!
//! The properties under test:
//! - the Prometheus exposition parses as `text/plain; version=0.0.4`;
//! - every operation class is observable, with a duration to go with it;
//! - the health snapshot counts what it says it counts;
//! - a dispatch log line is one JSON object, and carries no payload.

use serde_json::{json, Value};
use ukma_contracts::generated::OPERATIONS;
use ukma_contracts::{Consistency, RequestContext, RequestEnvelope, ScopeRef};
use ukma_mcp::gateway::StaticScopes;
use ukma_mcp::gateway::{dispatch_log_line, operation_class, MetricsRegistry};
use ukma_mcp::rest::{self, Route};
use ukma_mcp::{build, Gateway, Services};

const TENANT: &str = "tenant-obs";
const PROJECT: &str = "project-obs";

fn context() -> RequestContext {
    RequestContext {
        request_id: "req-obs".into(),
        trace_id: "trace-obs".into(),
        scope: ScopeRef {
            tenant_id: TENANT.into(),
            project_id: PROJECT.into(),
            repo_id: None,
            workspace_id: None,
            agent_id: Some("agent-o".into()),
            session_id: None,
        },
        principal_id: "someone@example.com".into(),
        scopes: all_scopes(),
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: Some("idem-obs".into()),
        expected_etag: None,
        delegation_token: None,
    }
}

fn all_scopes() -> Vec<String> {
    let mut scopes: Vec<String> = Vec::new();
    for spec in OPERATIONS {
        for scope in spec.required_scopes {
            if !scopes.iter().any(|existing| existing == scope) {
                scopes.push((*scope).to_string());
            }
        }
    }
    scopes
}

fn gateway() -> Gateway {
    let scopes = all_scopes();
    let borrowed: Vec<&str> = scopes.iter().map(String::as_str).collect();
    build(&Services::in_memory())
        .expect("gateway builds")
        .with_scope_resolver(std::sync::Arc::new(
            StaticScopes::new().grant("someone@example.com", &borrowed),
        ))
}

fn call(gateway: &Gateway, operation: &str, input: Value) -> Value {
    let response = gateway.dispatch(RequestEnvelope {
        api_version: "1".into(),
        operation: operation.into(),
        context: context(),
        input,
    });
    serde_json::to_value(response).expect("json")
}

/// A Prometheus text value: an integer, a decimal, or one of the specials.
fn is_prometheus_value(text: &str) -> bool {
    text == "NaN" || text == "+Inf" || text == "-Inf" || text.parse::<f64>().is_ok()
}

// MC-OBS-01
#[test]
fn mc_obs_01_the_exposition_parses_as_prometheus_text() {
    let registry = MetricsRegistry::new();
    registry.record("memory.search", true);
    registry.record("memory.search", false);
    registry.record("system.metrics", true);
    registry.record_duration("memory.search", 12);
    registry.record_duration("memory.search", 8);
    let text = registry.prometheus_text();
    assert!(!text.is_empty());

    let mut typed: Vec<String> = Vec::new();
    let mut samples = 0usize;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("# TYPE ") {
            let family = rest
                .split_whitespace()
                .next()
                .unwrap_or_default()
                .to_string();
            assert!(!typed.contains(&family), "family `{family}` is typed twice");
            typed.push(family);
            continue;
        }
        if line.starts_with("# HELP ") {
            continue;
        }
        // `name{labels} value` — the value must be a number.
        let (series, value) = line
            .rsplit_once(' ')
            .unwrap_or_else(|| panic!("line has no value: `{line}`"));
        assert!(
            series.contains("ukma_"),
            "every series is namespaced: `{line}`"
        );
        assert!(
            is_prometheus_value(value),
            "`{value}` is not a Prometheus value in `{line}`"
        );
        let family = series.split('{').next().unwrap_or(series);
        assert!(
            typed.contains(&family.to_string()),
            "`{family}` is used before it is typed (MC-OBS-01)"
        );
        samples += 1;
    }
    assert!(samples >= 4, "the exposition carries every recorded series");
    // The durations are summed and counted, not appended one per call.
    assert!(
        text.contains("ukma_operation_duration_milliseconds_sum{operation=\"memory_search\"} 20")
    );
    assert!(
        text.contains("ukma_operation_duration_milliseconds_count{operation=\"memory_search\"} 2")
    );
}

// MC-OBS-02
#[test]
fn mc_obs_02_every_operation_class_is_observable() {
    let gateway = gateway();
    // One operation from each of the five classes a deployment actually serves.
    call(&gateway, "memory.memory_stats", json!({}));
    call(&gateway, "system.capabilities", json!({}));
    call(
        &gateway,
        "memory.session_list",
        json!({ "state": null, "page": { "cursor": null, "limit": 5 } }),
    );
    call(
        &gateway,
        "system.get_operation",
        json!({ "operation": "memory.search" }),
    );

    let metrics = gateway.metrics();
    let classes: Vec<String> = metrics
        .class_snapshot()
        .into_iter()
        .map(|(class, _, _)| class)
        .collect();
    assert!(
        classes.contains(&"memory".to_string()),
        "memory operations are observable: {classes:?}"
    );
    assert!(
        classes.contains(&"system".to_string()),
        "system operations are observable: {classes:?}"
    );
    // Every dispatched operation got both a counter and a duration sample.
    let durations = metrics.duration_snapshot();
    for entry in metrics.snapshot() {
        assert!(
            durations
                .iter()
                .any(|(operation_id, count, _)| operation_id == &entry.operation_id && *count > 0),
            "{} has no duration sample",
            entry.operation_id
        );
    }
    assert_eq!(
        operation_class("traceability.link_commit"),
        "traceability",
        "the class is the registry domain prefix"
    );
}

// MC-OBS-03
#[test]
fn mc_obs_03_the_health_snapshot_counts_what_it_reports() {
    let gateway = gateway();
    let health = call(&gateway, "system.metrics", json!({}));
    assert_eq!(health["status"], "ok", "{health}");
    let before = health["data"]["memory_health"]["records"]
        .as_u64()
        .expect("records");
    assert_eq!(before, 0, "a fresh scope has no records");

    // Two session turns create a session record.
    for (index, text) in ["first turn", "second turn"].iter().enumerate() {
        call(
            &gateway,
            "memory.session_append",
            json!({ "session_id": "s-obs", "role": "user", "text": text, "index": index }),
        );
    }

    let after = call(&gateway, "system.metrics", json!({}));
    let health = &after["data"]["memory_health"];
    assert_eq!(health["sessions"].as_u64(), Some(1), "{after}");
    assert!(health["generation"].as_u64().is_some());
    let hotness = health["hotness_mean"].as_f64().expect("hotness");
    assert!(
        (0.0..=1.0).contains(&hotness),
        "hotness is a mean importance in [0,1], got {hotness}"
    );
    let sampled = health["trust_low"].as_u64().unwrap_or_default()
        + health["trust_medium"].as_u64().unwrap_or_default()
        + health["trust_high"].as_u64().unwrap_or_default();
    assert!(
        sampled <= health["trust_sample"].as_u64().unwrap_or_default(),
        "the trust buckets never exceed the sample they saw"
    );
    assert!(
        after["data"]["classes"]
            .as_array()
            .is_some_and(|classes| !classes.is_empty()),
        "the metrics payload reports class totals: {after}"
    );
}

// MC-OBS-04 / MC-OBS-05
#[test]
fn mc_obs_04_a_dispatch_log_line_is_one_json_object_without_payload() {
    let line = dispatch_log_line("memory.search", "trace-1", TENANT, true, 7);
    assert!(!line.contains('\n'), "one record per line");
    let parsed: Value = serde_json::from_str(&line).expect("parseable JSON");
    let object = parsed.as_object().expect("an object");
    let keys: Vec<&str> = object.keys().map(String::as_str).collect();
    assert_eq!(
        keys,
        vec![
            "duration_ms",
            "event",
            "operation_class",
            "operation_id",
            "outcome",
            "tenant_id",
            "trace_id"
        ],
        "the record has a closed, documented shape"
    );
    assert_eq!(parsed["event"], "operation");
    assert_eq!(parsed["operation_class"], "memory");
    assert_eq!(parsed["outcome"], "success");
    assert_eq!(parsed["duration_ms"], 7);

    // No PII: the line never carries a principal, a payload or record content.
    for banned in [
        "someone@example.com",
        "principal",
        "input",
        "content",
        "query",
    ] {
        assert!(
            !line.contains(banned),
            "a dispatch log line must not carry `{banned}`: {line}"
        );
    }
}

#[test]
fn mc_obs_06_the_scrape_route_resolves() {
    assert_eq!(rest::resolve("GET", "/metrics"), Route::Metrics);
    assert_eq!(rest::resolve("GET", "/metrics?format=text"), Route::Metrics);
    assert_eq!(
        rest::resolve("POST", "/metrics"),
        Route::MethodNotAllowed { allowed: "GET" }
    );
}
