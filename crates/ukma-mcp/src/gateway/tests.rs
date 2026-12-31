//! Gateway unit tests.
//!
//! Split out of `gateway.rs` to keep that module under the file-size ceiling
//! the architecture check enforces; the tests still see every private item
//! through `use super::*`.

use super::*;
use crate::context::OpContext;
use ukma_contracts::{RequestContext, ScopeRef};

fn request_context(operation: &str, scopes: Vec<String>) -> RequestEnvelope<Value> {
    RequestEnvelope {
        api_version: "1.2.3".into(),
        operation: operation.into(),
        context: RequestContext {
            request_id: "req-1".into(),
            trace_id: "trace-1".into(),
            scope: ScopeRef {
                tenant_id: "tenant-a".into(),
                project_id: "project-b".into(),
                repo_id: None,
                workspace_id: None,
                agent_id: None,
                session_id: None,
            },
            principal_id: "principal".into(),
            scopes,
            deadline_at: None,
            consistency: Consistency::Eventual,
            required_generation: None,
            snapshot_id: None,
            idempotency_key: None,
            expected_etag: None,
            delegation_token: None,
        },
        input: serde_json::json!({}),
    }
}

/// A gateway whose principal holds `scopes`.
///
/// The scope deny runs before every envelope rule, so a test that exercises
/// an idempotency/etag/partial rule has to satisfy it first — the gateway
/// default grants nothing.
fn gateway_granting(scopes: &[&str]) -> Gateway {
    Gateway::new().with_scope_resolver(Arc::new(StaticScopes::new().grant("principal", scopes)))
}

fn gateway_with(operation: &'static str, scopes: &[&str]) -> Gateway {
    let mut gateway = Gateway::new();
    gateway
        .register(
            operation,
            Arc::new(|_ctx: &OpContext, _input: &Value| {
                Ok(GatewayOutcome::data(serde_json::json!({"ok": true})))
            }),
        )
        .unwrap();
    let grants = StaticScopes::new().grant("principal", scopes);
    gateway.with_scope_resolver(Arc::new(grants))
}

/// The gateway's default scope resolver grants nothing: a host that never
/// installs one refuses every scoped operation, however the envelope is
/// written.
#[test]
fn the_default_scope_resolver_is_deny_by_default() {
    let mut gateway = Gateway::new();
    gateway
        .register(
            "code.get_symbol",
            Arc::new(|_ctx, _input| Ok(GatewayOutcome::data(serde_json::json!({})))),
        )
        .unwrap();
    let response = gateway.dispatch(request_context("code.get_symbol", vec!["code:read".into()]));
    assert_eq!(response.status, ResponseStatus::Error);
    assert_eq!(response.error.unwrap().code, "FORBIDDEN");

    // The named local-trusted profile is the explicit opt-in.
    let trusted = local_trusted(gateway);
    let response = trusted.dispatch(request_context("code.get_symbol", vec!["code:read".into()]));
    assert_eq!(response.status, ResponseStatus::Ok);
}

#[test]
fn registration_rejects_unknown_operations_and_duplicates() {
    let mut gateway = Gateway::new();
    let handler: Handler = Arc::new(|_ctx, _input| Ok(GatewayOutcome::data(serde_json::json!({}))));
    assert!(gateway.register("nope.operation", handler.clone()).is_err());
    gateway
        .register("code.get_symbol", handler.clone())
        .unwrap();
    assert!(gateway.register("code.get_symbol", handler).is_err());
    assert!(gateway.is_registered("code.get_symbol"));
    assert_eq!(gateway.registered(), vec!["code.get_symbol"]);
    assert!(gateway.unhandled().contains(&"memory.search"));
}

/// RM-E3: a delegation token is verified (expiry, tenant, scope subset)
/// and attenuates the granted scopes — an expired token never rides
/// through unverified.
#[test]
fn a_delegation_token_is_verified_and_attenuates_the_scopes() {
    fn token(tenant: &str, scopes: &[&str], expires_at: i64) -> String {
        ukma_security::delegation::DelegationToken {
            tenant_id: tenant.to_string(),
            principal_id: "user:sub-agent".to_string(),
            scopes: scopes.iter().map(|scope| (*scope).to_string()).collect(),
            expires_at,
        }
        .encode()
    }
    let gateway = gateway_with("code.get_symbol", &["code:read", "memory:write"])
        .with_clock(Arc::new(FixedClock::new(1_000)));

    // A valid token narrowing the scopes still serves the call.
    let mut request = request_context("code.get_symbol", vec!["code:read".into()]);
    request.context.delegation_token = Some(token("tenant-a", &["code:read"], 2_000));
    assert_eq!(gateway.dispatch(request).status, ResponseStatus::Ok);

    // An expired token is DELEGATION_EXPIRED.
    let mut request = request_context("code.get_symbol", vec!["code:read".into()]);
    request.context.delegation_token = Some(token("tenant-a", &["code:read"], 1_000));
    let error = gateway.dispatch(request).error.expect("expired");
    assert_eq!(error.code, "DELEGATION_EXPIRED");

    // A token minted for another tenant is refused.
    let mut request = request_context("code.get_symbol", vec!["code:read".into()]);
    request.context.delegation_token = Some(token("tenant-z", &["code:read"], 2_000));
    assert_eq!(
        gateway.dispatch(request).error.expect("foreign").code,
        "FORBIDDEN"
    );

    // A token claiming a scope the delegator does not hold is refused.
    let mut request = request_context("code.get_symbol", vec!["code:read".into()]);
    request.context.delegation_token =
        Some(token("tenant-a", &["code:read", "system:manage"], 2_000));
    assert_eq!(
        gateway.dispatch(request).error.expect("escalation").code,
        "FORBIDDEN"
    );

    // Attenuation: a token without the operation's scope cannot run it.
    let mut request = request_context("code.get_symbol", vec!["code:read".into()]);
    request.context.delegation_token = Some(token("tenant-a", &["memory:write"], 2_000));
    assert_eq!(
        gateway.dispatch(request).error.expect("attenuated").code,
        "FORBIDDEN"
    );

    // A malformed token is a named refusal, never a panic or a default.
    let mut request = request_context("code.get_symbol", vec!["code:read".into()]);
    request.context.delegation_token = Some("not-a-token".into());
    assert_eq!(
        gateway.dispatch(request).error.expect("malformed").code,
        "INVALID_ARGUMENT"
    );
}

#[test]
fn dispatch_validates_the_api_version_and_operation() {
    let gateway = gateway_with("code.get_symbol", &["code:read"]);
    let mut request = request_context("code.get_symbol", vec!["code:read".into()]);
    request.api_version = "0.9.0".into();
    let response = gateway.dispatch(request);
    assert_eq!(response.status, ResponseStatus::Error);
    assert_eq!(response.error.unwrap().code, "INVALID_SCHEMA");

    let response = gateway.dispatch(request_context("code.nope", vec![]));
    assert_eq!(response.error.unwrap().code, "INVALID_SCHEMA");
}

#[test]
fn dispatch_denies_a_missing_scope_and_warns_about_expectations() {
    let denied = gateway_with("code.get_symbol", &[]);
    let response = denied.dispatch(request_context("code.get_symbol", vec![]));
    assert_eq!(response.error.unwrap().code, "FORBIDDEN");

    let gateway = gateway_with("code.get_symbol", &["code:read"]);
    let mut request = request_context(
        "code.get_symbol",
        vec!["code:read".into(), "code:write".into()],
    );
    request.context.request_id = "req-2".into();
    let response = gateway.dispatch(request);
    assert_eq!(response.status, ResponseStatus::Ok);
    assert!(response
        .warnings
        .iter()
        .any(|warning| warning.contains("code:write")));
}

/// RM-A4: a registered operation is accounted under its own registry id.
#[test]
fn a_known_operation_is_accounted_under_its_registry_id() {
    let gateway = gateway_with("code.get_symbol", &["code:read"]);
    let response = gateway.dispatch(request_context("code.get_symbol", vec!["code:read".into()]));
    assert_eq!(response.status, ResponseStatus::Ok);
    let snapshot = gateway.metrics.snapshot();
    assert_eq!(snapshot.len(), 1);
    assert_eq!(snapshot[0].operation_id, "code.get_symbol");
    assert_eq!(snapshot[0].success, 1);
}

/// RM-A4 (negative): an operation the registry does not declare cannot mint
/// its own counter, duration series or log line.
#[test]
fn an_unknown_operation_cannot_mint_a_metrics_series() {
    let gateway = gateway_with("code.get_symbol", &["code:read"]);
    for probe in ["code.nope", "memory.search_", "../etc/passwd"] {
        let mut request = request_context("code.get_symbol", vec!["code:read".into()]);
        request.operation = probe.to_string();
        let response = gateway.dispatch(request);
        assert_eq!(response.status, ResponseStatus::Error, "{probe}");
    }
    let counters: Vec<String> = gateway
        .metrics
        .snapshot()
        .into_iter()
        .map(|row| row.operation_id)
        .collect();
    assert_eq!(
        counters,
        vec![UNKNOWN_OPERATION.to_string()],
        "three probes must share one bucket, not open three series"
    );
    let durations: Vec<String> = gateway
        .metrics
        .duration_snapshot()
        .into_iter()
        .map(|row| row.0)
        .collect();
    assert_eq!(durations, vec![UNKNOWN_OPERATION.to_string()]);
}

/// RM-A4 (authorization): a refused call is still accounted — under its own
/// registry id, not the unknown bucket.
#[test]
fn a_denied_call_is_still_accounted_under_its_own_id() {
    let gateway = gateway_with("code.get_symbol", &[]);
    let response = gateway.dispatch(request_context("code.get_symbol", vec![]));
    assert_eq!(response.error.unwrap().code, "FORBIDDEN");
    let snapshot = gateway.metrics.snapshot();
    assert_eq!(snapshot[0].operation_id, "code.get_symbol");
    assert_eq!(snapshot[0].failure, 1);
}

/// RM-A4 (failure): an oversized operation name is still one `unknown`
/// label, and the dispatch log line does not grow with the envelope.
#[test]
fn an_oversized_operation_name_collapses_to_the_unknown_label() {
    let gateway = gateway_with("code.get_symbol", &["code:read"]);
    let mut request = request_context("code.get_symbol", vec!["code:read".into()]);
    request.operation = "x".repeat(100_000);
    request.context.trace_id = "t".repeat(10_000);
    request.context.scope.tenant_id = "n".repeat(10_000);
    let response = gateway.dispatch(request);
    assert_eq!(response.status, ResponseStatus::Error);
    assert_eq!(
        gateway.metrics.snapshot()[0].operation_id,
        UNKNOWN_OPERATION
    );
    // The whole exposition stays small: the label is bounded, not the input.
    assert!(gateway.metrics.prometheus_text().len() < 4_000);
}

/// RM-A4: the log line bounds the identifiers it repeats off the envelope.
#[test]
fn a_dispatch_log_line_bounds_the_envelope_identifiers() {
    let long = "x".repeat(1_000);
    let line = dispatch_log_line(UNKNOWN_OPERATION, &long, &long, false, 1);
    assert!(
        line.len() < 1_000,
        "the log line grew with the envelope: {} bytes",
        line.len()
    );
    assert!(line.contains('…'), "the truncation is visible: {line}");
    // Short ids are untouched, character for character.
    let short = dispatch_log_line("memory.search", "trace-1", "tenant-a", true, 3);
    assert!(short.contains("\"trace_id\":\"trace-1\""), "{short}");
    assert!(short.contains("\"tenant_id\":\"tenant-a\""), "{short}");
}

#[test]
fn dispatch_requires_idempotency_and_etag_where_declared() {
    let mut gateway = gateway_granting(&["memory:write"]);
    gateway
        .register(
            "memory.store_episode",
            Arc::new(|_ctx, _input| Ok(GatewayOutcome::data(serde_json::json!({})))),
        )
        .unwrap();
    let response = gateway.dispatch(request_context(
        "memory.store_episode",
        vec!["memory:write".into()],
    ));
    assert_eq!(response.error.unwrap().code, "INVALID_SCHEMA");

    let mut request = request_context("memory.store_episode", vec!["memory:write".into()]);
    request.context.idempotency_key = Some("idem-1".into());
    assert_eq!(gateway.dispatch(request).status, ResponseStatus::Ok);

    let mut gateway = gateway_granting(&["memory:write"]);
    gateway
        .register(
            "memory.update_revision",
            Arc::new(|_ctx, _input| Ok(GatewayOutcome::data(serde_json::json!({})))),
        )
        .unwrap();
    let response = gateway.dispatch(request_context(
        "memory.update_revision",
        vec!["memory:write".into()],
    ));
    assert_eq!(response.error.unwrap().code, "INVALID_SCHEMA");

    // An inline expected_etag satisfies the concurrency requirement.
    let mut request = request_context("memory.update_revision", vec!["memory:write".into()]);
    request.context.idempotency_key = Some("idem-2".into());
    request.input = serde_json::json!({"expected_etag": "\"abc\""});
    assert_eq!(gateway.dispatch(request).status, ResponseStatus::Ok);
}

#[test]
fn dispatch_enforces_deadlines_and_input_limits() {
    let gateway = gateway_with("code.get_symbol", &["code:read"]).with_clock(Arc::new(
        FixedClock::new(parse_instant("2026-10-25T00:00:00Z").unwrap()),
    ));
    let mut request = request_context("code.get_symbol", vec!["code:read".into()]);
    request.context.deadline_at = Some("2026-10-24T00:00:00Z".into());
    assert_eq!(request.context.scopes.len(), 1);
    let response = gateway.dispatch(request);
    assert_eq!(response.error.unwrap().code, "TIMEOUT");

    let mut request = request_context("code.get_symbol", vec!["code:read".into()]);
    request.context.deadline_at = Some("not-a-time".into());
    assert_eq!(
        gateway.dispatch(request).error.unwrap().code,
        "INVALID_SCHEMA"
    );

    let small = gateway_with("code.get_symbol", &["code:read"]).with_max_input_bytes(1);
    let response = small.dispatch(request_context("code.get_symbol", vec!["code:read".into()]));
    assert_eq!(response.error.unwrap().code, "INVALID_SCHEMA");
}

#[test]
fn snapshot_consistency_without_a_generation_is_refused() {
    let gateway = gateway_with("code.get_symbol", &["code:read"]);
    let mut request = request_context("code.get_symbol", vec!["code:read".into()]);
    request.context.consistency = Consistency::Snapshot;
    assert_eq!(
        gateway.dispatch(request).error.unwrap().code,
        "INVALID_SCHEMA"
    );
}

/// RM-E4: a snapshot-pinned read is refused with a named code — it is
/// never silently answered from the latest state.
#[test]
fn a_snapshot_pinned_read_is_refused_with_a_named_code() {
    let gateway = gateway_with("code.get_symbol", &["code:read"]);
    let mut request = request_context("code.get_symbol", vec!["code:read".into()]);
    request.context.snapshot_id = Some("snap-1".into());
    let response = gateway.dispatch(request);
    let error = response.error.expect("the snapshot read is refused");
    assert_eq!(error.code, "CONSISTENCY_UNSUPPORTED");
    assert!(!error.retryable, "a retry with the same field cannot help");

    // A read without the field is served as before.
    let plain = gateway.dispatch(request_context("code.get_symbol", vec!["code:read".into()]));
    assert_eq!(plain.status, ResponseStatus::Ok);
}

#[test]
fn the_index_generation_is_reported_and_enforced_on_strict_reads() {
    let gateway = gateway_with("code.get_symbol", &["code:read"])
        .with_generation_source(Arc::new(|| "7".to_string()));

    // A plain read names the generation it was computed at.
    let response = gateway.dispatch(request_context("code.get_symbol", vec!["code:read".into()]));
    assert_eq!(response.status, ResponseStatus::Ok);
    assert_eq!(response.index_generation.as_deref(), Some("7"));

    // A strict read naming the observed generation is served.
    let mut strict = request_context("code.get_symbol", vec!["code:read".into()]);
    strict.context.consistency = Consistency::Snapshot;
    strict.context.required_generation = Some("7".into());
    let response = gateway.dispatch(strict);
    assert_eq!(response.status, ResponseStatus::Ok);
    assert_eq!(response.index_generation.as_deref(), Some("7"));

    // A strict read naming a different generation is refused, and the
    // observed generation still travels back for the retry.
    let mut stale = request_context("code.get_symbol", vec!["code:read".into()]);
    stale.context.consistency = Consistency::Snapshot;
    stale.context.required_generation = Some("6".into());
    let response = gateway.dispatch(stale);
    assert_eq!(response.status, ResponseStatus::Error);
    let error = response.error.as_ref().unwrap();
    assert_eq!(error.code, "INDEX_STALE");
    assert!(error.retryable);
    assert_eq!(response.index_generation.as_deref(), Some("7"));
}

/// An error envelope echoes the request's api_version instead of a
/// hard-coded one.
#[test]
fn a_failure_echoes_the_request_api_version() {
    let gateway = gateway_with("code.get_symbol", &[]);
    let mut request = request_context("code.get_symbol", vec![]);
    request.api_version = "1.9.9".into();
    let response = gateway.dispatch(request);
    assert_eq!(response.status, ResponseStatus::Error);
    assert_eq!(response.api_version, "1.9.9");

    let response = gateway.dispatch(request_context("code.nope", vec![]));
    assert_eq!(response.error.unwrap().code, "INVALID_SCHEMA");
    assert_eq!(response.api_version, "1.2.3", "the request's own version");
}

/// The namespace ACL is keyed on `uri`: a request without one is a schema
/// error, never a bare NOT_FOUND that an ACL refusal could be mistaken for.
#[test]
fn a_namespace_read_without_a_uri_is_a_schema_error() {
    let gateway = gateway_with("system.namespace_ls", &["system:read"]);
    let response = gateway.dispatch(request_context(
        "system.namespace_ls",
        vec!["system:read".into()],
    ));
    let error = response.error.as_ref().unwrap();
    assert_eq!(error.code, "INVALID_SCHEMA");
    assert!(
        error.safe_message.contains("uri"),
        "the message names the missing field: {}",
        error.safe_message
    );

    // With a uri the read reaches the handler.
    let mut request = request_context("system.namespace_ls", vec!["system:read".into()]);
    request.input = serde_json::json!({"uri": "ukma://tenant-a/project-b/"});
    assert_eq!(gateway.dispatch(request).status, ResponseStatus::Ok);
}

#[test]
fn an_undeclared_error_code_is_normalised_with_a_warning() {
    let mut gateway = gateway_granting(&["code:read"]);
    gateway
        .register(
            "code.get_symbol",
            Arc::new(|_ctx, _input| Err(GatewayError::new("MADE_UP_CODE", "boom", false))),
        )
        .unwrap();
    let response = gateway.dispatch(request_context("code.get_symbol", vec!["code:read".into()]));
    assert_eq!(response.error.as_ref().unwrap().code, "INTERNAL");
    assert!(response
        .warnings
        .iter()
        .any(|warning| warning.contains("MADE_UP_CODE")));
}

/// RM-E2: the declared consistency modes are enforced, not merely
/// advertised. Today every registry operation declares all four modes, so
/// the negative path is pinned on a narrowed spec.
#[test]
fn a_consistency_mode_the_spec_does_not_declare_is_unsupported() {
    let mut spec = *spec_of("code.get_symbol").expect("registered");
    spec.consistency_modes = &["eventual"];
    assert!(consistency_supported(&spec, &Consistency::Eventual));
    assert!(!consistency_supported(&spec, &Consistency::ReadYourWrites));

    let gateway = gateway_with("code.get_symbol", &["code:read"]);
    let mut request = request_context("code.get_symbol", vec!["code:read".into()]);
    request.context.consistency = Consistency::ReadYourWrites;
    let ctx = OpContext::from_request(&request.context, vec!["code:read".into()]);
    let error = gateway
        .request_gate()
        .verify("code.get_symbol", &spec, &ctx, &serde_json::json!({}))
        .expect_err("an undeclared consistency mode is refused");
    assert_eq!(error.code, "CONSISTENCY_UNSUPPORTED");
    assert!(!error.retryable);
}

/// RM-E2 authorization ordering: the ACL refusal comes before the
/// consistency check (a scope refusal is the more fundamental one).
#[test]
fn the_scope_check_runs_before_the_consistency_check() {
    let mut spec = *spec_of("code.get_symbol").expect("registered");
    spec.consistency_modes = &["eventual"];
    let gateway = gateway_with("code.get_symbol", &["code:read"]);
    let mut request = request_context("code.get_symbol", vec![]);
    request.context.consistency = Consistency::StrictGeneration;
    let ctx = OpContext::from_request(&request.context, vec![]);
    let error = gateway
        .request_gate()
        .verify("code.get_symbol", &spec, &ctx, &serde_json::json!({}))
        .expect_err("refused");
    assert_eq!(error.code, "FORBIDDEN", "the ACL check runs first");
}

/// RM-E2(b): a spec that declares `etag_matches` requires the call to name
/// the etag — independent of the `expected_etag` concurrency class.
#[test]
fn an_etag_matches_precondition_requires_an_expected_etag() {
    let mut spec = *spec_of("code.get_symbol").expect("registered");
    spec.preconditions = &["authorized_scope", "etag_matches"];
    spec.concurrency = Concurrency::NotApplicable;
    let gateway = gateway_with("code.get_symbol", &["code:read"]);
    let ctx = OpContext::from_request(
        &request_context("code.get_symbol", vec!["code:read".into()]).context,
        vec!["code:read".into()],
    );
    let error = gateway
        .request_gate()
        .verify("code.get_symbol", &spec, &ctx, &serde_json::json!({}))
        .expect_err("etag_matches without an etag is refused");
    assert_eq!(error.code, "INVALID_SCHEMA");
    // Naming the etag in the input satisfies the precondition.
    gateway
        .request_gate()
        .verify(
            "code.get_symbol",
            &spec,
            &ctx,
            &serde_json::json!({"expected_etag": "\"v1\""}),
        )
        .expect("an inline etag satisfies etag_matches");
}

/// RM-E6: the wire `retryable` is the contract's answer for the emitted
/// code — a normalised code does not keep the handler's own flag.
#[test]
fn the_retry_flag_follows_the_contract_for_the_emitted_code() {
    let mut gateway = gateway_granting(&["code:read"]);
    gateway
        .register(
            "code.get_symbol",
            Arc::new(|_ctx, _input| Err(GatewayError::new("MADE_UP_CODE", "boom", false))),
        )
        .unwrap();
    let response = gateway.dispatch(request_context("code.get_symbol", vec!["code:read".into()]));
    let error = response.error.expect("the handler failed");
    assert_eq!(error.code, "INTERNAL", "an undeclared code is normalised");
    assert_eq!(
        error.retryable,
        ukma_contracts::generated::errors::is_retryable("INTERNAL"),
        "the flag is the registry's for the emitted code"
    );
    assert!(error.retryable, "INTERNAL is retryable in the registry");
}

#[test]
fn a_partial_outcome_sets_the_partial_status() {
    let mut gateway = gateway_granting(&["code:read"]);
    gateway
        .register(
            "code.get_symbol",
            Arc::new(|_ctx, _input| {
                Ok(GatewayOutcome::partial(
                    serde_json::json!({"ok": true}),
                    "lexical",
                    "MODEL_UNAVAILABLE",
                    "no embedding model",
                ))
            }),
        )
        .unwrap();
    let response = gateway.dispatch(request_context("code.get_symbol", vec!["code:read".into()]));
    assert_eq!(response.status, ResponseStatus::Partial);
    assert_eq!(response.partial_reasons.len(), 1);
    assert_eq!(response.freshness, Freshness::Stale);
}

/// RM-F2: the id index answers exactly what the linear registry scan did,
/// an unknown id is still `None`, and a duplicate id fails at build time.
#[test]
fn the_operation_index_matches_the_registry_table() {
    for spec in OPERATIONS {
        let found = spec_of(spec.operation_id).expect("registered id is found");
        assert_eq!(found.operation_id, spec.operation_id);
        assert_eq!(found.api_major, spec.api_major);
        assert_eq!(found.server_method, spec.server_method);
    }
    assert!(spec_of("no.such.operation").is_none());

    // A table carrying one id twice is a build failure, not last-one-wins.
    let duplicate: &'static [OperationSpec] = Box::leak(Box::new([
        *spec_of("code.get_symbol").expect("registered"),
        *spec_of("code.get_symbol").expect("registered"),
    ]));
    assert!(
        std::panic::catch_unwind(|| operation_index_from(duplicate)).is_err(),
        "a duplicate operation id must fail the build of the index"
    );
}

/// RM-F3: `decode` borrows the input value (no deep clone) and keeps the
/// exact error behaviour for missing, unknown and mistyped fields.
#[test]
fn decode_reads_nested_input_without_cloning() {
    #[derive(Debug, PartialEq, serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Decoded {
        name: String,
        items: Vec<u32>,
        nested: Nested,
    }
    #[derive(Debug, PartialEq, serde::Deserialize)]
    struct Nested {
        flag: bool,
    }

    let value = serde_json::json!({
        "name": "x",
        "items": [1, 2, 3],
        "nested": {"flag": true}
    });
    let decoded: Decoded = decode(&value).expect("decodes");
    assert_eq!(decoded.name, "x");
    assert_eq!(decoded.items, vec![1, 2, 3]);
    assert!(decoded.nested.flag);
    // The input is only borrowed: it is still intact after the decode.
    assert_eq!(value["name"], "x");

    let missing = serde_json::json!({"items": [], "nested": {"flag": false}});
    assert_eq!(
        decode::<Decoded>(&missing).unwrap_err().code,
        "INVALID_SCHEMA"
    );
    let unknown = serde_json::json!({
        "name": "x",
        "items": [],
        "nested": {"flag": true},
        "extra": 1
    });
    assert_eq!(
        decode::<Decoded>(&unknown).unwrap_err().code,
        "INVALID_SCHEMA"
    );
    let wrong = serde_json::json!({
        "name": "x",
        "items": "nope",
        "nested": {"flag": true}
    });
    assert_eq!(
        decode::<Decoded>(&wrong).unwrap_err().code,
        "INVALID_SCHEMA"
    );
}

#[test]
fn typed_helpers_decode_and_encode() {
    let ctx = OpContext::from_request(
        &request_context("code.get_symbol", vec!["code:read".into()]).context,
        vec!["code:read".into()],
    );
    let outcome = typed(&ctx, &serde_json::json!(3), |_rc, input: u32| Ok(input * 2)).unwrap();
    assert_eq!(outcome.data, serde_json::json!(6));
    assert!(typed(&ctx, &serde_json::json!("x"), |_rc, input: u32| Ok(input)).is_err());
}

#[test]
fn typed_promotes_an_inline_expected_etag_into_the_context() {
    let ctx = OpContext::from_request(
        &request_context("code.get_symbol", vec!["code:read".into()]).context,
        vec!["code:read".into()],
    );
    // An inline etag (none in the envelope context) must reach the
    // service: the value the caller sent is the value that is
    // validated.
    let outcome = typed(
        &ctx,
        &serde_json::json!({"expected_etag": "\"job-1-v3\""}),
        |rc, _input: serde_json::Value| Ok(serde_json::json!(rc.expected_etag)),
    )
    .unwrap();
    assert_eq!(outcome.data, serde_json::json!(Some("\"job-1-v3\"")));
    // An envelope-context etag wins over the inline one.
    let mut envelope = request_context("code.get_symbol", vec!["code:read".into()]);
    envelope.context.expected_etag = Some("\"from-context\"".into());
    let ctx2 = OpContext::from_request(&envelope.context, vec!["code:read".into()]);
    let outcome = typed(
        &ctx2,
        &serde_json::json!({"expected_etag": "\"inline\""}),
        |rc, _input: serde_json::Value| Ok(serde_json::json!(rc.expected_etag)),
    )
    .unwrap();
    assert_eq!(outcome.data, serde_json::json!(Some("\"from-context\"")));
    // A blank inline etag neither satisfies nor reaches the check.
    let outcome = typed(
        &ctx,
        &serde_json::json!({"expected_etag": "   "}),
        |rc, _input: serde_json::Value| Ok(serde_json::json!(rc.expected_etag)),
    )
    .unwrap();
    assert_eq!(outcome.data, serde_json::json!(Option::<String>::None));
}

#[test]
fn rfc3339_offsets_are_honoured_and_naive_instants_rejected() {
    // 2026-01-01T00:00:00Z == 1767225600.
    assert_eq!(parse_instant("2026-01-01T00:00:00Z"), Some(1_767_225_600));
    // The same instant written with a numeric offset.
    assert_eq!(
        parse_instant("2026-01-01T02:00:00+02:00"),
        Some(1_767_225_600)
    );
    assert_eq!(
        parse_instant("2025-12-31T19:00:00-05:00"),
        Some(1_767_225_600)
    );
    // Fractional seconds are truncated.
    assert_eq!(
        parse_instant("2026-01-01T00:00:00.500Z"),
        Some(1_767_225_600)
    );
    // A naive instant is not RFC 3339: it is refused, not read as UTC.
    assert!(parse_instant("2026-01-01T00:00:00").is_none());
    // Out-of-range fields are refused.
    assert!(parse_instant("2026-13-01T00:00:00Z").is_none());
    assert!(parse_instant("2026-01-01T24:00:00Z").is_none());
}

/// OP-A2: a lock poisoned by a panicking holder does not take the gateway down
/// — the next dispatch still answers, and the recovery is reported in the
/// envelope's `warnings` (never hidden, never a new wire field).
#[test]
fn a_recovered_lock_is_reported_in_the_warnings_not_a_panic() {
    let gateway = Arc::new(gateway_with("code.get_symbol", &["code:read"]));

    // A holder panics while holding the metrics counter lock.
    let held = Arc::clone(&gateway);
    let panicked = std::thread::spawn(move || {
        let _guard = held.metrics.counters.lock().expect("first lock");
        panic!("the holder panics on purpose");
    })
    .join();
    assert!(panicked.is_err(), "the holder must have panicked");

    // The dispatch still works (the lock is recovered, not refused) ...
    let response = gateway.dispatch(request_context("code.get_symbol", vec!["code:read".into()]));
    assert_eq!(
        response.status,
        ResponseStatus::Ok,
        "a poisoned lock must not fail the dispatch: {:?}",
        response.error
    );
    // ... and the recovery is surfaced to the caller.
    assert!(
        response
            .warnings
            .iter()
            .any(|warning| warning == ukma_types::lock::POISON_RECOVERED),
        "the recovery must be reported in the warnings: {:?}",
        response.warnings
    );
    // The incident is counted once, so the following dispatch is clean again.
    let before = ukma_types::lock::poison_recovered_count();
    let next = gateway.dispatch(request_context("code.get_symbol", vec!["code:read".into()]));
    assert_eq!(next.status, ResponseStatus::Ok);
    assert!(
        next.warnings.is_empty(),
        "the poison was cleared, so the next dispatch has nothing to report: {:?}",
        next.warnings
    );
    assert_eq!(
        ukma_types::lock::poison_recovered_count(),
        before,
        "no further recovery happened"
    );
}
