//! Phase 11 S09 / G-109: peer (agent-to-agent) sharing, end to end (ADR-097).
//!
//! Drives the public gateway: an agent shares a `ukma://` namespace resource
//! with another agent in the same tenant/project, exercising the five classes
//! (positive, invalid schema, authorization, version/CAS + idempotency,
//! cross-scope) plus the ADR-097 scenario (share → grantee read → grantee
//! write denied without `read_write` → revoke → grantee read denied). Read
//! visibility is asserted through the domain's `namespace_lookup`, which applies
//! the peer ACL filter (a denial returns `None` so existence is never leaked).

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

const TENANT: &str = "tenant-peer";
const PROJECT: &str = "project-peer";
const PRINCIPAL: &str = "principal-peer";
const A: &str = "agent-a";
const B: &str = "agent-b";
const C: &str = "agent-c";
/// A path owned by `A`, in the writable `memory` domain.
const PATH: &str = "ukma://t/p/memory/ent-peer";
/// The scopes a peer caller needs, plus the namespace write scope.
const PEER_SCOPES: &[&str] = &[
    "namespace:write",
    "peers:share",
    "peers:list",
    "peers:revoke",
    "peers:status",
];

static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// A request context for `agent` (or a tenant-shared call when `None`) in
/// `tenant`, requesting `scopes`.
fn ctx(agent: Option<&str>, tenant: &str, scopes: &[&str]) -> RequestContext {
    RequestContext {
        request_id: "req-peer".into(),
        trace_id: "trace-peer".into(),
        scope: ScopeRef {
            tenant_id: tenant.into(),
            project_id: PROJECT.into(),
            repo_id: None,
            workspace_id: None,
            agent_id: agent.map(str::to_string),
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

fn a(scopes: &[&str]) -> RequestContext {
    ctx(Some(A), TENANT, scopes)
}
fn b(scopes: &[&str]) -> RequestContext {
    ctx(Some(B), TENANT, scopes)
}

/// Build a gateway over the domain + namespace + peer ops, granting the
/// resolver `scopes`, and return the shared memory service so read visibility
/// can be asserted through `namespace_lookup`.
fn system(scopes: &[&str]) -> (ukma_mcp::Gateway, Arc<MemoryService>) {
    let memory = Arc::new(MemoryService::new());
    let services = ukma_mcp::Services {
        code: Arc::new(CodeIntelligenceService::new(
            Arc::new(UnifiedParser::new()),
            Arc::new(InMemorySources::new()),
        )),
        document: Arc::new(DocumentService::new(
            Arc::new(DocumentParsers::new()),
            Arc::new(InMemoryDocuments::new()),
        )),
        memory: Arc::clone(&memory),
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
    let gateway = build(&services).expect("the gateway builds");
    let gateway =
        gateway.with_scope_resolver(Arc::new(StaticScopes::new().grant(PRINCIPAL, scopes)));
    (gateway, memory)
}

/// Dispatch one operation, filling a derived idempotency key and a placeholder
/// etag (the domain's per-resource CAS reads the request payload, not the
/// context, so a placeholder here is honest).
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

/// Dispatch one operation with a specific idempotency key, to exercise the
/// idempotency-key replay path (the same key + same request replays).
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

fn ok_keyed(
    gateway: &ukma_mcp::Gateway,
    operation: &str,
    ctx: &RequestContext,
    input: Value,
    key: &str,
) -> Value {
    let response = dispatch_keyed(gateway, operation, ctx, input, key);
    assert_eq!(
        response["status"], "ok",
        "{operation} should succeed, got {response}"
    );
    response["data"].clone()
}

fn code(response: &Value) -> String {
    response["code"].as_str().unwrap_or("").to_string()
}

fn write_input(path: &str, entity_id: &str, content_ref: &str) -> Value {
    json!({
        "resource": { "path": path, "domain": "memory", "entity_id": entity_id },
        "content_ref": content_ref
    })
}

fn share_input(path: &str, entity_id: &str, grantee: &str, permission: &str) -> Value {
    json!({
        "resource": { "path": path, "domain": "memory", "entity_id": entity_id },
        "grantee_agent_id": grantee,
        "permission": permission
    })
}

fn revoke_input(grant_id: &str) -> Value {
    json!({ "grant_id": grant_id })
}

/// Read visibility through the domain's ACL filter (`None` when denied, so
/// existence is never leaked).
fn visible(memory: &MemoryService, ctx: &RequestContext, path: &str) -> bool {
    memory.namespace_lookup(ctx, path).is_some()
}

/// A (the owner) writes `path` so it has an owner, and returns the etag.
fn write_owned(gateway: &ukma_mcp::Gateway, path: &str) -> Value {
    ok(
        gateway,
        "namespace.write",
        &a(PEER_SCOPES),
        write_input(path, "ent-peer", "artifact:1"),
    )
}

// ---------------------------------------------------------------------------
// 1. positive: share → grantee read; idempotent re-share; status; list
// ---------------------------------------------------------------------------

#[test]
fn positive_share_grants_read_and_is_idempotent() {
    let (gateway, memory) = system(PEER_SCOPES);
    write_owned(&gateway, PATH);

    // First share (keyed): a fresh grant, and its idempotency key is recorded.
    let first = ok_keyed(
        &gateway,
        "peers.share",
        &a(PEER_SCOPES),
        share_input(PATH, "ent-peer", B, "read"),
        "share-1",
    );
    assert_eq!(first["grant"]["grantee_agent_id"], B);
    assert_eq!(first["grant"]["owner_agent_id"], A);
    assert_eq!(first["idempotent_replay"], false);

    // The grantee can now read the resource.
    assert!(
        visible(&memory, &b(PEER_SCOPES), PATH),
        "a read grant must make the resource visible to the grantee"
    );

    // Idempotency-key replay: the same key + the same request replays the grant.
    let replay = ok_keyed(
        &gateway,
        "peers.share",
        &a(PEER_SCOPES),
        share_input(PATH, "ent-peer", B, "read"),
        "share-1",
    );
    assert_eq!(
        replay["idempotent_replay"], true,
        "a same-key re-share must be an idempotent replay"
    );
    assert_eq!(
        replay["grant"]["grant_id"], first["grant"]["grant_id"],
        "a same-key re-share must return the same grant"
    );

    // Natural dedup: a fresh key re-sharing the same active permission is a
    // no-op that returns the same (deterministic) grant id.
    let noop = ok(
        &gateway,
        "peers.share",
        &a(PEER_SCOPES),
        share_input(PATH, "ent-peer", B, "read"),
    );
    assert_eq!(
        noop["grant"]["grant_id"], first["grant"]["grant_id"],
        "a fresh-key same-permission re-share must return the same grant"
    );
    assert_eq!(noop["idempotent_replay"], false);

    // The owner's view lists the grant.
    let list = ok(&gateway, "peers.list", &a(PEER_SCOPES), json!({}));
    assert!(
        list["grants"]
            .as_array()
            .unwrap()
            .iter()
            .any(|g| g["grant_id"] == first["grant"]["grant_id"]),
        "the owner's list must include the granted grant"
    );
}

#[test]
fn positive_status_reports_active_then_revoked() {
    let (gateway, _) = system(PEER_SCOPES);
    write_owned(&gateway, PATH);
    let share = ok(
        &gateway,
        "peers.share",
        &a(PEER_SCOPES),
        share_input(PATH, "ent-peer", B, "read"),
    );
    let grant_id = share["grant"]["grant_id"].as_str().unwrap().to_string();

    // Active before revoke.
    let active = ok(
        &gateway,
        "peers.status",
        &a(PEER_SCOPES),
        json!({ "grant_id": grant_id }),
    );
    assert_eq!(active["state"], "active");

    // Revoked after revoke.
    ok(
        &gateway,
        "peers.revoke",
        &a(PEER_SCOPES),
        revoke_input(&grant_id),
    );
    let revoked = ok(
        &gateway,
        "peers.status",
        &a(PEER_SCOPES),
        json!({ "grant_id": grant_id }),
    );
    assert_eq!(revoked["state"], "revoked");
}

#[test]
fn positive_a_tenant_shared_resource_is_readable_without_a_grant_but_cannot_be_shared() {
    let (gateway, memory) = system(PEER_SCOPES);
    // A tenant-shared write (no agent) → the resource has no owner.
    let path = "ukma://t/p/memory/ent-shared";
    ok(
        &gateway,
        "namespace.write",
        &ctx(None, TENANT, PEER_SCOPES),
        write_input(path, "ent-shared", "artifact:1"),
    );
    // Any agent in the tenant can read it without a grant.
    assert!(
        visible(&memory, &b(PEER_SCOPES), path),
        "an ownerless resource must be tenant-shared (readable)"
    );
    // But it cannot be shared (there is no owner to grant it).
    let response = error(
        &gateway,
        "peers.share",
        &a(PEER_SCOPES),
        share_input(path, "ent-shared", B, "read"),
    );
    assert_eq!(code(&response), "INVALID_ARGUMENT");
}

// ---------------------------------------------------------------------------
// 2. invalid schema
// ---------------------------------------------------------------------------

#[test]
fn negative_sharing_a_nonexistent_resource_is_not_found() {
    let (gateway, _) = system(PEER_SCOPES);
    let response = error(
        &gateway,
        "peers.share",
        &a(PEER_SCOPES),
        share_input("ukma://t/p/memory/ent-never", "ent-never", B, "read"),
    );
    assert_eq!(code(&response), "NOT_FOUND");
}

#[test]
fn negative_a_self_grant_is_rejected() {
    let (gateway, _) = system(PEER_SCOPES);
    write_owned(&gateway, PATH);
    let response = error(
        &gateway,
        "peers.share",
        &a(PEER_SCOPES),
        share_input(PATH, "ent-peer", A, "read"),
    );
    assert_eq!(code(&response), "INVALID_ARGUMENT");
}

#[test]
fn negative_a_missing_grantee_is_rejected() {
    let (gateway, _) = system(PEER_SCOPES);
    write_owned(&gateway, PATH);
    let input = json!({
        "resource": { "path": PATH, "domain": "memory", "entity_id": "ent-peer" },
        "permission": "read",
    });
    let response = error(&gateway, "peers.share", &a(PEER_SCOPES), input);
    assert_eq!(code(&response), "INVALID_SCHEMA");
}

// ---------------------------------------------------------------------------
// 3. authorization
// ---------------------------------------------------------------------------

#[test]
fn authorization_a_non_owner_cannot_share() {
    let (gateway, _) = system(PEER_SCOPES);
    write_owned(&gateway, PATH);
    // B is not the owner, so B's share is refused (the domain owner check).
    let response = error(
        &gateway,
        "peers.share",
        &b(PEER_SCOPES),
        share_input(PATH, "ent-peer", C, "read"),
    );
    assert_eq!(code(&response), "FORBIDDEN");
}

#[test]
fn authorization_without_the_share_scope_is_forbidden() {
    // The resolver grants the namespace write scope but not `peers:share`.
    let (gateway, _) = system(&["namespace:write"]);
    write_owned(&gateway, PATH);
    let response = error(
        &gateway,
        "peers.share",
        &a(PEER_SCOPES),
        share_input(PATH, "ent-peer", B, "read"),
    );
    assert_eq!(code(&response), "FORBIDDEN");
}

#[test]
fn authorization_without_the_revoke_scope_is_forbidden() {
    let (gateway, _) = system(&["namespace:write", "peers:share"]);
    write_owned(&gateway, PATH);
    let share = ok(
        &gateway,
        "peers.share",
        &a(PEER_SCOPES),
        share_input(PATH, "ent-peer", B, "read"),
    );
    let grant_id = share["grant"]["grant_id"].as_str().unwrap().to_string();
    let response = error(
        &gateway,
        "peers.revoke",
        &a(PEER_SCOPES),
        revoke_input(&grant_id),
    );
    assert_eq!(code(&response), "FORBIDDEN");
}

#[test]
fn authorization_a_non_party_cannot_inspect_status() {
    let (gateway, _) = system(PEER_SCOPES);
    write_owned(&gateway, PATH);
    let share = ok(
        &gateway,
        "peers.share",
        &a(PEER_SCOPES),
        share_input(PATH, "ent-peer", B, "read"),
    );
    let grant_id = share["grant"]["grant_id"].as_str().unwrap().to_string();
    // C is neither the owner nor the grantee.
    let response = error(
        &gateway,
        "peers.status",
        &ctx(Some(C), TENANT, PEER_SCOPES),
        json!({ "grant_id": grant_id }),
    );
    assert_eq!(code(&response), "FORBIDDEN");
}

#[test]
fn authorization_a_non_owner_cannot_revoke() {
    let (gateway, _) = system(PEER_SCOPES);
    write_owned(&gateway, PATH);
    let share = ok(
        &gateway,
        "peers.share",
        &a(PEER_SCOPES),
        share_input(PATH, "ent-peer", B, "read"),
    );
    let grant_id = share["grant"]["grant_id"].as_str().unwrap().to_string();
    let response = error(
        &gateway,
        "peers.revoke",
        &b(PEER_SCOPES),
        revoke_input(&grant_id),
    );
    assert_eq!(code(&response), "FORBIDDEN");
}

// ---------------------------------------------------------------------------
// 4. version / CAS + idempotency
// ---------------------------------------------------------------------------

#[test]
fn version_re_sharing_with_a_different_permission_is_a_conflict() {
    let (gateway, _) = system(PEER_SCOPES);
    write_owned(&gateway, PATH);
    ok(
        &gateway,
        "peers.share",
        &a(PEER_SCOPES),
        share_input(PATH, "ent-peer", B, "read"),
    );
    let response = error(
        &gateway,
        "peers.share",
        &a(PEER_SCOPES),
        share_input(PATH, "ent-peer", B, "read_write"),
    );
    assert_eq!(
        code(&response),
        "LINK_STATE_CONFLICT",
        "re-sharing an active grant at a different permission must be a state conflict"
    );
}

#[test]
fn version_an_idempotent_revoke_is_a_noop() {
    let (gateway, _) = system(PEER_SCOPES);
    write_owned(&gateway, PATH);
    let share = ok(
        &gateway,
        "peers.share",
        &a(PEER_SCOPES),
        share_input(PATH, "ent-peer", B, "read"),
    );
    let grant_id = share["grant"]["grant_id"].as_str().unwrap().to_string();
    let first = ok(
        &gateway,
        "peers.revoke",
        &a(PEER_SCOPES),
        revoke_input(&grant_id),
    );
    assert_eq!(first["idempotent_replay"], false);
    let replay = ok(
        &gateway,
        "peers.revoke",
        &a(PEER_SCOPES),
        revoke_input(&grant_id),
    );
    assert_eq!(
        replay["idempotent_replay"], true,
        "a second revoke must be an idempotent no-op"
    );
}

#[test]
fn version_a_re_share_after_revoke_is_a_fresh_grant() {
    let (gateway, _) = system(PEER_SCOPES);
    write_owned(&gateway, PATH);
    let share = ok(
        &gateway,
        "peers.share",
        &a(PEER_SCOPES),
        share_input(PATH, "ent-peer", B, "read"),
    );
    let grant_id = share["grant"]["grant_id"].as_str().unwrap().to_string();
    ok(
        &gateway,
        "peers.revoke",
        &a(PEER_SCOPES),
        revoke_input(&grant_id),
    );
    // Re-sharing after a revoke creates a fresh active grant (not a replay).
    let again = ok(
        &gateway,
        "peers.share",
        &a(PEER_SCOPES),
        share_input(PATH, "ent-peer", B, "read"),
    );
    assert_eq!(again["idempotent_replay"], false);
}

// ---------------------------------------------------------------------------
// 5. cross-scope
// ---------------------------------------------------------------------------

#[test]
fn cross_scope_a_foreign_tenant_cannot_read_a_shared_resource() {
    let (gateway, memory) = system(PEER_SCOPES);
    write_owned(&gateway, PATH);
    ok(
        &gateway,
        "peers.share",
        &a(PEER_SCOPES),
        share_input(PATH, "ent-peer", B, "read"),
    );
    // The same grantee, but in a different tenant: the resource is keyed by
    // tenant + project, so the foreign tenant cannot see it.
    assert!(
        !visible(&memory, &ctx(Some(B), "tenant-other", PEER_SCOPES), PATH),
        "a foreign tenant must not see a resource shared in another tenant"
    );
}

// ---------------------------------------------------------------------------
// ADR-097 end-to-end: share → grantee read → grantee write denied → revoke →
// grantee read denied; and a read_write grant permitting the grantee write.
// ---------------------------------------------------------------------------

#[test]
fn adr097_share_read_write_revoke_lifecycle() {
    let (gateway, memory) = system(PEER_SCOPES);

    // (0) A writes the resource → A is the owner.
    write_owned(&gateway, PATH);

    // (1) A shares it with B (read).
    ok(
        &gateway,
        "peers.share",
        &a(PEER_SCOPES),
        share_input(PATH, "ent-peer", B, "read"),
    );

    // (2) B can read it.
    assert!(
        visible(&memory, &b(PEER_SCOPES), PATH),
        "the read grantee must be able to read"
    );

    // (3) B cannot write it (a read grant is not read_write).
    let denied = error(
        &gateway,
        "namespace.write",
        &b(PEER_SCOPES),
        write_input(PATH, "ent-peer", "artifact:2"),
    );
    assert_eq!(
        code(&denied),
        "FORBIDDEN",
        "a read grantee must not be able to write, got {denied}"
    );

    // (4) A revokes.
    let share = ok(
        &gateway,
        "peers.share",
        &a(PEER_SCOPES),
        share_input(PATH, "ent-peer", B, "read"),
    );
    let grant_id = share["grant"]["grant_id"].as_str().unwrap().to_string();
    ok(
        &gateway,
        "peers.revoke",
        &a(PEER_SCOPES),
        revoke_input(&grant_id),
    );

    // (5) B can no longer read it.
    assert!(
        !visible(&memory, &b(PEER_SCOPES), PATH),
        "after a revoke the grantee must no longer be able to read"
    );

    // A read_write grant does permit the grantee to write.
    ok(
        &gateway,
        "peers.share",
        &a(PEER_SCOPES),
        share_input(PATH, "ent-peer", B, "read_write"),
    );
    let write = ok(
        &gateway,
        "namespace.write",
        &b(PEER_SCOPES),
        write_input(PATH, "ent-peer", "artifact:3"),
    );
    assert!(
        write["etag"].as_str().is_some(),
        "a read_write grantee must be able to write"
    );
}
