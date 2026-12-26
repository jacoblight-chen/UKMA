//! Phase 12 S13 / G-213: admin completion — groups (ADR-112).
//!
//! Named user sets with advisory ACL inheritance: a member inherits the
//! group's grants, but a **direct** decision dominates — an active direct
//! grant wins, and a direct revocation dominates the group grants while it
//! is recorded. Membership changes are audit-trailed (one record per
//! create / delete / add / remove), and deleting a non-empty group is
//! FORBIDDEN, naming what it refuses. Exercises the five classes
//! (positive, invalid, authorization, not-found, cross-tenant) plus the
//! e2e chain: create -> add a member -> the member gains the permission
//! via the group -> a direct revoke dominates the group grant -> removing
//! the member removes the permission -> deleting an empty group succeeds
//! / a non-empty group is FORBIDDEN naming it.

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
use ukma_security::{Action, Directory};

const TENANT: &str = "tenant-grp";
const PROJECT: &str = "project-grp";
const PRINCIPAL: &str = "principal-grp";
/// The identity surface is administrative (ADR-068).
const ADMIN: &[&str] = &["system:read", "system:manage", "system:key_admin"];
/// Read-only: the group ops must refuse.
const READ_ONLY: &[&str] = &["system:read"];

static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// A request context for a call in `tenant`, requesting `scopes`.
fn ctx(tenant: &str, scopes: &[&str]) -> RequestContext {
    RequestContext {
        request_id: "req-grp".into(),
        trace_id: "trace-grp".into(),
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

/// A gateway over a **shared** directory (so the tests can assert on the
/// audit trail and the ACL resolution the ops wrote).
fn gateway(scopes: &[&str]) -> (Arc<Mutex<Directory>>, ukma_mcp::Gateway) {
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
    let gateway = build(&services)
        .expect("the gateway builds")
        .with_scope_resolver(Arc::new(StaticScopes::new().grant(PRINCIPAL, scopes)));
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

/// An account + a user through the gateway, in `tenant`.
fn account_with_user(
    gateway: &ukma_mcp::Gateway,
    directory: &Arc<Mutex<Directory>>,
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
    let d = directory.lock().expect("directory lock");
    assert!(d.account(account_id).is_some(), "the account is stored");
    assert!(d.users(account_id).iter().any(|u| u.user_id == user_id));
}

/// Grant a prefix to a named group through `system.acl_grant`.
fn group_grant(
    gateway: &ukma_mcp::Gateway,
    ctx: &RequestContext,
    account_id: &str,
    group_id: &str,
    grant_id: &str,
    prefix: &str,
    actions: &[&str],
) {
    let granted = ok(
        gateway,
        "system.acl_grant",
        ctx,
        json!({
            "account_id": account_id,
            "grant_id": grant_id,
            "prefix": prefix,
            "actions": actions,
            "group": group_id,
        }),
    );
    assert_eq!(granted["group"], group_id, "the grant records its group");
}

#[test]
fn the_group_lifecycle_is_positive_and_audited() {
    let (directory, gateway) = gateway(ADMIN);
    let ctx = ctx(TENANT, ADMIN);
    account_with_user(&gateway, &directory, &ctx, "account-1", "user-1");

    // Create + list.
    let created = ok(
        &gateway,
        "system.group_create",
        &ctx,
        json!({ "account_id": "account-1", "group_id": "team-1", "name": "Platform" }),
    );
    assert_eq!(created["group_id"], "team-1");
    assert_eq!(created["member_count"], 0);
    let listed = ok(
        &gateway,
        "system.group_list",
        &ctx,
        json!({ "account_id": "account-1" }),
    );
    assert_eq!(listed["groups"].as_array().unwrap().len(), 1);
    assert_eq!(listed["groups"][0]["name"], "Platform");

    // Members: add (idempotent re-add), list, remove.
    ok(
        &gateway,
        "system.group_members",
        &ctx,
        json!({ "group_id": "team-1", "action": "add", "user_id": "user-1" }),
    );
    let again = ok(
        &gateway,
        "system.group_members",
        &ctx,
        json!({ "group_id": "team-1", "action": "add", "user_id": "user-1" }),
    );
    assert_eq!(again["member_count"], 1, "the re-add is a no-op");
    let members = ok(
        &gateway,
        "system.group_members",
        &ctx,
        json!({ "group_id": "team-1", "action": "list" }),
    );
    assert_eq!(members["members"], json!(["user-1"]));

    // Delete: refused while non-empty (naming it), then the empty delete.
    let refused = error(
        &gateway,
        "system.group_delete",
        &ctx,
        json!({ "group_id": "team-1" }),
    );
    assert_eq!(code(&refused), "FORBIDDEN");
    assert!(
        refused["safe_message"].as_str().unwrap().contains("team-1"),
        "the refusal names the group: {refused}"
    );
    ok(
        &gateway,
        "system.group_members",
        &ctx,
        json!({ "group_id": "team-1", "action": "remove", "user_id": "user-1" }),
    );
    let deleted = ok(
        &gateway,
        "system.group_delete",
        &ctx,
        json!({ "group_id": "team-1" }),
    );
    assert_eq!(deleted["deleted"], true);

    // The audit trail records one entry per create / delete / add / remove.
    let d = directory.lock().expect("directory lock");
    let actions: Vec<&str> = d.audit_log().iter().map(|r| r.action.as_str()).collect();
    assert!(actions.contains(&"group.create"));
    assert!(actions.contains(&"group.member.add"));
    assert!(actions.contains(&"group.member.remove"));
    assert!(actions.contains(&"group.delete"));
    assert_eq!(
        actions
            .iter()
            .filter(|token| **token == "group.member.add")
            .count(),
        1,
        "the re-add is not audited: {actions:?}"
    );
}

#[test]
fn the_e2e_chain_walks_inheritance_dominance_and_membership() {
    let (directory, gateway) = gateway(ADMIN);
    let ctx = ctx(TENANT, ADMIN);
    account_with_user(&gateway, &directory, &ctx, "account-1", "user-1");
    ok(
        &gateway,
        "system.group_create",
        &ctx,
        json!({ "account_id": "account-1", "group_id": "team-1", "name": "Platform" }),
    );
    ok(
        &gateway,
        "system.group_members",
        &ctx,
        json!({ "group_id": "team-1", "action": "add", "user_id": "user-1" }),
    );

    // The member gains the permission via the group.
    group_grant(
        &gateway,
        &ctx,
        "account-1",
        "team-1",
        "grant-group",
        "ukma://acme/repo/memory",
        &["read"],
    );
    let d = directory.lock().expect("directory lock");
    assert!(
        d.can("user-1", "ukma://acme/repo/memory", Action::Read),
        "the member inherits the group grant"
    );
    drop(d);

    // A direct grant on the same region: the member holds it either way.
    ok(
        &gateway,
        "system.acl_grant",
        &ctx,
        json!({
            "account_id": "account-1",
            "grant_id": "grant-direct",
            "prefix": "ukma://acme/repo/memory",
            "actions": ["read"]
        }),
    );
    // The direct revoke dominates the group grant: the member loses the
    // permission even though the group still grants it.
    ok(
        &gateway,
        "system.acl_revoke",
        &ctx,
        json!({ "grant_id": "grant-direct" }),
    );
    let d = directory.lock().expect("directory lock");
    assert!(
        !d.can("user-1", "ukma://acme/repo/memory", Action::Read),
        "the direct revoke dominates the group grant"
    );
    drop(d);
    // A fresh direct grant is a newer decision and wins.
    ok(
        &gateway,
        "system.acl_grant",
        &ctx,
        json!({
            "account_id": "account-1",
            "grant_id": "grant-direct-2",
            "prefix": "ukma://acme/repo/memory",
            "actions": ["read"]
        }),
    );
    let d = directory.lock().expect("directory lock");
    assert!(d.can("user-1", "ukma://acme/repo/memory", Action::Read));
    drop(d);

    // A group-only region: removing the member removes the permission.
    group_grant(
        &gateway,
        &ctx,
        "account-1",
        "team-1",
        "grant-group-2",
        "ukma://acme/repo/sessions",
        &["read"],
    );
    let d = directory.lock().expect("directory lock");
    assert!(
        d.can("user-1", "ukma://acme/repo/sessions", Action::Read),
        "the group-only region grants through the group"
    );
    drop(d);
    ok(
        &gateway,
        "system.group_members",
        &ctx,
        json!({ "group_id": "team-1", "action": "remove", "user_id": "user-1" }),
    );
    let d = directory.lock().expect("directory lock");
    assert!(
        !d.can("user-1", "ukma://acme/repo/sessions", Action::Read),
        "removing the member removes the permission"
    );
    drop(d);
}

#[test]
fn deleting_a_non_empty_group_is_forbidden_naming_it() {
    let (directory, gateway) = gateway(ADMIN);
    let ctx = ctx(TENANT, ADMIN);
    account_with_user(&gateway, &directory, &ctx, "account-1", "user-1");
    ok(
        &gateway,
        "system.group_create",
        &ctx,
        json!({ "account_id": "account-1", "group_id": "team-1", "name": "Platform" }),
    );
    ok(
        &gateway,
        "system.group_members",
        &ctx,
        json!({ "group_id": "team-1", "action": "add", "user_id": "user-1" }),
    );
    let refused = error(
        &gateway,
        "system.group_delete",
        &ctx,
        json!({ "group_id": "team-1" }),
    );
    assert_eq!(code(&refused), "FORBIDDEN");
    let message = refused["safe_message"].as_str().unwrap();
    assert!(message.contains("team-1"), "it names the group: {message}");
    assert!(
        message.contains("1"),
        "it names the member count: {message}"
    );
    // The group is still there, and the empty delete succeeds.
    ok(
        &gateway,
        "system.group_members",
        &ctx,
        json!({ "group_id": "team-1", "action": "remove", "user_id": "user-1" }),
    );
    let deleted = ok(
        &gateway,
        "system.group_delete",
        &ctx,
        json!({ "group_id": "team-1" }),
    );
    assert_eq!(deleted["deleted"], true);
}

#[test]
fn a_cross_tenant_call_is_forbidden_naming_the_group() {
    let (directory, gateway) = gateway(ADMIN);
    let owner = ctx(TENANT, ADMIN);
    account_with_user(&gateway, &directory, &owner, "account-1", "user-1");
    ok(
        &gateway,
        "system.group_create",
        &owner,
        json!({ "account_id": "account-1", "group_id": "team-1", "name": "Platform" }),
    );
    // Another tenant cannot touch the group (a named refusal, not a leak).
    let other = ctx("tenant-other", ADMIN);
    let refused = error(
        &gateway,
        "system.group_members",
        &other,
        json!({ "group_id": "team-1", "action": "list" }),
    );
    assert_eq!(code(&refused), "FORBIDDEN");
    assert!(
        refused["safe_message"].as_str().unwrap().contains("team-1"),
        "the refusal names the group: {refused}"
    );
    let refused = error(
        &gateway,
        "system.group_delete",
        &other,
        json!({ "group_id": "team-1" }),
    );
    assert_eq!(code(&refused), "FORBIDDEN");
    // The list is invisible, not merely empty (as for the user list).
    let listed = error(
        &gateway,
        "system.group_list",
        &other,
        json!({ "account_id": "account-1" }),
    );
    assert_eq!(code(&listed), "NOT_FOUND");
    // The owner still sees it.
    let listed = ok(
        &gateway,
        "system.group_list",
        &owner,
        json!({ "account_id": "account-1" }),
    );
    assert_eq!(listed["groups"].as_array().unwrap().len(), 1);
}

#[test]
fn the_group_ops_require_system_key_admin() {
    let (_directory, gateway) = gateway(READ_ONLY);
    let ctx = ctx(TENANT, READ_ONLY);
    let refused = error(
        &gateway,
        "system.group_create",
        &ctx,
        json!({ "account_id": "account-1", "group_id": "team-1", "name": "x" }),
    );
    assert_eq!(code(&refused), "FORBIDDEN");
    let refused = error(
        &gateway,
        "system.group_list",
        &ctx,
        json!({ "account_id": "account-1" }),
    );
    assert_eq!(code(&refused), "FORBIDDEN");
}

#[test]
fn an_unknown_group_user_or_account_is_not_found() {
    let (directory, gateway) = gateway(ADMIN);
    let ctx = ctx(TENANT, ADMIN);
    let missing_account = error(
        &gateway,
        "system.group_create",
        &ctx,
        json!({ "account_id": "ghost", "group_id": "team-1", "name": "x" }),
    );
    assert_eq!(code(&missing_account), "NOT_FOUND");
    account_with_user(&gateway, &directory, &ctx, "account-1", "user-1");
    let missing_group = error(
        &gateway,
        "system.group_members",
        &ctx,
        json!({ "group_id": "ghost", "action": "list" }),
    );
    assert_eq!(code(&missing_group), "NOT_FOUND");
    ok(
        &gateway,
        "system.group_create",
        &ctx,
        json!({ "account_id": "account-1", "group_id": "team-1", "name": "Platform" }),
    );
    let missing_user = error(
        &gateway,
        "system.group_members",
        &ctx,
        json!({ "group_id": "team-1", "action": "add", "user_id": "ghost" }),
    );
    assert_eq!(code(&missing_user), "NOT_FOUND");
    let not_a_member = error(
        &gateway,
        "system.group_members",
        &ctx,
        json!({ "group_id": "team-1", "action": "remove", "user_id": "user-1" }),
    );
    assert_eq!(code(&not_a_member), "NOT_FOUND");
    let missing_delete = error(
        &gateway,
        "system.group_delete",
        &ctx,
        json!({ "group_id": "ghost" }),
    );
    assert_eq!(code(&missing_delete), "NOT_FOUND");
    // A group id is never reused.
    let conflict = error(
        &gateway,
        "system.group_create",
        &ctx,
        json!({ "account_id": "account-1", "group_id": "team-1", "name": "again" }),
    );
    assert_eq!(code(&conflict), "LINK_STATE_CONFLICT");
}

#[test]
fn an_invalid_action_is_invalid_argument() {
    let (directory, gateway) = gateway(ADMIN);
    let ctx = ctx(TENANT, ADMIN);
    account_with_user(&gateway, &directory, &ctx, "account-1", "user-1");
    ok(
        &gateway,
        "system.group_create",
        &ctx,
        json!({ "account_id": "account-1", "group_id": "team-1", "name": "Platform" }),
    );
    let refused = error(
        &gateway,
        "system.group_members",
        &ctx,
        json!({ "group_id": "team-1", "action": "explode", "user_id": "user-1" }),
    );
    assert_eq!(code(&refused), "INVALID_ARGUMENT");
    // An add without a user_id is a schema refusal.
    let refused = error(
        &gateway,
        "system.group_members",
        &ctx,
        json!({ "group_id": "team-1", "action": "add" }),
    );
    assert_eq!(code(&refused), "INVALID_SCHEMA");
}

#[test]
fn a_group_grant_requires_an_existing_group_in_the_right_account() {
    let (directory, gateway) = gateway(ADMIN);
    let ctx = ctx(TENANT, ADMIN);
    account_with_user(&gateway, &directory, &ctx, "account-1", "user-1");
    ok(
        &gateway,
        "system.group_create",
        &ctx,
        json!({ "account_id": "account-1", "group_id": "team-1", "name": "Platform" }),
    );
    // A grant to a ghost group is a named refusal.
    let refused = error(
        &gateway,
        "system.acl_grant",
        &ctx,
        json!({
            "account_id": "account-1",
            "grant_id": "grant-1",
            "prefix": "ukma://acme/repo/memory",
            "actions": ["read"],
            "group": "ghost"
        }),
    );
    assert_eq!(code(&refused), "NOT_FOUND");
    // A grant naming the wrong account for the group is refused too.
    ok(
        &gateway,
        "system.account_create",
        &ctx,
        json!({ "account_id": "account-2", "tenant_id": TENANT, "name": "other" }),
    );
    let refused = error(
        &gateway,
        "system.acl_grant",
        &ctx,
        json!({
            "account_id": "account-2",
            "grant_id": "grant-2",
            "prefix": "ukma://acme/repo/memory",
            "actions": ["read"],
            "group": "team-1"
        }),
    );
    assert_eq!(code(&refused), "INVALID_ARGUMENT");
    // The direct path is unchanged: no `group` field, no `group` in the
    // response (null), the grant is account-level.
    let granted = ok(
        &gateway,
        "system.acl_grant",
        &ctx,
        json!({
            "account_id": "account-1",
            "grant_id": "grant-3",
            "prefix": "ukma://acme/repo/memory",
            "actions": ["read"]
        }),
    );
    assert_eq!(granted["group"], json!(null));
}
