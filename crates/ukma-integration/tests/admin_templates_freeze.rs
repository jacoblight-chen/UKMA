//! Phase 12 S14 / G-214: admin completion — memory-templates + user freeze
//! (ADR-112, INV-20).
//!
//! Memory-templates are the per-memory-type tri-state: the deployment
//! defaults (seeded), an account's published override, and `delete`
//! restoring the default. The effective value is the override when one is
//! published, else the default. User freeze is the soft-lock state machine
//! (UNFROZEN -> FROZEN -> UNFROZEN): a frozen user's write operations are
//! rejected with USER_FROZEN (reads are unaffected and the data stays
//! intact), and unfreeze restores. Exercises the five classes (positive,
//! invalid, authorization, not-found, cross-tenant) plus the e2e chains:
//! read defaults -> publish an override -> the effective value changes ->
//! delete restores the defaults; freeze -> writes rejected with USER_FROZEN
//! -> reads still pass -> unfreeze -> writes resume.

use std::sync::{Arc, Mutex};

use code_intelligence::parsers::engine::UnifiedParser;
use code_intelligence::service::{CodeIntelligenceService, InMemorySources};
use document_intelligence::parsers::DocumentParsers;
use document_intelligence::service::{DocumentService, InMemoryDocuments};
use memory_domain::service::MemoryService;
use serde_json::{json, Value};
use traceability_engine::service::TraceabilityService;
use ukma_contracts::{Consistency, RequestContext, RequestEnvelope, ScopeRef};
use ukma_mcp::gateway::StaticScopes;
use ukma_mcp::{build, JobIndex, Services};
use ukma_security::Directory;

const TENANT: &str = "tenant-tpl";
const PROJECT: &str = "project-tpl";
/// The identity surface is administrative (ADR-068).
const ADMIN: &[&str] = &["system:read", "system:manage", "system:key_admin"];
/// Read-only: the template / freeze ops must refuse.
const READ_ONLY: &[&str] = &["system:read"];

static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// A request context for a call in `tenant`, requesting `scopes`, as
/// `principal_id`.
fn ctx(tenant: &str, scopes: &[&str], principal_id: &str) -> RequestContext {
    RequestContext {
        request_id: "req".into(),
        trace_id: "trace".into(),
        scope: ScopeRef {
            tenant_id: tenant.into(),
            project_id: PROJECT.into(),
            repo_id: None,
            workspace_id: None,
            agent_id: None,
            session_id: None,
        },
        principal_id: principal_id.into(),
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

/// A gateway over a **shared** directory (so the tests can assert on the
/// audit trail and the freeze state the ops wrote). `grants` maps each
/// principal to the scopes the resolver vouches for.
fn gateway(grants: &[(&str, &[&str])]) -> (Arc<Mutex<Directory>>, ukma_mcp::Gateway) {
    let directory = Arc::new(Mutex::new(Directory::new()));
    let services = Services {
        code: Arc::new(CodeIntelligenceService::new(
            Arc::new(UnifiedParser::new()),
            Arc::new(InMemorySources::new()),
        )),
        document: Arc::new(DocumentService::new(
            Arc::new(DocumentParsers::new()),
            Arc::new(InMemoryDocuments::new()),
        )),
        memory: Arc::new(MemoryService::new()),
        database: Arc::new(database_intelligence::service::DatabaseService::new()),
        trace: Arc::new(TraceabilityService::new()),
        jobs: JobIndex::new(),
        pro: Arc::new(code_intelligence::pro::ProService::new()),
        storage: ukma_mcp::default_storage_status(),
        llm: serde_json::json!({"status": "unwired"}),
        packs: Arc::new(ukma_pack::PackStore::in_memory()),
        directory: Arc::clone(&directory),
        oauth: Arc::new(std::sync::Mutex::new(ukma_mcp::oauth::OAuthBroker::new())),
        system_ops: Arc::new(ukma_mcp::SystemOpsState::default()),
        mcp_tools: Arc::new(ukma_mcp::McpToolRegistry::from_manifest()),
        kanban: Arc::new(ukma_mcp::KanbanStore::default()),
        hooks: Arc::new(ukma_mcp::IngestSourceStore::default()),
        skills: Arc::new(ukma_mcp::SkillStore::default()),
    };
    let mut resolver = StaticScopes::new();
    for (principal, scopes) in grants {
        resolver = resolver.grant(principal, scopes);
    }
    let gateway = build(&services)
        .expect("the gateway builds")
        .with_scope_resolver(Arc::new(resolver));
    (directory, gateway)
}

/// Dispatch one operation, filling a derived idempotency key.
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

/// An account + a user through the gateway, in `tenant` (no directory
/// assertion — the e2e tests assert on the shared directory directly).
fn account_with_user(
    gateway: &ukma_mcp::Gateway,
    ctx: &RequestContext,
    account_id: &str,
    user_id: &str,
) {
    ok(
        gateway,
        "system.account_create",
        ctx,
        json!({ "account_id": account_id, "tenant_id": TENANT, "name": "team" }),
    );
    ok(
        gateway,
        "system.user_create",
        ctx,
        json!({ "account_id": account_id, "user_id": user_id, "name": "dev", "role": "user" }),
    );
}

#[test]
fn the_template_tri_state_walks_default_override_restore() {
    let (directory, gateway) = gateway(&[("principal-tpl", ADMIN)]);
    let ctx = ctx(TENANT, ADMIN, "principal-tpl");
    account_with_user(&gateway, &ctx, "account-1", "user-1");

    // The four deployment defaults are seeded; a fresh account's effective
    // value is the default for every kind.
    let listed = ok(
        &gateway,
        "system.template_list",
        &ctx,
        json!({ "account_id": "account-1" }),
    );
    let rows = listed["templates"].as_array().unwrap();
    assert_eq!(rows.len(), 4, "the four kinds are listed");
    for row in rows {
        assert_eq!(row["source"], "default", "fresh: the default stands");
        assert_eq!(row["default"], row["effective"], "fresh: no override");
    }
    let fetched = ok(
        &gateway,
        "system.template_get",
        &ctx,
        json!({ "account_id": "account-1", "kind": "semantic" }),
    );
    assert_eq!(fetched["source"], "default");
    assert_eq!(fetched["effective"]["default_trust"], 70);

    // Publish an override: the effective value flips to the override.
    let published = ok(
        &gateway,
        "system.template_publish",
        &ctx,
        json!({
            "account_id": "account-1",
            "kind": "semantic",
            "template": { "default_trust": 90, "ttl_hours": 1, "consolidate": false },
        }),
    );
    assert_eq!(published["source"], "override");
    let fetched = ok(
        &gateway,
        "system.template_get",
        &ctx,
        json!({ "account_id": "account-1", "kind": "semantic" }),
    );
    assert_eq!(fetched["source"], "override");
    assert_eq!(
        fetched["effective"]["default_trust"], 90,
        "the override stands"
    );
    assert_eq!(
        fetched["default"]["default_trust"], 70,
        "the default is still shown"
    );

    // Delete: the effective value falls back to the default.
    let deleted = ok(
        &gateway,
        "system.template_delete",
        &ctx,
        json!({ "account_id": "account-1", "kind": "semantic" }),
    );
    assert_eq!(deleted["source"], "default");
    let fetched = ok(
        &gateway,
        "system.template_get",
        &ctx,
        json!({ "account_id": "account-1", "kind": "semantic" }),
    );
    assert_eq!(fetched["source"], "default");
    assert_eq!(fetched["effective"]["default_trust"], 70, "restored");

    // The audit trail records exactly one publish and one delete.
    let d = directory.lock().expect("directory lock");
    let actions: Vec<&str> = d
        .audit_log()
        .iter()
        .map(|record| record.action.as_str())
        .collect();
    assert_eq!(
        actions
            .iter()
            .filter(|token| **token == "template.publish")
            .count(),
        1
    );
    assert_eq!(
        actions
            .iter()
            .filter(|token| **token == "template.delete")
            .count(),
        1
    );
}

#[test]
fn the_freeze_soft_lock_rejects_writes_but_not_reads() {
    // Two users: user-1 is the target (to be frozen), user-2 is the
    // non-frozen admin who performs the freeze / unfreeze.
    let (directory, gateway) = gateway(&[("user:user-1", ADMIN), ("user:user-2", ADMIN)]);
    let target = ctx(TENANT, ADMIN, "user:user-1");
    let admin = ctx(TENANT, ADMIN, "user:user-2");
    account_with_user(&gateway, &admin, "account-1", "user-1");
    ok(
        &gateway,
        "system.user_create",
        &admin,
        json!({ "account_id": "account-1", "user_id": "user-2", "name": "admin", "role": "user" }),
    );

    // Freeze (by the non-frozen admin).
    let frozen = ok(
        &gateway,
        "system.user_freeze",
        &admin,
        json!({ "account_id": "account-1", "user_id": "user-1", "action": "freeze" }),
    );
    assert_eq!(frozen["state"], "FROZEN");
    let d = directory.lock().expect("directory lock");
    assert!(d.is_user_frozen("user-1"), "the state is stored");
    drop(d);

    // The frozen user's write is rejected with USER_FROZEN.
    let refused = error(
        &gateway,
        "system.user_create",
        &target,
        json!({ "account_id": "account-1", "user_id": "user-3", "name": "x", "role": "user" }),
    );
    assert_eq!(code(&refused), "USER_FROZEN");
    assert!(
        refused["safe_message"].as_str().unwrap().contains("user-1"),
        "the refusal names the user: {refused}"
    );
    // The frozen user's read still passes.
    let read = ok(
        &gateway,
        "system.user_list",
        &target,
        json!({ "account_id": "account-1" }),
    );
    assert!(
        read["users"]
            .as_array()
            .unwrap()
            .iter()
            .any(|user| user["user_id"] == "user-1"),
        "the read sees the frozen user's data"
    );

    // Unfreeze (by the admin), then the write resumes.
    let unfrozen = ok(
        &gateway,
        "system.user_freeze",
        &admin,
        json!({ "account_id": "account-1", "user_id": "user-1", "action": "unfreeze" }),
    );
    assert_eq!(unfrozen["state"], "UNFROZEN");
    let created = ok(
        &gateway,
        "system.user_create",
        &target,
        json!({ "account_id": "account-1", "user_id": "user-3", "name": "x", "role": "user" }),
    );
    assert_eq!(created["user_id"], "user-3", "the write resumed");

    // The audit trail records exactly one freeze and one unfreeze.
    let d = directory.lock().expect("directory lock");
    let actions: Vec<&str> = d
        .audit_log()
        .iter()
        .map(|record| record.action.as_str())
        .collect();
    assert_eq!(
        actions
            .iter()
            .filter(|token| **token == "user.freeze")
            .count(),
        1
    );
    assert_eq!(
        actions
            .iter()
            .filter(|token| **token == "user.unfreeze")
            .count(),
        1
    );
}

#[test]
fn the_freeze_state_machine_is_idempotent_and_refuses_the_unknown() {
    let (directory, gateway) = gateway(&[("principal-fz", ADMIN)]);
    let ctx = ctx(TENANT, ADMIN, "principal-fz");
    account_with_user(&gateway, &ctx, "account-1", "user-1");

    // Freeze -> FROZEN. Re-freeze -> idempotent (no second audit).
    let frozen = ok(
        &gateway,
        "system.user_freeze",
        &ctx,
        json!({ "account_id": "account-1", "user_id": "user-1", "action": "freeze" }),
    );
    assert_eq!(frozen["state"], "FROZEN");
    let refrozen = ok(
        &gateway,
        "system.user_freeze",
        &ctx,
        json!({ "account_id": "account-1", "user_id": "user-1", "action": "freeze" }),
    );
    assert_eq!(refrozen["state"], "FROZEN", "idempotent");
    // Unfreeze -> UNFROZEN. Re-unfreeze -> idempotent (no second audit).
    let unfrozen = ok(
        &gateway,
        "system.user_freeze",
        &ctx,
        json!({ "account_id": "account-1", "user_id": "user-1", "action": "unfreeze" }),
    );
    assert_eq!(unfrozen["state"], "UNFROZEN");
    let refrozen2 = ok(
        &gateway,
        "system.user_freeze",
        &ctx,
        json!({ "account_id": "account-1", "user_id": "user-1", "action": "unfreeze" }),
    );
    assert_eq!(refrozen2["state"], "UNFROZEN", "idempotent");

    // The illegal arm: freezing an unknown user is a named refusal.
    let missing = error(
        &gateway,
        "system.user_freeze",
        &ctx,
        json!({ "account_id": "account-1", "user_id": "ghost", "action": "freeze" }),
    );
    assert_eq!(code(&missing), "NOT_FOUND");

    // The audit trail records exactly one freeze and one unfreeze.
    let d = directory.lock().expect("directory lock");
    let actions: Vec<&str> = d
        .audit_log()
        .iter()
        .map(|record| record.action.as_str())
        .collect();
    assert_eq!(
        actions
            .iter()
            .filter(|token| **token == "user.freeze")
            .count(),
        1,
        "the re-freeze is not audited: {actions:?}"
    );
    assert_eq!(
        actions
            .iter()
            .filter(|token| **token == "user.unfreeze")
            .count(),
        1,
        "the re-unfreeze is not audited: {actions:?}"
    );
}

#[test]
fn the_template_and_freeze_refusals_are_named() {
    let (_directory, gateway) = gateway(&[("principal-ref", ADMIN)]);
    let ctx = ctx(TENANT, ADMIN, "principal-ref");
    account_with_user(&gateway, &ctx, "account-1", "user-1");

    // An unknown kind is a named refusal.
    let bad_kind = error(
        &gateway,
        "system.template_get",
        &ctx,
        json!({ "account_id": "account-1", "kind": "bogus" }),
    );
    assert_eq!(code(&bad_kind), "NOT_FOUND");
    // A malformed template (trust above 100) is a named refusal.
    let bad_template = error(
        &gateway,
        "system.template_publish",
        &ctx,
        json!({
            "account_id": "account-1",
            "kind": "semantic",
            "template": { "default_trust": 101, "ttl_hours": 1, "consolidate": false },
        }),
    );
    assert_eq!(code(&bad_template), "INVALID_ARGUMENT");
    // Deleting a kind with no override is a named refusal.
    let no_override = error(
        &gateway,
        "system.template_delete",
        &ctx,
        json!({ "account_id": "account-1", "kind": "semantic" }),
    );
    assert_eq!(code(&no_override), "NOT_FOUND");
    // An unknown user is a named refusal.
    let unknown_user = error(
        &gateway,
        "system.user_freeze",
        &ctx,
        json!({ "account_id": "account-1", "user_id": "ghost", "action": "freeze" }),
    );
    assert_eq!(code(&unknown_user), "NOT_FOUND");
    // An unknown action is a named refusal (it names it).
    let bad_action = error(
        &gateway,
        "system.user_freeze",
        &ctx,
        json!({ "account_id": "account-1", "user_id": "user-1", "action": "explode" }),
    );
    assert_eq!(code(&bad_action), "INVALID_ARGUMENT");
    assert!(
        bad_action["safe_message"]
            .as_str()
            .unwrap()
            .contains("explode"),
        "it names the action: {bad_action}"
    );
}

#[test]
fn the_template_and_freeze_ops_require_key_admin() {
    let (_directory, gateway) = gateway(&[("principal-ro", READ_ONLY)]);
    let ctx = ctx(TENANT, READ_ONLY, "principal-ro");
    // Every op refuses a read-only principal.
    for operation in [
        "system.template_list",
        "system.template_get",
        "system.template_publish",
        "system.template_delete",
        "system.user_freeze",
    ] {
        let input = match operation {
            "system.template_list" => json!({ "account_id": "account-1" }),
            "system.template_get" => json!({ "account_id": "account-1", "kind": "semantic" }),
            "system.template_publish" => json!({
                "account_id": "account-1",
                "kind": "semantic",
                "template": { "default_trust": 90, "ttl_hours": 1, "consolidate": false },
            }),
            "system.template_delete" => json!({ "account_id": "account-1", "kind": "semantic" }),
            _ => json!({
                "account_id": "account-1",
                "user_id": "user-1",
                "action": "freeze"
            }),
        };
        let refused = error(&gateway, operation, &ctx, input);
        assert_eq!(code(&refused), "FORBIDDEN", "{operation} must refuse");
    }
}

#[test]
fn a_cross_tenant_call_is_forbidden_or_invisible() {
    let (_directory, gateway) = gateway(&[("principal-ct", ADMIN)]);
    let owner = ctx(TENANT, ADMIN, "principal-ct");
    account_with_user(&gateway, &owner, "account-1", "user-1");
    // A second tenant's principal.
    let other = ctx("tenant-other", ADMIN, "principal-ct");

    // A write to the other tenant's account is FORBIDDEN, naming it.
    let refused = error(
        &gateway,
        "system.template_publish",
        &other,
        json!({
            "account_id": "account-1",
            "kind": "semantic",
            "template": { "default_trust": 90, "ttl_hours": 1, "consolidate": false },
        }),
    );
    assert_eq!(code(&refused), "FORBIDDEN");
    // A read is invisible (NOT_FOUND), not merely empty.
    let listed = error(
        &gateway,
        "system.template_list",
        &other,
        json!({ "account_id": "account-1" }),
    );
    assert_eq!(code(&listed), "NOT_FOUND");
    // The owner still sees it.
    let owner_list = ok(
        &gateway,
        "system.template_list",
        &owner,
        json!({ "account_id": "account-1" }),
    );
    assert_eq!(owner_list["templates"].as_array().unwrap().len(), 4);
}
