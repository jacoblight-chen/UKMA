//! System operation bindings (register_system).

use super::config_unified::register_config_ops;
use super::{
    directory_error, pack_cipher, pack_error, require_key_admin, require_manage, JobIndex,
    JobRecord,
};
use crate::context::OpContext;
use crate::defaults::now_seconds;
use crate::error::{from_domain, GatewayError};
use crate::gateway::{decode, encode, typed, Gateway, GatewayOutcome};
use crate::manifest;
use document_intelligence::domain::ReindexSystem;
use document_intelligence::service::DocumentService;
use memory_domain::domain::{
    SnapshotCommit, SnapshotDiff, SnapshotDiffPaths, SnapshotIgnoreRules, SnapshotLog,
    SnapshotRestore, SnapshotShow, SnapshotVersions,
};
use memory_domain::service::PackCompleted;
use serde_json::Value;
use std::sync::Arc;
use ukma_contracts::StorageStatus;

/// Shared state for the gap-filling system operations (2026-12-17,
/// SYS-41..48). The development profile holds it in-process; it does not
/// survive a restart ??that is stated plainly, not hidden.
#[derive(Debug, Default)]
pub struct SystemOpsState {
    inner: std::sync::Mutex<SystemOpsInner>,
}

#[derive(Debug, Default)]
pub(crate) struct SystemOpsInner {
    daemon_running: bool,
    telemetry_enabled: bool,
    config: std::collections::BTreeMap<String, Value>,
    config_version: u64,
    locks: std::collections::BTreeMap<String, String>,
    uninit_tombstones: Vec<String>,
    /// The idempotency ledger: key -> (fingerprint, recorded result).
    idempotency: std::collections::BTreeMap<String, (String, Value)>,
}

impl SystemOpsState {
    /// The inner state (the closure owns the guard for the whole operation).
    pub(crate) fn lock(&self) -> std::sync::MutexGuard<'_, SystemOpsInner> {
        ukma_types::lock::lock_recover(&self.inner)
    }
}

/// The optimistic-concurrency token for `op` over the locked state.
fn system_ops_etag(op: &str, inner: &SystemOpsInner) -> String {
    match op {
        "system.daemon" => format!("daemon-{}", if inner.daemon_running { "on" } else { "off" }),
        "system.telemetry" => format!(
            "telemetry-{}",
            if inner.telemetry_enabled { "on" } else { "off" }
        ),
        "system.update_configuration" => format!("config-v{}", inner.config_version),
        "system.unlock_index" => format!("locks-{}", inner.locks.len()),
        "system.uninit" => format!("uninit-{}", inner.uninit_tombstones.len()),
        other => format!("{other}-v1"),
    }
}

/// The shared write guard: `ETAG_MISMATCH` when a present `expected_etag`
/// is stale; `Some(recorded)` when `idempotency_key` plus fingerprint was
/// already applied (a replay, not a re-apply).
pub(crate) fn system_ops_guard(
    op: &str,
    inner: &SystemOpsInner,
    ctx: &OpContext,
    fingerprint: &str,
) -> Result<Option<Value>, GatewayError> {
    let current = system_ops_etag(op, inner);
    if let Some(expected) = &ctx.expected_etag {
        if expected != &current {
            return Err(GatewayError::new(
                "ETAG_MISMATCH",
                format!("expected etag `{expected}` does not match `{current}`"),
                false,
            ));
        }
    }
    // The ledger is keyed by the tenant/project-scoped key: two tenants that
    // pick the same idempotency key never read each other's stored result.
    let key = ctx.scoped_idempotency_key();
    if !key.is_empty() {
        if let Some((stored_fp, result)) = inner.idempotency.get(&key) {
            if stored_fp == fingerprint {
                return Ok(Some(result.clone()));
            }
        }
    }
    Ok(None)
}

/// Record the applied result under the idempotency key (when present).
pub(crate) fn system_ops_remember(
    inner: &mut SystemOpsInner,
    ctx: &OpContext,
    fingerprint: &str,
    result: Value,
) {
    let key = ctx.scoped_idempotency_key();
    if !key.is_empty() {
        inner
            .idempotency
            .insert(key, (fingerprint.to_string(), result));
    }
}

/// The shared dependencies `register_system` binds (kept in a struct so the
/// binder stays within the clippy argument limit as surfaces are added).
pub(crate) struct SystemDeps<'a> {
    pub(crate) document: &'a Arc<DocumentService>,
    pub(crate) jobs: &'a JobIndex,
    pub(crate) memory: &'a Arc<memory_domain::service::MemoryService>,
    pub(crate) storage: &'a StorageStatus,
    pub(crate) llm: &'a Value,
    pub(crate) packs: &'a Arc<ukma_pack::PackStore>,
    pub(crate) directory: &'a Arc<std::sync::Mutex<ukma_security::Directory>>,
    pub(crate) system_ops: &'a Arc<SystemOpsState>,
    pub(crate) code: &'a Arc<code_intelligence::service::CodeIntelligenceService>,
}

pub(crate) fn register_system(gateway: &mut Gateway, deps: &SystemDeps) -> Result<(), String> {
    let document = deps.document;
    let jobs = deps.jobs;
    let memory = deps.memory;
    let storage = deps.storage;
    let llm = deps.llm;
    let packs = deps.packs;
    let directory = deps.directory;
    {
        let status = storage.clone();
        gateway.register(
            "system.storage_status",
            Arc::new(move |_ctx: &OpContext, input: &Value| {
                // `target: all` reports every adapter; the default reports the
                // one actually serving reads.
                let all = input.get("target").and_then(Value::as_str) == Some("all");
                let adapters: Vec<String> = if all {
                    status.adapters.clone()
                } else {
                    status.adapters.iter().take(1).cloned().collect()
                };
                Ok(GatewayOutcome::data(serde_json::json!({
                    "profile": status.profile,
                    "durable": status.durable,
                    "encryption": status.encryption,
                    "adapters": adapters,
                    "warnings": status.warnings,
                })))
            }),
        )?;
    }
    {
        let metrics = gateway.metrics().clone();
        let health = Arc::clone(memory);
        gateway.register(
            "system.metrics",
            Arc::new(move |_ctx: &OpContext, _input: &Value| {
                let per_operation = metrics.snapshot();
                let total_success: u64 = per_operation.iter().map(|entry| entry.success).sum();
                let total_failure: u64 = per_operation.iter().map(|entry| entry.failure).sum();
                // ADR-072: class totals, timing and a memory health snapshot, so
                // a dashboard can work without scraping a second surface.
                let classes: Vec<Value> = metrics
                    .class_snapshot()
                    .into_iter()
                    .map(|(class, success, failure)| {
                        serde_json::json!({
                            "class": class,
                            "success": success,
                            "failure": failure,
                        })
                    })
                    .collect();
                let durations: Vec<Value> = metrics
                    .duration_snapshot()
                    .into_iter()
                    .map(|(operation_id, count, millis)| {
                        serde_json::json!({
                            "operation_id": operation_id,
                            "count": count,
                            "total_ms": millis,
                        })
                    })
                    .collect();
                Ok(GatewayOutcome::data(serde_json::json!({
                    "total_success": total_success,
                    "total_failure": total_failure,
                    "per_operation": per_operation,
                    "classes": classes,
                    "durations": durations,
                    "memory_health": health.health_report(),
                })))
            }),
        )?;
    }
    {
        let llm = llm.clone();
        let memory = Arc::clone(memory);
        gateway.register(
            "system.capabilities",
            Arc::new(move |_ctx: &OpContext, _input: &Value| {
                let tools = manifest::tools();
                let domain_tools = tools.iter().filter(|tool| !tool.system).count();
                let system_tools = tools.iter().filter(|tool| tool.system).count();
                // Projected from the registry: every non-system domain appears,
                // in stable order, with its registered operation count.
                let mut domain_names: Vec<&str> = tools.iter().map(|tool| tool.domain).collect();
                domain_names.sort();
                domain_names.dedup();
                let domains = domain_names
                    .into_iter()
                    .filter(|domain| *domain != "system")
                    .map(|domain| {
                        (
                            domain.to_string(),
                            serde_json::json!(tools
                                .iter()
                                .filter(|tool| tool.domain == domain)
                                .count()),
                        )
                    })
                    .collect::<serde_json::Map<String, serde_json::Value>>();
                Ok(GatewayOutcome::data(serde_json::json!({
                    "spec_version": "0.2.1",
                    "api_major": 1,
                    "domains": domains,
                    "domain_operations": domain_tools,
                    "system_operations": system_tools,
                    "schemas": "preliminary (JSON Schemas are not claimed closed)",
                    "llm": llm,
                    "language": super::language_capability(&memory),
                })))
            }),
        )?;
    }

    gateway.register(
        "system.get_operation",
        Arc::new(move |_ctx: &OpContext, input: &Value| {
            let operation_id = input
                .get("operation_id")
                .and_then(Value::as_str)
                .ok_or_else(|| GatewayError::invalid_schema("operation_id is required"))?;
            let spec = ukma_contracts::generated::OPERATIONS
                .iter()
                .find(|spec| spec.operation_id == operation_id)
                .ok_or_else(|| GatewayError::not_found("operation"))?;
            Ok(GatewayOutcome::data(serde_json::json!({
                "operation_id": spec.operation_id,
                "api_major": spec.api_major,
                "operation_uri": spec.operation_uri,
                "request_schema": spec.request_schema,
                "response_schema": spec.response_schema,
                "required_scopes": spec.required_scopes,
                "error_codes": spec.error_codes,
                "events": spec.events,
                "mcp_tool": spec.mcp_tool,
                "rest": spec.server_method,
                "tests": spec.tests,
            })))
        }),
    )?;

    {
        let jobs = jobs.clone();
        gateway.register(
            "system.get_job",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                let job_id = input
                    .get("job_id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| GatewayError::invalid_schema("job_id is required"))?;
                let record = jobs
                    .get(&ctx.scope.tenant_id, &ctx.scope.project_id, job_id)
                    .ok_or_else(|| GatewayError::new("JOB_NOT_FOUND", "job not found", false))?;
                Ok(GatewayOutcome::data(record.json()))
            }),
        )?;
    }

    {
        let jobs_before_cancel = jobs.clone();
        let jobs = jobs.clone();
        let document = Arc::clone(document);
        gateway.register(
            "system.cancel_job",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                let job_id = input
                    .get("job_id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| GatewayError::invalid_schema("job_id is required"))?;
                let record = jobs.cancel(&ctx.scope.tenant_id, &ctx.scope.project_id, job_id)?;
                // A running `system.reindex` is a background walk: signal its
                // domain job too, so the walk stops before its next document
                // (the index record is already marked cancelled above).
                if record.kind == "system.reindex" {
                    document.cancel_system_reindex(&record.job_id);
                }
                Ok(GatewayOutcome::data(record.json()).with_warning(
                    "cancellation stops further work; committed canonical data is kept",
                ))
            }),
        )?;
        // `ukma://` namespace readers (ADR-067). They resolve against the same
        // memory service the domain operations use, and refuse any URI outside
        // the caller's tenant/project.
        let namespaced = Arc::clone(memory);
        gateway.register(
            "system.namespace_ls",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                let uri = input
                    .get("uri")
                    .and_then(Value::as_str)
                    .ok_or_else(|| GatewayError::invalid_schema("uri is required"))?;
                let limit = input.get("limit").and_then(Value::as_u64).unwrap_or(50) as u32;
                Ok(GatewayOutcome::data(crate::namespace::ls(
                    &namespaced,
                    &ctx.to_request_context(),
                    uri,
                    limit,
                )?))
            }),
        )?;
        let walker = Arc::clone(memory);
        gateway.register(
            "system.namespace_tree",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                let uri = input
                    .get("uri")
                    .and_then(Value::as_str)
                    .ok_or_else(|| GatewayError::invalid_schema("uri is required"))?;
                let depth = input.get("depth").and_then(Value::as_u64).unwrap_or(2) as u32;
                Ok(GatewayOutcome::data(crate::namespace::tree(
                    &walker,
                    &ctx.to_request_context(),
                    uri,
                    depth,
                )?))
            }),
        )?;
        let statter = Arc::clone(memory);
        gateway.register(
            "system.namespace_stat",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                let uri = input
                    .get("uri")
                    .and_then(Value::as_str)
                    .ok_or_else(|| GatewayError::invalid_schema("uri is required"))?;
                Ok(GatewayOutcome::data(crate::namespace::stat(
                    &statter,
                    &ctx.to_request_context(),
                    uri,
                )?))
            }),
        )?;
        let grepper = Arc::clone(memory);
        gateway.register(
            "system.namespace_grep",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                let uri = input
                    .get("uri")
                    .and_then(Value::as_str)
                    .ok_or_else(|| GatewayError::invalid_schema("uri is required"))?;
                let pattern = input
                    .get("pattern")
                    .and_then(Value::as_str)
                    .ok_or_else(|| GatewayError::invalid_schema("pattern is required"))?;
                let limit = input.get("limit").and_then(Value::as_u64).unwrap_or(50) as u32;
                Ok(GatewayOutcome::data(crate::namespace::grep(
                    &grepper,
                    &ctx.to_request_context(),
                    uri,
                    pattern,
                    limit,
                )?))
            }),
        )?;
        // Identity: accounts, users, keys and ACL grants (ADR-068). The
        // directory is owned by `Services` so HTTP admission can resolve keys
        // against the same store (M9-S17-T7).
        let directory = Arc::clone(directory);
        let accounts = Arc::clone(&directory);
        gateway.register(
            "system.account_create",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                require_key_admin(ctx)?;
                let field = |name: &str| {
                    input
                        .get(name)
                        .and_then(Value::as_str)
                        .ok_or_else(|| GatewayError::invalid_schema(format!("{name} is required")))
                };
                let account_id = field("account_id")?;
                let tenant_id = field("tenant_id")?;
                let name = field("name")?;
                let mut directory = ukma_types::lock::lock_recover(&accounts);
                let account = directory
                    .create_account(account_id, tenant_id, name, now_seconds())
                    .map_err(directory_error)?;
                Ok(GatewayOutcome::data(serde_json::json!({
                    "account_id": account.account_id,
                    "tenant_id": account.tenant_id,
                    "created": true,
                })))
            }),
        )?;
        let listing = Arc::clone(&directory);
        gateway.register(
            "system.account_list",
            Arc::new(move |ctx: &OpContext, _input: &Value| {
                let directory = ukma_types::lock::lock_recover(&listing);
                let rows: Vec<Value> = directory
                    .accounts(&ctx.scope.tenant_id)
                    .into_iter()
                    .map(|account| {
                        serde_json::json!({
                            "account_id": account.account_id,
                            "tenant_id": account.tenant_id,
                            "name": account.name,
                            "created_at": crate::handlers::epoch_rfc3339(account.created_at),
                        })
                    })
                    .collect();
                Ok(GatewayOutcome::data(
                    serde_json::json!({ "accounts": rows }),
                ))
            }),
        )?;
        let creators = Arc::clone(&directory);
        gateway.register(
            "system.user_create",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                require_key_admin(ctx)?;
                let field = |name: &str| {
                    input
                        .get(name)
                        .and_then(Value::as_str)
                        .ok_or_else(|| GatewayError::invalid_schema(format!("{name} is required")))
                };
                let role_token = field("role")?;
                let role = ukma_security::Role::parse(role_token)
                    .ok_or_else(|| GatewayError::new("INVALID_ARGUMENT", "unknown role", false))?;
                let mut directory = ukma_types::lock::lock_recover(&creators);
                let user = directory
                    .create_user(
                        field("account_id")?,
                        field("user_id")?,
                        field("name")?,
                        role,
                        now_seconds(),
                    )
                    .map_err(directory_error)?;
                Ok(GatewayOutcome::data(serde_json::json!({
                    "user_id": user.user_id,
                    "account_id": user.account_id,
                    "role": user.role.as_str(),
                })))
            }),
        )?;
        let users = Arc::clone(&directory);
        gateway.register(
            "system.user_list",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                let account_id = input
                    .get("account_id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| GatewayError::invalid_schema("account_id is required"))?;
                let directory = ukma_types::lock::lock_recover(&users);
                // An account outside the caller's tenant is invisible, not
                // merely empty: listing users must not widen the tenant.
                let visible = directory
                    .account(account_id)
                    .is_some_and(|account| account.tenant_id == ctx.scope.tenant_id);
                if !visible {
                    return Err(GatewayError::new("NOT_FOUND", "account not found", false));
                }
                let rows: Vec<Value> = directory
                    .users(account_id)
                    .into_iter()
                    .map(|user| {
                        serde_json::json!({
                            "user_id": user.user_id,
                            "account_id": user.account_id,
                            "name": user.name,
                            "role": user.role.as_str(),
                        })
                    })
                    .collect();
                Ok(GatewayOutcome::data(serde_json::json!({ "users": rows })))
            }),
        )?;
        let granting = Arc::clone(&directory);
        gateway.register(
            "system.acl_grant",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                require_key_admin(ctx)?;
                let text = |name: &str| {
                    input
                        .get(name)
                        .and_then(Value::as_str)
                        .ok_or_else(|| GatewayError::invalid_schema(format!("{name} is required")))
                };
                let mut actions = Vec::new();
                for token in input
                    .get("actions")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default()
                {
                    let token = token.as_str().unwrap_or_default();
                    let action = ukma_security::Action::parse(token).ok_or_else(|| {
                        GatewayError::new("INVALID_ARGUMENT", "unknown ACL action", false)
                    })?;
                    actions.push(action);
                }
                // An optional `group` targets a named user set (ADR-112):
                // only the group's members inherit the grant, and a direct
                // decision dominates it.
                let group_token = input
                    .get("group")
                    .and_then(Value::as_str)
                    .filter(|group| !group.trim().is_empty());
                let mut directory = ukma_types::lock::lock_recover(&granting);
                let grant = match group_token {
                    Some(group) => {
                        let group_row = directory.group(group).cloned().ok_or_else(|| {
                            GatewayError::new(
                                "NOT_FOUND",
                                format!("group {group} not found"),
                                false,
                            )
                        })?;
                        if group_row.account_id != text("account_id")? {
                            return Err(GatewayError::new(
                                "INVALID_ARGUMENT",
                                format!(
                                    "group {group} belongs to {} and cannot be granted into {}",
                                    group_row.account_id,
                                    text("account_id")?
                                ),
                                false,
                            ));
                        }
                        directory
                            .grant_to(
                                &group_row,
                                text("grant_id")?,
                                text("prefix")?,
                                actions,
                                now_seconds(),
                            )
                            .map_err(directory_error)?
                    }
                    None => directory
                        .grant(
                            text("account_id")?,
                            text("grant_id")?,
                            text("prefix")?,
                            actions,
                            now_seconds(),
                        )
                        .map_err(directory_error)?,
                };
                Ok(GatewayOutcome::data(serde_json::json!({
                    "grant_id": grant.grant_id,
                    "prefix": grant.prefix,
                    "group": grant.group,
                    "actions": grant.actions.iter().map(|a| a.as_str()).collect::<Vec<_>>(),
                })))
            }),
        )?;
        let revoking = Arc::clone(&directory);
        gateway.register(
            "system.acl_revoke",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                require_key_admin(ctx)?;
                let grant_id = input
                    .get("grant_id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| GatewayError::invalid_schema("grant_id is required"))?;
                let mut directory = ukma_types::lock::lock_recover(&revoking);
                directory.revoke_grant(grant_id).map_err(directory_error)?;
                Ok(GatewayOutcome::data(
                    serde_json::json!({ "grant_id": grant_id, "revoked": true }),
                ))
            }),
        )?;
        // -- groups (ADR-112, S12-S13) ----------------------------------------
        // Named user sets with advisory ACL inheritance: a direct decision
        // dominates the group grants, membership changes are audit-trailed,
        // and deleting a non-empty group is FORBIDDEN, naming it.
        let group_creating = Arc::clone(&directory);
        gateway.register(
            "system.group_create",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                require_key_admin(ctx)?;
                let text = |name: &str| {
                    input
                        .get(name)
                        .and_then(Value::as_str)
                        .ok_or_else(|| GatewayError::invalid_schema(format!("{name} is required")))
                };
                let account_id = text("account_id")?;
                let tenant = ctx.scope.tenant_id.clone();
                let mut directory = ukma_types::lock::lock_recover(&group_creating);
                let account = directory.account(account_id).cloned().ok_or_else(|| {
                    GatewayError::new(
                        "NOT_FOUND",
                        format!("account {account_id} not found"),
                        false,
                    )
                })?;
                if account.tenant_id != tenant {
                    return Err(GatewayError::new(
                        "FORBIDDEN",
                        format!("account {account_id} belongs to a different tenant"),
                        false,
                    ));
                }
                let group = directory
                    .create_group(account_id, text("group_id")?, text("name")?, now_seconds())
                    .map_err(directory_error)?;
                Ok(GatewayOutcome::data(serde_json::json!({
                    "group_id": group.group_id,
                    "account_id": group.account_id,
                    "name": group.name,
                    "member_count": group.members.len(),
                })))
            }),
        )?;
        let group_listing = Arc::clone(&directory);
        gateway.register(
            "system.group_list",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                require_key_admin(ctx)?;
                let account_id = input
                    .get("account_id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| GatewayError::invalid_schema("account_id is required"))?;
                let directory = ukma_types::lock::lock_recover(&group_listing);
                // An account outside the caller's tenant is invisible, not
                // merely empty (as for the user list).
                let visible = directory
                    .account(account_id)
                    .is_some_and(|account| account.tenant_id == ctx.scope.tenant_id);
                if !visible {
                    return Err(GatewayError::new("NOT_FOUND", "account not found", false));
                }
                let rows: Vec<Value> = directory
                    .groups(account_id)
                    .into_iter()
                    .map(|group| {
                        serde_json::json!({
                            "group_id": group.group_id,
                            "name": group.name,
                            "member_count": group.members.len(),
                            "created_at": group.created_at,
                        })
                    })
                    .collect();
                Ok(GatewayOutcome::data(serde_json::json!({ "groups": rows })))
            }),
        )?;
        let group_deleting = Arc::clone(&directory);
        gateway.register(
            "system.group_delete",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                require_key_admin(ctx)?;
                let group_id = input
                    .get("group_id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| GatewayError::invalid_schema("group_id is required"))?;
                let tenant = ctx.scope.tenant_id.clone();
                let mut directory = ukma_types::lock::lock_recover(&group_deleting);
                let group = directory.group(group_id).cloned().ok_or_else(|| {
                    GatewayError::new("NOT_FOUND", format!("group {group_id} not found"), false)
                })?;
                let account = directory
                    .account(&group.account_id)
                    .cloned()
                    .expect("the group's account is stored with the group");
                if account.tenant_id != tenant {
                    return Err(GatewayError::new(
                        "FORBIDDEN",
                        format!("group {group_id} belongs to a different tenant"),
                        false,
                    ));
                }
                // Deleting an empty group also removes its grants (a grant on a
                // deleted group is a dangling reference, ADR-112).
                let removed = directory
                    .delete_group(group_id, now_seconds())
                    .map_err(directory_error)?;
                Ok(GatewayOutcome::data(serde_json::json!({
                    "group_id": removed.group_id,
                    "deleted": true,
                })))
            }),
        )?;
        let group_membership = Arc::clone(&directory);
        gateway.register(
            "system.group_members",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                require_key_admin(ctx)?;
                let text = |name: &str| {
                    input
                        .get(name)
                        .and_then(Value::as_str)
                        .ok_or_else(|| GatewayError::invalid_schema(format!("{name} is required")))
                };
                let group_id = text("group_id")?;
                let action = text("action")?;
                let tenant = ctx.scope.tenant_id.clone();
                let mut directory = ukma_types::lock::lock_recover(&group_membership);
                let group = directory.group(group_id).cloned().ok_or_else(|| {
                    GatewayError::new("NOT_FOUND", format!("group {group_id} not found"), false)
                })?;
                let account = directory
                    .account(&group.account_id)
                    .cloned()
                    .expect("the group's account is stored with the group");
                if account.tenant_id != tenant {
                    return Err(GatewayError::new(
                        "FORBIDDEN",
                        format!("group {group_id} belongs to a different tenant"),
                        false,
                    ));
                }
                match action {
                    "list" => Ok(GatewayOutcome::data(serde_json::json!({
                        "group_id": group.group_id,
                        "members": group.members.iter().collect::<Vec<_>>(),
                    }))),
                    "add" => {
                        let user_id = text("user_id")?;
                        let updated = directory
                            .add_member(group_id, user_id, now_seconds())
                            .map_err(directory_error)?;
                        Ok(GatewayOutcome::data(serde_json::json!({
                            "group_id": updated.group_id,
                            "user_id": user_id,
                            "member_count": updated.members.len(),
                            "members": updated.members.iter().collect::<Vec<_>>(),
                        })))
                    }
                    "remove" => {
                        let user_id = text("user_id")?;
                        let updated = directory
                            .remove_member(group_id, user_id, now_seconds())
                            .map_err(directory_error)?;
                        Ok(GatewayOutcome::data(serde_json::json!({
                            "group_id": updated.group_id,
                            "user_id": user_id,
                            "member_count": updated.members.len(),
                            "members": updated.members.iter().collect::<Vec<_>>(),
                        })))
                    }
                    _ => Err(GatewayError::new(
                        "INVALID_ARGUMENT",
                        format!("unknown group_members action {action}"),
                        false,
                    )),
                }
            }),
        )?;
        // -- memory templates + user freeze (ADR-112, S12-S14) ---------------
        // The per-memory-type tri-state (deployment defaults -> account
        // override -> restore) and the soft-lock state machine (UNFROZEN ->
        // FROZEN -> UNFROZEN; USER_FROZEN rejects new writes, data intact,
        // unfreeze restores).
        let template_listing = Arc::clone(&directory);
        gateway.register(
            "system.template_list",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                require_key_admin(ctx)?;
                let account_id = input
                    .get("account_id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| GatewayError::invalid_schema("account_id is required"))?;
                let directory = ukma_types::lock::lock_recover(&template_listing);
                // An account outside the caller's tenant is invisible, not
                // merely empty (as for the group list).
                let visible = directory
                    .account(account_id)
                    .is_some_and(|account| account.tenant_id == ctx.scope.tenant_id);
                if !visible {
                    return Err(GatewayError::new("NOT_FOUND", "account not found", false));
                }
                let rows: Vec<Value> = directory
                    .template_kinds()
                    .into_iter()
                    .filter_map(|kind| {
                        let default = directory.template_default(&kind)?.clone();
                        let (effective, source) =
                            directory.effective_template(account_id, &kind)?;
                        Some(serde_json::json!({
                            "kind": kind,
                            "default": default,
                            "effective": effective,
                            "source": source,
                        }))
                    })
                    .collect();
                Ok(GatewayOutcome::data(
                    serde_json::json!({ "templates": rows }),
                ))
            }),
        )?;
        let template_getting = Arc::clone(&directory);
        gateway.register(
            "system.template_get",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                require_key_admin(ctx)?;
                let text = |name: &str| {
                    input
                        .get(name)
                        .and_then(Value::as_str)
                        .ok_or_else(|| GatewayError::invalid_schema(format!("{name} is required")))
                };
                let account_id = text("account_id")?;
                let kind = text("kind")?;
                let directory = ukma_types::lock::lock_recover(&template_getting);
                // An account outside the caller's tenant is invisible.
                let visible = directory
                    .account(account_id)
                    .is_some_and(|account| account.tenant_id == ctx.scope.tenant_id);
                if !visible {
                    return Err(GatewayError::new("NOT_FOUND", "account not found", false));
                }
                if directory.template_default(kind).is_none() {
                    return Err(GatewayError::new(
                        "NOT_FOUND",
                        format!("template for {kind} not found"),
                        false,
                    ));
                }
                let default = directory.template_default(kind).expect("checked").clone();
                let (effective, source) = directory
                    .effective_template(account_id, kind)
                    .expect("the kind has a default");
                Ok(GatewayOutcome::data(serde_json::json!({
                    "kind": kind,
                    "default": default,
                    "effective": effective,
                    "source": source,
                })))
            }),
        )?;
        let template_publishing = Arc::clone(&directory);
        gateway.register(
            "system.template_publish",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                require_key_admin(ctx)?;
                let text = |name: &str| {
                    input
                        .get(name)
                        .and_then(Value::as_str)
                        .ok_or_else(|| GatewayError::invalid_schema(format!("{name} is required")))
                };
                let account_id = text("account_id")?;
                let kind = text("kind")?;
                let template_value = input
                    .get("template")
                    .ok_or_else(|| GatewayError::invalid_schema("template is required"))?;
                let template: ukma_security::Template =
                    serde_json::from_value(template_value.clone())
                        .map_err(|_| GatewayError::invalid_schema("template is malformed"))?;
                let tenant = ctx.scope.tenant_id.clone();
                let mut directory = ukma_types::lock::lock_recover(&template_publishing);
                let account = directory.account(account_id).cloned().ok_or_else(|| {
                    GatewayError::new(
                        "NOT_FOUND",
                        format!("account {account_id} not found"),
                        false,
                    )
                })?;
                if account.tenant_id != tenant {
                    return Err(GatewayError::new(
                        "FORBIDDEN",
                        format!("account {account_id} belongs to a different tenant"),
                        false,
                    ));
                }
                directory
                    .publish_template_override(account_id, kind, &template, now_seconds())
                    .map_err(directory_error)?;
                Ok(GatewayOutcome::data(serde_json::json!({
                    "account_id": account_id,
                    "kind": kind,
                    "source": "override",
                })))
            }),
        )?;
        let template_deleting = Arc::clone(&directory);
        gateway.register(
            "system.template_delete",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                require_key_admin(ctx)?;
                let text = |name: &str| {
                    input
                        .get(name)
                        .and_then(Value::as_str)
                        .ok_or_else(|| GatewayError::invalid_schema(format!("{name} is required")))
                };
                let account_id = text("account_id")?;
                let kind = text("kind")?;
                let tenant = ctx.scope.tenant_id.clone();
                let mut directory = ukma_types::lock::lock_recover(&template_deleting);
                let account = directory.account(account_id).cloned().ok_or_else(|| {
                    GatewayError::new(
                        "NOT_FOUND",
                        format!("account {account_id} not found"),
                        false,
                    )
                })?;
                if account.tenant_id != tenant {
                    return Err(GatewayError::new(
                        "FORBIDDEN",
                        format!("account {account_id} belongs to a different tenant"),
                        false,
                    ));
                }
                directory
                    .delete_template_override(account_id, kind, now_seconds())
                    .map_err(directory_error)?;
                Ok(GatewayOutcome::data(serde_json::json!({
                    "account_id": account_id,
                    "kind": kind,
                    "source": "default",
                })))
            }),
        )?;
        let user_freezing = Arc::clone(&directory);
        gateway.register(
            "system.user_freeze",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                require_key_admin(ctx)?;
                let text = |name: &str| {
                    input
                        .get(name)
                        .and_then(Value::as_str)
                        .ok_or_else(|| GatewayError::invalid_schema(format!("{name} is required")))
                };
                let account_id = text("account_id")?;
                let user_id = text("user_id")?;
                let action = text("action")?;
                let tenant = ctx.scope.tenant_id.clone();
                let mut directory = ukma_types::lock::lock_recover(&user_freezing);
                let account = directory.account(account_id).cloned().ok_or_else(|| {
                    GatewayError::new(
                        "NOT_FOUND",
                        format!("account {account_id} not found"),
                        false,
                    )
                })?;
                if account.tenant_id != tenant {
                    return Err(GatewayError::new(
                        "FORBIDDEN",
                        format!("account {account_id} belongs to a different tenant"),
                        false,
                    ));
                }
                let state = match action {
                    "freeze" => {
                        directory
                            .freeze_user(account_id, user_id, now_seconds())
                            .map_err(directory_error)?;
                        "FROZEN"
                    }
                    "unfreeze" => {
                        directory
                            .unfreeze_user(account_id, user_id, now_seconds())
                            .map_err(directory_error)?;
                        "UNFROZEN"
                    }
                    _ => {
                        return Err(GatewayError::new(
                            "INVALID_ARGUMENT",
                            format!("unknown user_freeze action {action}"),
                            false,
                        ));
                    }
                };
                Ok(GatewayOutcome::data(serde_json::json!({
                    "account_id": account_id,
                    "user_id": user_id,
                    "state": state,
                })))
            }),
        )?;
        let issuing = Arc::clone(&directory);
        gateway.register(
            "system.key_issue",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                require_key_admin(ctx)?;
                let text = |name: &str| {
                    input
                        .get(name)
                        .and_then(Value::as_str)
                        .ok_or_else(|| GatewayError::invalid_schema(format!("{name} is required")))
                };
                let scopes: Vec<String> = input
                    .get("scopes")
                    .and_then(Value::as_array)
                    .map(|rows| {
                        rows.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default();
                let mut directory = ukma_types::lock::lock_recover(&issuing);
                let (key, clear) = directory
                    .issue_key(text("user_id")?, text("key_id")?, scopes, now_seconds())
                    .map_err(directory_error)?;
                // The clear text is returned exactly once: nothing stores it.
                Ok(GatewayOutcome::data(serde_json::json!({
                    "key_id": key.key_id,
                    "user_id": key.user_id,
                    "api_key": clear,
                }))
                .with_warning("the API key is shown once and never stored"))
            }),
        )?;
        let revoking_keys = Arc::clone(&directory);
        gateway.register(
            "system.key_revoke",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                require_key_admin(ctx)?;
                let key_id = input
                    .get("key_id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| GatewayError::invalid_schema("key_id is required"))?;
                let mut directory = ukma_types::lock::lock_recover(&revoking_keys);
                let key = directory
                    .revoke_key(key_id, now_seconds())
                    .map_err(directory_error)?;
                Ok(GatewayOutcome::data(serde_json::json!({
                    "key_id": key.key_id,
                    "revoked": true,
                    "revoked_at": key.revoked_at.map(crate::handlers::epoch_rfc3339),
                })))
            }),
        )?;
        let listed = JobIndex::clone(&jobs_before_cancel);
        gateway.register(
            "system.list_jobs",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                let limit = input
                    .get("limit")
                    .and_then(Value::as_u64)
                    .unwrap_or(50)
                    .clamp(1, 200) as usize;
                let kind = input.get("kind").and_then(Value::as_str);
                let records = listed.list(&ctx.scope.tenant_id, &ctx.scope.project_id, kind, limit);
                let rows: Vec<Value> = records.iter().map(|record| record.json()).collect();
                Ok(GatewayOutcome::data(serde_json::json!({
                    "jobs": rows,
                    "total": records.len(),
                })))
            }),
        )?;
        // `system.run_job` runs one maintenance kind synchronously and records
        // the outcome. A kind this build cannot run is reported as
        // `CAPABILITY_UNAVAILABLE`, never as a silent success.
        let runner = memory.clone();
        let recorded = JobIndex::clone(&jobs_before_cancel);
        gateway.register(
            "system.run_job",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                let kind_token = input
                    .get("kind")
                    .and_then(Value::as_str)
                    .ok_or_else(|| GatewayError::invalid_schema("kind is required"))?;
                let kind = memory_domain::jobs::JobKind::parse(kind_token).ok_or_else(|| {
                    // A well-formed request naming an unknown kind is an
                    // argument error, not a schema error.
                    GatewayError::new(
                        "INVALID_ARGUMENT",
                        format!("unknown job kind `{kind_token}`"),
                        false,
                    )
                })?;
                let maintenance = ukma_worker::Maintenance::new(runner.clone());
                let outcome = maintenance
                    .run(kind, None)
                    .map_err(crate::error::from_domain)?;
                let record = JobRecord {
                    job_id: String::new(),
                    tenant_id: ctx.scope.tenant_id.clone(),
                    project_id: ctx.scope.project_id.clone(),
                    kind: kind.as_str().to_string(),
                    stage: "succeeded".to_string(),
                    canonical_committed: true,
                    cancellable: false,
                    cancelled: false,
                    diagnostics: vec![outcome.summary.clone()],
                };
                recorded.record(record);
                let job_id = recorded
                    .list(
                        &ctx.scope.tenant_id,
                        &ctx.scope.project_id,
                        Some(kind.as_str()),
                        1,
                    )
                    .first()
                    .map(|job| job.job_id.clone())
                    .unwrap_or_default();
                Ok(GatewayOutcome::data(serde_json::json!({
                    "job_id": job_id,
                    "kind": kind.as_str(),
                    "status": "succeeded",
                    "summary": outcome.summary,
                    "touched": outcome.touched,
                    "checkpoint": outcome.checkpoint,
                })))
            }),
        )?;
    }
    // `system.pack_export` writes one portable pack of the canonical state.
    //
    // The pack is verified before it is stored: a store that accepted a damaged
    // pack would make every later restore a gamble.
    {
        let exporting = Arc::clone(packs);
        let exporting_memory = Arc::clone(memory);
        gateway.register(
            "system.pack_export",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                require_manage(ctx)?;
                let kind = ukma_pack::PackKind::parse(
                    input.get("kind").and_then(Value::as_str).unwrap_or("full"),
                )
                .map_err(pack_error)?;
                let encrypt = input
                    .get("encrypt")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let include_derived = input
                    .get("include_derived")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let now = now_seconds();
                let pack_id = input
                    .get("pack_id")
                    .and_then(Value::as_str)
                    .filter(|value| !value.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("{}-{now}", kind.as_str()));
                let snapshot = exporting_memory.snapshot_state();
                let request = ukma_pack::ExportRequest {
                    pack_id: pack_id.clone(),
                    kind,
                    created_by: "system.pack_export".to_string(),
                    created_at: now,
                    encrypt,
                    includes_derived: include_derived,
                };
                let pack = ukma_pack::export(&snapshot, &request, pack_cipher().as_ref())
                    .map_err(pack_error)?;
                pack.verify().map_err(pack_error)?;
                let bytes = pack.to_bytes().map_err(pack_error)?.len() as u64;
                exporting.put(&pack).map_err(pack_error)?;
                if let Err(error) = exporting_memory.emit_pack_completed(&PackCompleted {
                    pack_id: &pack.manifest.pack_id,
                    kind: pack.manifest.kind.as_str(),
                    direction: "export",
                    entries: pack.manifest.entries,
                    digest: &pack.manifest.digest,
                    encrypted: pack.manifest.encryption.is_some(),
                    revision: snapshot.generation,
                }) {
                    eprintln!("ukma: pack event delivery failed: {error}");
                }
                let mut data = serde_json::Map::new();
                data.insert(
                    "pack_id".into(),
                    Value::String(pack.manifest.pack_id.clone()),
                );
                data.insert(
                    "kind".into(),
                    Value::String(pack.manifest.kind.as_str().to_string()),
                );
                data.insert(
                    "spec_version".into(),
                    Value::String(pack.manifest.spec_version.clone()),
                );
                data.insert("entries".into(), Value::from(pack.manifest.entries));
                data.insert(
                    "counts".into(),
                    serde_json::to_value(&pack.manifest.counts).unwrap_or(Value::Null),
                );
                data.insert("digest".into(), Value::String(pack.manifest.digest.clone()));
                data.insert("bytes".into(), Value::from(bytes));
                data.insert(
                    "encrypted".into(),
                    Value::Bool(pack.manifest.encryption.is_some()),
                );
                if let Some(encryption) = &pack.manifest.encryption {
                    data.insert("key_id".into(), Value::String(encryption.key_id.clone()));
                }
                data.insert("revision".into(), Value::from(snapshot.generation));
                Ok(GatewayOutcome::data(Value::Object(data)))
            }),
        )?;
    }
    // `system.pack_import` applies a stored pack. Verification runs to
    // completion first, so a damaged pack leaves the scope untouched.
    {
        let importing = Arc::clone(packs);
        let importing_memory = Arc::clone(memory);
        gateway.register(
            "system.pack_import",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                require_manage(ctx)?;
                let pack_id = input
                    .get("pack_id")
                    .and_then(Value::as_str)
                    .filter(|value| !value.is_empty())
                    .ok_or_else(|| GatewayError::invalid_schema("pack_id is required"))?;
                let policy = ukma_pack::ConflictPolicy::parse(
                    input
                        .get("conflict")
                        .and_then(Value::as_str)
                        .unwrap_or("skip"),
                )
                .map_err(pack_error)?;
                let resume_after = input.get("resume_after").and_then(Value::as_str);
                let pack = importing.get(pack_id).map_err(pack_error)?.ok_or_else(|| {
                    GatewayError::new(
                        "NOT_FOUND",
                        format!("pack `{pack_id}` is not stored"),
                        false,
                    )
                })?;
                let entries =
                    ukma_pack::open_entries(&pack, pack_cipher().as_ref()).map_err(pack_error)?;
                let mut next = importing_memory.snapshot_state();
                let report =
                    ukma_pack::apply_entries(&mut next, &entries, policy, resume_after, pack_id)
                        .map_err(pack_error)?;
                importing_memory.apply_state(&next);
                if let Err(error) = importing_memory.emit_pack_completed(&PackCompleted {
                    pack_id,
                    kind: pack.manifest.kind.as_str(),
                    direction: "import",
                    entries: pack.manifest.entries,
                    digest: &pack.manifest.digest,
                    encrypted: pack.manifest.encryption.is_some(),
                    revision: next.generation,
                }) {
                    eprintln!("ukma: pack event delivery failed: {error}");
                }
                let mut data = serde_json::Map::new();
                data.insert("pack_id".into(), Value::String(pack_id.to_string()));
                data.insert("verified".into(), Value::Bool(true));
                data.insert("applied".into(), Value::from(report.applied as u64));
                data.insert("skipped".into(), Value::from(report.skipped as u64));
                data.insert("overwritten".into(), Value::from(report.overwritten as u64));
                data.insert("renamed".into(), Value::from(report.renamed as u64));
                data.insert("remaining".into(), Value::from(report.remaining as u64));
                if let Some(cursor) = &report.cursor {
                    data.insert("cursor".into(), Value::String(cursor.clone()));
                }
                data.insert("revision".into(), Value::from(next.generation));
                Ok(GatewayOutcome::data(Value::Object(data)))
            }),
        )?;
    }
    // Global snapshot ops (ADR-105 / ADR-106; OpenViking global-snapshot
    // parity). The service methods take `&RequestContext`; `typed` decodes
    // the operation input, rebuilds the context from the envelope and
    // encodes the receipt, mapping the domain error to a gateway error.
    {
        let svc = Arc::clone(memory);
        gateway.register(
            "system.snapshot_commit",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                typed(ctx, input, |request_context, request: SnapshotCommit| {
                    svc.snapshot_commit(request_context, &request)
                        .map_err(from_domain)
                })
            }),
        )?;
    }
    {
        let svc = Arc::clone(memory);
        gateway.register(
            "system.snapshot_diff",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                typed(ctx, input, |request_context, request: SnapshotDiff| {
                    svc.snapshot_diff(request_context, &request)
                        .map_err(from_domain)
                })
            }),
        )?;
    }
    {
        let svc = Arc::clone(memory);
        gateway.register(
            "system.snapshot_restore",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                typed(ctx, input, |request_context, request: SnapshotRestore| {
                    svc.snapshot_restore(request_context, &request)
                        .map_err(from_domain)
                })
            }),
        )?;
    }
    {
        let svc = Arc::clone(memory);
        gateway.register(
            "system.snapshot_ignore_rules",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                typed(
                    ctx,
                    input,
                    |request_context, request: SnapshotIgnoreRules| {
                        svc.snapshot_ignore_rules(request_context, &request)
                            .map_err(from_domain)
                    },
                )
            }),
        )?;
    }
    {
        let svc = Arc::clone(memory);
        gateway.register(
            "system.snapshot_log",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                typed(ctx, input, |request_context, request: SnapshotLog| {
                    svc.snapshot_log(request_context, &request)
                        .map_err(from_domain)
                })
            }),
        )?;
    }
    {
        let svc = Arc::clone(memory);
        gateway.register(
            "system.snapshot_versions",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                typed(ctx, input, |request_context, request: SnapshotVersions| {
                    svc.snapshot_versions(request_context, &request)
                        .map_err(from_domain)
                })
            }),
        )?;
    }
    {
        let svc = Arc::clone(memory);
        gateway.register(
            "system.snapshot_show",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                typed(ctx, input, |request_context, request: SnapshotShow| {
                    svc.snapshot_show(request_context, &request)
                        .map_err(from_domain)
                })
            }),
        )?;
    }
    {
        let svc = Arc::clone(memory);
        gateway.register(
            "system.snapshot_diff_paths",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                typed(ctx, input, |request_context, request: SnapshotDiffPaths| {
                    svc.snapshot_diff_paths(request_context, &request)
                        .map_err(from_domain)
                })
            }),
        )?;
    }
    // S12-S08 (G-208): whole-scope re-index as a cancellable background job.
    // The job lives in the document service's job manager; it is mirrored into
    // the gateway job index so `system.get_job` can observe it like any other
    // job: first `running` (cancellable), then the terminal `ready` /
    // `cancelled` / `failed` with the walk's counts in its diagnostics. The
    // response is the receipt (`state: "running"`): the walk continues in the
    // background and `system.cancel_job` stops it before its next document.
    {
        let document = Arc::clone(document);
        let jobs = jobs.clone();
        gateway.register(
            "system.reindex",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                let request_context = ctx.to_request_context();
                let request: ReindexSystem = decode(input)?;
                let receipt = document
                    .begin_system_reindex(&request_context, &request)
                    .map_err(from_domain)?;
                let job_id = receipt.job_id.clone();
                let tenant_id = request_context.scope.tenant_id.clone();
                let project_id = request_context.scope.project_id.clone();
                jobs.record(JobRecord {
                    job_id: job_id.clone(),
                    tenant_id: tenant_id.clone(),
                    project_id: project_id.clone(),
                    kind: "system.reindex".to_string(),
                    stage: "running".to_string(),
                    canonical_committed: false,
                    cancellable: true,
                    cancelled: false,
                    diagnostics: vec![format!("{} document(s) in scope", receipt.total)],
                });
                let mode = request.mode;
                let background = Arc::clone(&document);
                let background_jobs = jobs.clone();
                // The fallback path (thread start failed) still needs its own
                // handles: the walk closure takes the originals.
                let fallback_ctx = request_context.clone();
                let fallback_job = job_id.clone();
                let fallback_tenant = tenant_id.clone();
                let fallback_project = project_id.clone();
                let spawned = std::thread::Builder::new()
                    .name("ukma-reindex".to_string())
                    .spawn(move || {
                        let record = match background.complete_system_reindex(
                            &request_context,
                            &job_id,
                            mode,
                        ) {
                            Ok(report) => {
                                let cancelled = report.cancelled;
                                let mut diagnostics = vec![
                                    format!("processed {} of {}", report.processed, report.total),
                                    format!("failed {}", report.failed),
                                ];
                                diagnostics.push(match report.checkpoint {
                                    Some(checkpoint) => format!("checkpoint {checkpoint}"),
                                    None => "no checkpoint".to_string(),
                                });
                                JobRecord {
                                    job_id,
                                    tenant_id,
                                    project_id,
                                    kind: "system.reindex".to_string(),
                                    stage: if cancelled {
                                        "cancelled".to_string()
                                    } else {
                                        "ready".to_string()
                                    },
                                    canonical_committed: true,
                                    cancellable: false,
                                    cancelled,
                                    diagnostics,
                                }
                            }
                            Err(error) => JobRecord {
                                job_id,
                                tenant_id,
                                project_id,
                                kind: "system.reindex".to_string(),
                                stage: "failed".to_string(),
                                canonical_committed: false,
                                cancellable: false,
                                cancelled: false,
                                diagnostics: vec![error.to_string()],
                            },
                        };
                        background_jobs.record(record);
                    });
                if spawned.is_err() {
                    // The background thread could not start: finish the walk on
                    // this thread rather than lose the job (a reported
                    // synchronous completion, never a silent drop).
                    let report = document
                        .complete_system_reindex(&fallback_ctx, &fallback_job, mode)
                        .map_err(from_domain)?;
                    let cancelled = report.cancelled;
                    jobs.record(JobRecord {
                        job_id: fallback_job,
                        tenant_id: fallback_tenant,
                        project_id: fallback_project,
                        kind: "system.reindex".to_string(),
                        stage: if cancelled { "cancelled" } else { "ready" }.to_string(),
                        canonical_committed: true,
                        cancellable: false,
                        cancelled,
                        diagnostics: vec![
                            format!("processed {} of {}", report.processed, report.total),
                            format!("failed {}", report.failed),
                        ],
                    });
                    return Ok(GatewayOutcome::data(encode(&report)?));
                }
                Ok(GatewayOutcome::data(encode(&receipt)?))
            }),
        )?;
    }

    // -- Gap-filling batch (cross-project agent coverage, 2026-12-17) --------

    let system_ops = Arc::clone(deps.system_ops);
    // `system.health` (SYS-41): compose the component states into one
    // overall view (a read; `system:read`).
    {
        let storage = storage.clone();
        let llm = llm.clone();
        let health = Arc::clone(memory);
        let packs = Arc::clone(packs);
        let directory = Arc::clone(directory);
        let ops = Arc::clone(&system_ops);
        gateway.register(
            "system.health",
            Arc::new(move |_ctx: &OpContext, _input: &Value| {
                let memory_health = health.health_report();
                let directory_ok = ukma_types::lock::lock_recover(&directory)
                    .root_account()
                    .is_some();
                let daemon_running = ops.lock().daemon_running;
                let overall = if storage.durable && directory_ok {
                    "healthy"
                } else {
                    "degraded"
                };
                Ok(GatewayOutcome::data(serde_json::json!({
                    "status": overall,
                    "components": {
                        "storage": { "durable": storage.durable, "profile": storage.profile },
                        "llm": llm,
                        "memory": memory_health,
                        "packs": { "configured": !packs.list().unwrap_or_default().is_empty() },
                        "directory": { "configured": directory_ok },
                        "daemon": { "running": daemon_running },
                    },
                })))
            }),
        )?;
    }
    // `system.daemon` (SYS-42): start / stop / inspect the in-process
    // daemon (an `update`; `system:manage`, `expected_etag`, idempotency).
    {
        let ops = Arc::clone(&system_ops);
        gateway.register(
            "system.daemon",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                let action = input
                    .get("action")
                    .and_then(Value::as_str)
                    .unwrap_or("status");
                match action {
                    "start" | "stop" | "status" => {}
                    other => {
                        return Err(GatewayError::invalid_schema(format!(
                            "action must be start, stop, or status (got `{other}`)"
                        )))
                    }
                }
                let fingerprint = format!("daemon|{action}");
                let mut inner = ops.lock();
                if action != "status" {
                    if let Some(replay) =
                        system_ops_guard("system.daemon", &inner, ctx, &fingerprint)?
                    {
                        return Ok(GatewayOutcome::data(replay));
                    }
                }
                match action {
                    "start" => inner.daemon_running = true,
                    "stop" => inner.daemon_running = false,
                    _ => {}
                }
                let result = serde_json::json!({
                    "action": action,
                    "running": inner.daemon_running,
                    "etag": system_ops_etag("system.daemon", &inner),
                });
                system_ops_remember(&mut inner, ctx, &fingerprint, result.clone());
                Ok(GatewayOutcome::data(result))
            }),
        )?;
    }
    // `system.unlock_index` (SYS-43): release a writer's index lock (an
    // `update`; `system:manage`, `expected_etag`, idempotency).
    {
        let ops = Arc::clone(&system_ops);
        gateway.register(
            "system.unlock_index",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                let index_id = input
                    .get("index_id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| GatewayError::invalid_schema("index_id is required"))?;
                let holder = input
                    .get("holder")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let fingerprint = format!("unlock|{index_id}|{holder}");
                let mut inner = ops.lock();
                if let Some(replay) =
                    system_ops_guard("system.unlock_index", &inner, ctx, &fingerprint)?
                {
                    return Ok(GatewayOutcome::data(replay));
                }
                let current = inner.locks.get(index_id).cloned();
                inner.locks.remove(index_id);
                let unlocked = current.as_deref() == Some(holder) || current.is_none();
                let result = serde_json::json!({
                    "index_id": index_id,
                    "unlocked": unlocked,
                    "holder": current,
                });
                system_ops_remember(&mut inner, ctx, &fingerprint, result.clone());
                Ok(GatewayOutcome::data(result))
            }),
        )?;
    }
    // `system.telemetry` (SYS-44): enable / disable telemetry (an
    // `update`; `system:manage`, `expected_etag`, idempotency).
    {
        let ops = Arc::clone(&system_ops);
        gateway.register(
            "system.telemetry",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                let enabled = input.get("enabled").and_then(Value::as_bool);
                let fingerprint = format!("telemetry|{enabled:?}");
                let mut inner = ops.lock();
                if let Some(replay) =
                    system_ops_guard("system.telemetry", &inner, ctx, &fingerprint)?
                {
                    return Ok(GatewayOutcome::data(replay));
                }
                if let Some(enabled) = enabled {
                    inner.telemetry_enabled = enabled;
                }
                let result = serde_json::json!({
                    "enabled": inner.telemetry_enabled,
                    "etag": system_ops_etag("system.telemetry", &inner),
                });
                system_ops_remember(&mut inner, ctx, &fingerprint, result.clone());
                Ok(GatewayOutcome::data(result))
            }),
        )?;
    }
    // `system.upgrade` (SYS-45): the upgrade action. It validates the
    // requested target first (an empty request is `INVALID_SCHEMA`); this
    // build wires no upgrade channel, so a well-formed request fails
    // closed naming the absence (never a silent no-op pretending an
    // upgrade ran).
    gateway.register(
        "system.upgrade",
        Arc::new(|_ctx: &OpContext, input: &Value| {
            input
                .get("target_version")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| GatewayError::invalid_schema("target_version is required"))?;
            Err(GatewayError::new(
                "CAPABILITY_UNAVAILABLE",
                "no upgrade channel is wired in this build",
                false,
            ))
        }),
    )?;
    // `system.uninit` (SYS-46): record an uninitialisation tombstone (a
    // `delete_tombstone`; `system:manage`, `expected_etag`, idempotency).
    {
        let ops = Arc::clone(&system_ops);
        gateway.register(
            "system.uninit",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                let target = input
                    .get("target")
                    .and_then(Value::as_str)
                    .ok_or_else(|| GatewayError::invalid_schema("target is required"))?;
                let fingerprint = format!("uninit|{target}");
                let mut inner = ops.lock();
                if let Some(replay) = system_ops_guard("system.uninit", &inner, ctx, &fingerprint)?
                {
                    return Ok(GatewayOutcome::data(replay));
                }
                let first = !inner.uninit_tombstones.iter().any(|t| t == target);
                if first {
                    inner.uninit_tombstones.push(target.to_string());
                }
                let result = serde_json::json!({
                    "target": target,
                    "tombstoned": true,
                    "new_tombstone": first,
                });
                system_ops_remember(&mut inner, ctx, &fingerprint, result.clone());
                Ok(GatewayOutcome::data(result))
            }),
        )?;
    }
    // `system.update_configuration` (SYS-47): set one configuration key (an
    // `update`; `system:manage`, `expected_etag`, idempotency).
    {
        let ops = Arc::clone(&system_ops);
        gateway.register(
            "system.update_configuration",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                let key = input
                    .get("key")
                    .and_then(Value::as_str)
                    .ok_or_else(|| GatewayError::invalid_schema("key is required"))?;
                let value = input
                    .get("value")
                    .cloned()
                    .ok_or_else(|| GatewayError::invalid_schema("value is required"))?;
                let fingerprint = format!("config|{key}|{value}");
                let mut inner = ops.lock();
                if let Some(replay) =
                    system_ops_guard("system.update_configuration", &inner, ctx, &fingerprint)?
                {
                    return Ok(GatewayOutcome::data(replay));
                }
                inner.config.insert(key.to_string(), value);
                inner.config_version += 1;
                let result = serde_json::json!({
                    "key": key,
                    "version": inner.config_version,
                    "etag": system_ops_etag("system.update_configuration", &inner),
                });
                system_ops_remember(&mut inner, ctx, &fingerprint, result.clone());
                Ok(GatewayOutcome::data(result))
            }),
        )?;
    }
    // `system.parser_metrics` (SYS-48): per-language parse statistics over
    // the code index (a read; `system:read`). The read helper mirrors
    // `memory.health_report`: the system surface is the authorisation.
    {
        let code = Arc::clone(deps.code);
        gateway.register(
            "system.parser_metrics",
            Arc::new(move |_ctx: &OpContext, _input: &Value| {
                Ok(GatewayOutcome::data(code.parser_metrics()))
            }),
        )?;
    }
    register_config_file_ops(gateway, &system_ops)?;
    register_config_ops(gateway, &system_ops)?;
    Ok(())
}

/// The four deployment config operations (SYS-49..52, spec §11): the wire
/// surface over the `[llm]` and `[db]` sections of the unified
/// configuration (ADR-105; the legacy `~/.ukma/llm.json` / `~/.ukma/db.json`
/// files are deprecated ??`ukma config migrate` folds them in). Reads mask
/// the LLM credential; writes are host-file writes reported with
/// `restart_required` (the runtime reads the config once per process).
fn register_config_file_ops(
    gateway: &mut Gateway,
    system_ops: &Arc<SystemOpsState>,
) -> Result<(), String> {
    use super::config_files;
    use database_intelligence::config::{
        load_db_config as load_db_section, write_db_config as write_db_section, DbConfig,
    };
    use ukma_config::project_config_path;

    // `system.llm_config_get` (SYS-49): the model config (the `[llm]`
    // section of the unified configuration, ADR-105), credential masked.
    gateway.register(
        "system.llm_config_get",
        Arc::new(|_ctx: &OpContext, _input: &Value| {
            let path = project_config_path();
            let llm = &ukma_config::load().llm;
            let key_set = llm.resolve_api_key().is_some();
            let configured = llm.base_url.value.is_some();
            let result = serde_json::json!({
                "configured": configured,
                "path": path.display().to_string(),
                "base_url": llm.base_url.value,
                "model": llm.model.value,
                "timeout_secs": llm.timeout_secs.value,
                "api_key_set": key_set,
                "api_key_masked": if key_set {
                    Value::from("***")
                } else {
                    Value::Null
                },
            });
            Ok(GatewayOutcome::data(result))
        }),
    )?;

    // `system.llm_config_set` (SYS-50): merge-write the model config into
    // the `[llm]` section of the unified configuration (ADR-105). Absent
    // fields keep their current (or default) values; a plaintext `api_key`
    // travels in the request and lands in the file *as the environment
    // variable name* `UKMA_LLM_API_KEY` (never as a value) ??it is never
    // echoed back (the response carries the mask).
    {
        let ops = Arc::clone(system_ops);
        gateway.register(
            "system.llm_config_set",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                // Typed-field extraction: a present-but-wrong-typed field is
                // an INVALID_ARGUMENT naming the field, never a silent skip.
                let mut overrides = config_files::LlmFileConfig::default();
                let mut provided = false;
                for (field, value) in [
                    ("base_url", &mut overrides.base_url),
                    ("api_key", &mut overrides.api_key),
                    ("model", &mut overrides.model),
                ] {
                    if let Some(raw) = input.get(field) {
                        let text = raw.as_str().ok_or_else(|| {
                            GatewayError::new(
                                "INVALID_ARGUMENT",
                                format!("{field} must be a string"),
                                false,
                            )
                        })?;
                        *value = text.to_string();
                        provided = true;
                    }
                }
                if let Some(raw) = input.get("timeout_secs") {
                    let secs = raw.as_u64().ok_or_else(|| {
                        GatewayError::new(
                            "INVALID_ARGUMENT",
                            "timeout_secs must be an integer",
                            false,
                        )
                    })?;
                    if secs == 0 {
                        return Err(GatewayError::new(
                            "INVALID_ARGUMENT",
                            "timeout_secs must be at least 1",
                            false,
                        ));
                    }
                    overrides.timeout_secs = secs;
                    provided = true;
                }
                if !provided {
                    return Err(GatewayError::new(
                        "INVALID_ARGUMENT",
                        "at least one of base_url, api_key, model or timeout_secs is required",
                        false,
                    ));
                }
                for field in ["base_url", "model"] {
                    if let Some(text) = input.get(field).and_then(Value::as_str) {
                        if text.trim().is_empty() {
                            return Err(GatewayError::new(
                                "INVALID_ARGUMENT",
                                format!("{field} must not be empty"),
                                false,
                            ));
                        }
                    }
                }
                let fingerprint = format!("llm-config|{input}");
                let mut inner = ops.lock();
                if let Some(replay) =
                    system_ops_guard("system.llm_config_set", &inner, ctx, &fingerprint)?
                {
                    return Ok(GatewayOutcome::data(replay));
                }
                let path = project_config_path();
                // Merge over the existing config: absent fields keep the
                // file's (or the default's) values (ADR-105). A plaintext
                // `api_key` in the request is converted to the environment
                // variable name `UKMA_LLM_API_KEY` ??the unified file
                // never stores a credential value.
                let mut file: ukma_config::UkmaConfigFile = std::fs::read_to_string(&path)
                    .ok()
                    .filter(|text| !text.trim().is_empty())
                    .and_then(|text| serde_json::from_str(&text).ok())
                    .unwrap_or_default();
                let mut next = file.llm.take().unwrap_or_default();
                if input.get("base_url").is_some() {
                    next.base_url = Some(overrides.base_url);
                }
                if input.get("api_key").is_some() {
                    next.api_key_env = Some("UKMA_LLM_API_KEY".to_string());
                }
                if input.get("model").is_some() {
                    next.model = Some(overrides.model);
                }
                if input.get("timeout_secs").is_some() {
                    next.timeout_secs = Some(overrides.timeout_secs);
                }
                file.llm = Some(next);
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent).map_err(|error| {
                        GatewayError::internal(format!("cannot create parent: {error}"))
                    })?;
                }
                let json = serde_json::to_string_pretty(&file).map_err(|error| {
                    GatewayError::internal(format!("cannot serialize the config: {error}"))
                })?;
                std::fs::write(&path, json).map_err(|error| {
                    GatewayError::internal(format!("could not write {}: {error}", path.display()))
                })?;
                // The effective values the *next* boot resolves (the
                // environment still wins per field, ADR-105).
                let next = ukma_config::load().llm;
                let key_set = next.resolve_api_key().is_some();
                let result = serde_json::json!({
                    "configured": true,
                    "path": path.display().to_string(),
                    "base_url": next.base_url.value,
                    "model": next.model.value,
                    "timeout_secs": next.timeout_secs.value,
                    "api_key_set": key_set,
                    "api_key_masked": if key_set {
                        Value::from("***")
                    } else {
                        Value::Null
                    },
                    "written": true,
                    "restart_required": true,
                });
                system_ops_remember(&mut inner, ctx, &fingerprint, result.clone());
                Ok(GatewayOutcome::data(result))
            }),
        )?;
    }

    // `system.db_config_get` (SYS-51): the boot database config. The typed
    // `DbConfig` is credential-free by construction (`deny_unknown_fields`
    // refuses a `credential` field), so the read view never can either.
    gateway.register(
        "system.db_config_get",
        Arc::new(|_ctx: &OpContext, _input: &Value| {
            let path = project_config_path();
            let result = match load_db_section() {
                Some(config) => serde_json::json!({
                    "configured": true,
                    "path": path.display().to_string(),
                    "tenant_id": config.tenant_id,
                    "project_id": config.project_id,
                    "connections": config
                        .connections
                        .iter()
                        .map(|connection| serde_json::json!({
                            "connection_id": connection.connection_id,
                            "engine": connection.engine,
                            "endpoint": connection.endpoint,
                            "database": connection.database,
                            "credential_env": connection.credential_env,
                        }))
                        .collect::<Vec<_>>(),
                }),
                None => serde_json::json!({
                    "configured": false,
                    "path": path.display().to_string(),
                    "tenant_id": Value::Null,
                    "project_id": Value::Null,
                    "connections": [],
                }),
            };
            Ok(GatewayOutcome::data(result))
        }),
    )?;

    // `system.db_config_set` (SYS-52): replace the boot database config.
    // The typed decode rejects unknown fields (a `credential` key is an
    // INVALID_SCHEMA, the same refusal the file itself enforces); each
    // declared connection is validated (engine token, non-empty endpoint)
    // before the write.
    {
        let ops = Arc::clone(system_ops);
        gateway.register(
            "system.db_config_set",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                let config: DbConfig = decode(input)?;
                for connection in &config.connections {
                    connection
                        .validate()
                        .map_err(|message| GatewayError::new("INVALID_ARGUMENT", message, false))?;
                }
                let fingerprint = format!("db-config|{input}");
                let mut inner = ops.lock();
                if let Some(replay) =
                    system_ops_guard("system.db_config_set", &inner, ctx, &fingerprint)?
                {
                    return Ok(GatewayOutcome::data(replay));
                }
                let path = project_config_path();
                write_db_section(&config).map_err(|error| {
                    GatewayError::internal(format!("could not write {}: {error}", path.display()))
                })?;
                let result = serde_json::json!({
                    "written": true,
                    "path": path.display().to_string(),
                    "connection_count": config.connections.len(),
                    "restart_required": true,
                });
                system_ops_remember(&mut inner, ctx, &fingerprint, result.clone());
                Ok(GatewayOutcome::data(result))
            }),
        )?;
    }
    Ok(())
}
