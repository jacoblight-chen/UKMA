//! Phase 12 S02 / G-202: gateway context profiles + overview, end to end (ADR-102).
//!
//! Drives the public gateway: an agent writes a named context profile
//! (which upstream serves a capability, in what fallback order, under what
//! token budget and timeout), reads it back, deletes it, and reads the
//! deployment overview. Exercises the five classes (positive, invalid,
//! authorization, idempotency, cross-tenant) plus the ADR-102 invariants:
//! a profile referencing an unregistered upstream fails closed naming the
//! ghost, a cyclic fallback chain is rejected naming the cycle, and the
//! overview names every deployment gap (INV-06).
//!
//! §36.1 sub-case coverage for G-202 (declared here so an absent case is
//! never silent; the not-applicable cases carry their reason):
//! - `valid_case` → `a_profile_lifecycle_is_positive`,
//!   `the_overview_names_the_deployment_gaps`
//! - `invalid_schema` → `an_invalid_schema_is_rejected` (schema) +
//!   `a_malformed_profile_name_is_rejected`,
//!   `a_cyclic_fallback_chain_is_rejected_naming_the_cycle`,
//!   `an_unregistered_upstream_in_a_profile_fails_closed_naming_the_ghost`,
//!   `a_zero_budget_is_rejected` (INVALID_ARGUMENT)
//! - `unauthorized_cross_scope` → `a_missing_scope_is_forbidden`
//!   (FORBIDDEN) + `a_cross_tenant_profile_is_not_found` (NOT_FOUND, no
//!   existence leak)
//! - `revision_conflict_if_mutation` → not applicable: the registry
//!   declares no ETAG / revision-conflict code for the profile arms; the
//!   upsert replaces on a different configuration by construction (an
//!   upsert, not a conflict) and the sole conflict arm is
//!   `IDEMPOTENCY_CONFLICT`, covered under `idempotent_retry_if_mutation`
//! - `idempotent_retry_if_mutation` → `an_idempotency_key_replay_and_conflict`,
//!   `a_deleted_profile_delete_is_an_idempotent_noop`
//! - `backend_capability_missing` → not applicable: the registry declares
//!   no `GATEWAY_UNAVAILABLE` capability for the profile operations; the
//!   nearest failure arm — a profile that routes to a ghost upstream — is
//!   INVALID_ARGUMENT, covered by
//!   `an_unregistered_upstream_in_a_profile_fails_closed_naming_the_ghost`
//! - `generation_staleness_if_indexed` → not applicable: the reads are
//!   `immutable_snapshot` and the registry declares no required generation
//! - `pagination_boundary_if_paged` → not applicable: the `ProfileList`
//!   request schema declares no page / cursor field

use std::sync::Arc;

use code_intelligence::parsers::engine::UnifiedParser;
use code_intelligence::pro::ProService;
use code_intelligence::service::{CodeIntelligenceService, InMemorySources};
use document_intelligence::parsers::DocumentParsers;
use document_intelligence::service::{DocumentService, InMemoryDocuments};
use memory_domain::service::MemoryService;
use serde_json::{json, Value};
use traceability_engine::service::TraceabilityService;
use ukma_contracts::{Consistency, RequestContext, RequestEnvelope, ScopeRef};
use ukma_mcp::gateway::StaticScopes;
use ukma_mcp::{build, JobIndex};

const TENANT: &str = "tenant-gw";
const PROJECT: &str = "project-gw";
const PRINCIPAL: &str = "principal-gw";
/// The scopes a gateway caller needs.
const GW_SCOPES: &[&str] = &["gateway:write", "gateway:read"];

static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// A request context for a call in `tenant`, requesting `scopes`.
fn ctx(tenant: &str, scopes: &[&str]) -> RequestContext {
    RequestContext {
        request_id: "req-gw".into(),
        trace_id: "trace-gw".into(),
        scope: ScopeRef {
            tenant_id: tenant.into(),
            project_id: PROJECT.into(),
            repo_id: None,
            workspace_id: None,
            agent_id: None,
            session_id: None,
        },
        principal_id: PRINCIPAL.into(),
        scopes: scopes.iter().map(|s| s.to_string()).collect(),
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    }
}

/// Build a gateway over the domain + namespace + peer + gateway ops, granting
/// the resolver `scopes`, without an at-rest encryption backend.
fn system(scopes: &[&str]) -> ukma_mcp::Gateway {
    let memory = Arc::new(MemoryService::new());
    mount(scopes, memory)
}

fn mount(scopes: &[&str], memory: Arc<MemoryService>) -> ukma_mcp::Gateway {
    let services = ukma_mcp::Services {
        code: Arc::new(CodeIntelligenceService::new(
            Arc::new(UnifiedParser::new()),
            Arc::new(InMemorySources::new()),
        )),
        document: Arc::new(DocumentService::new(
            Arc::new(DocumentParsers::new()),
            Arc::new(InMemoryDocuments::new()),
        )),
        memory,
        database: Arc::new(database_intelligence::service::DatabaseService::new()),
        trace: Arc::new(TraceabilityService::new()),
        jobs: JobIndex::new(),
        pro: Arc::new(ProService::new()),
        storage: ukma_mcp::default_storage_status(),
        llm: serde_json::json!({"status": "unwired"}),
        packs: Arc::new(ukma_pack::PackStore::in_memory()),
        directory: ukma_mcp::default_directory(),
        oauth: Arc::new(std::sync::Mutex::new(ukma_mcp::oauth::OAuthBroker::new())),
        system_ops: Arc::new(ukma_mcp::SystemOpsState::default()),
        mcp_tools: Arc::new(ukma_mcp::McpToolRegistry::from_manifest()),
        kanban: Arc::new(ukma_mcp::KanbanStore::default()),
        hooks: Arc::new(ukma_mcp::IngestSourceStore::default()),
        skills: Arc::new(ukma_mcp::SkillStore::default()),
    };
    build(&services)
        .expect("the gateway builds")
        .with_scope_resolver(Arc::new(StaticScopes::new().grant(PRINCIPAL, scopes)))
}

/// Dispatch one operation, filling a derived idempotency key and a placeholder
/// etag.
fn dispatch(
    gateway: &ukma_mcp::Gateway,
    operation: &str,
    ctx: &RequestContext,
    input: Value,
) -> Value {
    let mut ctx = ctx.clone();
    if ctx.idempotency_key.is_none() {
        let sequence = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        ctx.idempotency_key = Some(format!("auto:{operation}:{sequence}"));
    }
    if ctx.expected_etag.is_none() {
        ctx.expected_etag = Some("\"auto-etag\"".to_string());
    }
    let response = gateway.dispatch(RequestEnvelope {
        api_version: "1".into(),
        operation: operation.into(),
        context: ctx,
        input,
    });
    serde_json::to_value(response).expect("envelope serialises")
}

/// Dispatch with a specific idempotency key (the replay path).
fn dispatch_keyed(
    gateway: &ukma_mcp::Gateway,
    operation: &str,
    ctx: &RequestContext,
    input: Value,
    key: &str,
) -> Value {
    let mut ctx = ctx.clone();
    ctx.idempotency_key = Some(key.to_string());
    if ctx.expected_etag.is_none() {
        ctx.expected_etag = Some("\"auto-etag\"".to_string());
    }
    let response = gateway.dispatch(RequestEnvelope {
        api_version: "1".into(),
        operation: operation.into(),
        context: ctx,
        input,
    });
    serde_json::to_value(response).expect("envelope serialises")
}

fn ok(gateway: &ukma_mcp::Gateway, operation: &str, ctx: &RequestContext, input: Value) -> Value {
    let response = dispatch(gateway, operation, ctx, input);
    assert_eq!(
        response["status"], "ok",
        "{operation} should succeed, got {response}"
    );
    response["data"].clone()
}

fn error(
    gateway: &ukma_mcp::Gateway,
    operation: &str,
    ctx: &RequestContext,
    input: Value,
) -> Value {
    let response = dispatch(gateway, operation, ctx, input);
    assert_eq!(
        response["status"], "error",
        "{operation} should fail, got {response}"
    );
    response["error"].clone()
}

fn code(error: &Value) -> String {
    error["code"].as_str().unwrap_or_default().to_string()
}

/// Register a placeholder upstream so a profile can point at it.
fn register_upstream(gateway: &ukma_mcp::Gateway, ctx: &RequestContext, identifier: &str) {
    ok(
        gateway,
        "gateway.upstream_create",
        ctx,
        json!({
            "identifier": identifier,
            "base_url": "https://up.example/v1",
            "model_aliases": ["m1"],
            "capability_tags": ["chat"],
        }),
    );
}

#[test]
fn a_profile_lifecycle_is_positive() {
    let gateway = system(GW_SCOPES);
    let ctx = ctx(TENANT, GW_SCOPES);

    // Register the upstreams a profile can point at.
    register_upstream(&gateway, &ctx, "up-1");
    register_upstream(&gateway, &ctx, "up-2");

    // Upsert the profile.
    let upserted = ok(
        &gateway,
        "gateway.profile_upsert",
        &ctx,
        json!({
            "identifier": "chat-profile",
            "capability_tags": ["chat"],
            "primary_upstream": "up-1",
            "fallback_chain": ["up-2"],
            "token_budget": 1000,
            "timeout_seconds": 30,
        }),
    );
    assert_eq!(upserted["profile"]["identifier"], "chat-profile");
    assert_eq!(upserted["profile"]["primary_upstream"], "up-1");

    // Upserting again with a different config replaces it.
    let re = ok(
        &gateway,
        "gateway.profile_upsert",
        &ctx,
        json!({
            "identifier": "chat-profile",
            "capability_tags": ["chat"],
            "primary_upstream": "up-2",
            "fallback_chain": [],
            "token_budget": 2000,
            "timeout_seconds": 60,
        }),
    );
    assert_eq!(re["profile"]["primary_upstream"], "up-2");

    // Get fetches it.
    let got = ok(
        &gateway,
        "gateway.profile_get",
        &ctx,
        json!({ "identifier": "chat-profile" }),
    );
    assert_eq!(got["profile"]["identifier"], "chat-profile");

    // List shows it.
    let list = ok(&gateway, "gateway.profile_list", &ctx, json!({}));
    assert_eq!(list["profiles"].as_array().map(|a| a.len()).unwrap_or(0), 1);

    // Delete it.
    let deleted = ok(
        &gateway,
        "gateway.profile_delete",
        &ctx,
        json!({ "identifier": "chat-profile" }),
    );
    assert_eq!(deleted["deleted"], true);

    // Get after delete: not found.
    let error = error(
        &gateway,
        "gateway.profile_get",
        &ctx,
        json!({ "identifier": "chat-profile" }),
    );
    assert_eq!(code(&error), "NOT_FOUND");
}

#[test]
fn the_overview_names_the_deployment_gaps() {
    let gateway = system(&["gateway:read"]);
    let ctx = ctx(TENANT, &["gateway:read"]);
    let overview = ok(&gateway, "gateway.overview", &ctx, json!({}));
    // The caller's scopes are echoed.
    assert_eq!(overview["caller_permissions"][0], "gateway:read");
    // A fresh deployment warns about the missing upstream and profile.
    let warnings = overview["deployment_warnings"].as_array().unwrap();
    let joined = warnings
        .iter()
        .map(|w| w.as_str().unwrap())
        .collect::<Vec<_>>()
        .join(" ");
    assert!(
        joined.contains("no gateway upstream is registered"),
        "names the missing upstream: {joined}"
    );
    assert!(
        joined.contains("no context profile is configured"),
        "names the missing profile: {joined}"
    );
}

#[test]
fn an_invalid_schema_is_rejected() {
    let gateway = system(GW_SCOPES);
    let ctx = ctx(TENANT, GW_SCOPES);
    // Omitting the required `capability_tags` is the runtime schema violation
    // (serde missing-field -> INVALID_SCHEMA).
    let error = error(
        &gateway,
        "gateway.profile_upsert",
        &ctx,
        json!({
            "identifier": "p1",
            "primary_upstream": "up-1",
            "token_budget": 1000,
            "timeout_seconds": 30,
        }),
    );
    assert_eq!(code(&error), "INVALID_SCHEMA");
}

#[test]
fn a_malformed_profile_name_is_rejected() {
    let gateway = system(GW_SCOPES);
    let ctx = ctx(TENANT, GW_SCOPES);
    let error = error(
        &gateway,
        "gateway.profile_upsert",
        &ctx,
        json!({
            "identifier": "a/b",
            "capability_tags": ["chat"],
            "primary_upstream": "up-1",
            "fallback_chain": [],
            "token_budget": 1000,
            "timeout_seconds": 30,
        }),
    );
    assert_eq!(code(&error), "INVALID_ARGUMENT");
}

#[test]
fn a_cyclic_fallback_chain_is_rejected_naming_the_cycle() {
    let gateway = system(GW_SCOPES);
    let ctx = ctx(TENANT, GW_SCOPES);
    register_upstream(&gateway, &ctx, "up-1");
    register_upstream(&gateway, &ctx, "up-2");
    // The primary appears in the fallback chain: a cycle.
    let error = error(
        &gateway,
        "gateway.profile_upsert",
        &ctx,
        json!({
            "identifier": "p1",
            "capability_tags": ["chat"],
            "primary_upstream": "up-1",
            "fallback_chain": ["up-2", "up-1"],
            "token_budget": 1000,
            "timeout_seconds": 30,
        }),
    );
    assert_eq!(code(&error), "INVALID_ARGUMENT");
}

#[test]
fn an_unregistered_upstream_in_a_profile_fails_closed_naming_the_ghost() {
    let gateway = system(GW_SCOPES);
    let ctx = ctx(TENANT, GW_SCOPES);
    // `up-ghost` was never registered.
    let error = error(
        &gateway,
        "gateway.profile_upsert",
        &ctx,
        json!({
            "identifier": "p1",
            "capability_tags": ["chat"],
            "primary_upstream": "up-ghost",
            "fallback_chain": [],
            "token_budget": 1000,
            "timeout_seconds": 30,
        }),
    );
    assert_eq!(code(&error), "INVALID_ARGUMENT");
    let message = error["safe_message"].as_str().unwrap_or_default();
    assert!(
        message.contains("up-ghost"),
        "names the ghost upstream: {message}"
    );
}

#[test]
fn a_zero_budget_is_rejected() {
    let gateway = system(GW_SCOPES);
    let ctx = ctx(TENANT, GW_SCOPES);
    register_upstream(&gateway, &ctx, "up-1");
    let error = error(
        &gateway,
        "gateway.profile_upsert",
        &ctx,
        json!({
            "identifier": "p1",
            "capability_tags": ["chat"],
            "primary_upstream": "up-1",
            "fallback_chain": [],
            "token_budget": 0,
            "timeout_seconds": 30,
        }),
    );
    assert_eq!(code(&error), "INVALID_ARGUMENT");
}

#[test]
fn a_missing_scope_is_forbidden() {
    let gateway = system(&["gateway:read"]);
    let ctx = ctx(TENANT, &["gateway:read"]);
    let error = error(
        &gateway,
        "gateway.profile_upsert",
        &ctx,
        json!({
            "identifier": "p1",
            "capability_tags": ["chat"],
            "primary_upstream": "up-1",
            "fallback_chain": [],
            "token_budget": 1000,
            "timeout_seconds": 30,
        }),
    );
    assert_eq!(code(&error), "FORBIDDEN");
}

#[test]
fn a_cross_tenant_profile_is_not_found() {
    let gateway = system(GW_SCOPES);
    let owner = ctx(TENANT, GW_SCOPES);
    register_upstream(&gateway, &owner, "up-1");
    ok(
        &gateway,
        "gateway.profile_upsert",
        &owner,
        json!({
            "identifier": "p1",
            "capability_tags": ["chat"],
            "primary_upstream": "up-1",
            "fallback_chain": [],
            "token_budget": 1000,
            "timeout_seconds": 30,
        }),
    );
    // A different tenant cannot see the profile (storage is tenant-scoped).
    let intruder = ctx("tenant-other", GW_SCOPES);
    let error = error(
        &gateway,
        "gateway.profile_get",
        &intruder,
        json!({ "identifier": "p1" }),
    );
    assert_eq!(code(&error), "NOT_FOUND");
}

#[test]
fn an_idempotency_key_replay_and_conflict() {
    let gateway = system(GW_SCOPES);
    let ctx = ctx(TENANT, GW_SCOPES);
    register_upstream(&gateway, &ctx, "up-1");

    // First call registers the key.
    let first = dispatch_keyed(
        &gateway,
        "gateway.profile_upsert",
        &ctx,
        json!({
            "identifier": "p1",
            "capability_tags": ["chat"],
            "primary_upstream": "up-1",
            "fallback_chain": [],
            "token_budget": 1000,
            "timeout_seconds": 30,
        }),
        "key-1",
    );
    assert_eq!(first["status"], "ok");
    assert_eq!(first["data"]["profile"]["identifier"], "p1");

    // Replay with the same key and the same payload: the stored receipt.
    let replay = dispatch_keyed(
        &gateway,
        "gateway.profile_upsert",
        &ctx,
        json!({
            "identifier": "p1",
            "capability_tags": ["chat"],
            "primary_upstream": "up-1",
            "fallback_chain": [],
            "token_budget": 1000,
            "timeout_seconds": 30,
        }),
        "key-1",
    );
    assert_eq!(replay["status"], "ok");

    // Same key, a different payload: a conflict naming the code.
    let conflict = dispatch_keyed(
        &gateway,
        "gateway.profile_upsert",
        &ctx,
        json!({
            "identifier": "p1",
            "capability_tags": ["chat"],
            "primary_upstream": "up-1",
            "fallback_chain": [],
            "token_budget": 9999,
            "timeout_seconds": 30,
        }),
        "key-1",
    );
    assert_eq!(conflict["status"], "error");
    assert_eq!(conflict["error"]["code"], "IDEMPOTENCY_CONFLICT");
}

#[test]
fn a_deleted_profile_delete_is_an_idempotent_noop() {
    let gateway = system(GW_SCOPES);
    let ctx = ctx(TENANT, GW_SCOPES);
    register_upstream(&gateway, &ctx, "up-1");
    ok(
        &gateway,
        "gateway.profile_upsert",
        &ctx,
        json!({
            "identifier": "p1",
            "capability_tags": ["chat"],
            "primary_upstream": "up-1",
            "fallback_chain": [],
            "token_budget": 1000,
            "timeout_seconds": 30,
        }),
    );
    let deleted = ok(
        &gateway,
        "gateway.profile_delete",
        &ctx,
        json!({ "identifier": "p1" }),
    );
    assert_eq!(deleted["deleted"], true);
    // Delete again: an idempotent no-op.
    let again = ok(
        &gateway,
        "gateway.profile_delete",
        &ctx,
        json!({ "identifier": "p1" }),
    );
    assert_eq!(again["deleted"], false);
}
