//! The whole-file unified-configuration surface (SYS-53/54, spec §11,
//! ADR-105) over `.ukma/ukma.json`. Split from `system.rs` so the
//! system binder stays within the architecture line ceiling.

use crate::context::OpContext;
use crate::error::GatewayError;
use crate::gateway::{decode, Gateway, GatewayOutcome};
use serde_json::Value;
use std::sync::Arc;

use super::system::{system_ops_guard, system_ops_remember, SystemOpsState};

/// The whole-file unified-configuration surface (SYS-53/54, spec §11,
/// ADR-105) over `.ukma/ukma.json`. `system.config_get` (read,
/// `system:read`) returns the resolved effective view of every section
/// (precedence: env, then project, then user, then the compiled default),
/// every credential masked (`*_set` plus the fixed mask `***`), plus the
/// load report (which layer loaded, and the warnings a malformed/plaintext
/// layer produced). `system.config_set` (update, `system:manage`,
/// idempotency required) field-level-merges any subset of sections into
/// the project layer; the typed decode (`UkmaConfigFile`,
/// `deny_unknown_fields`) refuses unknown sections and plaintext credential
/// fields — the same contract the file itself enforces. Writes are
/// host-file writes that take effect at the next gateway boot
/// (`restart_required`), because the runtime reads the file once per
/// process.
pub fn register_config_ops(
    gateway: &mut Gateway,
    system_ops: &Arc<SystemOpsState>,
) -> Result<(), String> {
    // `system.config_get` (SYS-53): the resolved whole-file view, credentials
    // masked. The read re-reads the layers on every call, so a file edit is
    // reflected in the next read (the *runtime* still needs a restart to
    // pick it up — that is the `restart_required` the write reports).
    gateway.register(
        "system.config_get",
        Arc::new(|_ctx: &OpContext, _input: &Value| {
            let config = ukma_config::load();
            let path = ukma_config::project_config_path();
            let user_path = ukma_config::user_config_path();
            let report = &config.report;
            let layer_view = |status: &Option<ukma_config::LayerStatus>| match status {
                Some(status) => serde_json::json!({
                    "path": status.path.display().to_string(),
                    "loaded": status.loaded,
                }),
                None => Value::Null,
            };
            let mask_if = |set: bool| if set { Value::from("***") } else { Value::Null };
            let llm = &config.llm;
            let llm_key_set = llm.resolve_api_key().is_some();
            let result = serde_json::json!({
                "path": path.display().to_string(),
                "user_path": user_path.display().to_string(),
                "report": {
                    "project": layer_view(&report.project),
                    "user": layer_view(&report.user),
                    "warnings": report.warnings.clone(),
                },
                "profile": {
                    "kind": config.profile.kind.value.clone(),
                    "db_path": config.profile.db_path.value.clone(),
                    "tenant_id": config.profile.tenant_id.value.clone(),
                    "project_id": config.profile.project_id.value.clone(),
                    "postgres_url": config.profile.postgres_url.value.clone(),
                    "qdrant_url": config.profile.qdrant_url.value.clone(),
                    "mysql_url": config.profile.mysql_url.value.clone(),
                    "neo4j_url": config.profile.neo4j_url.value.clone(),
                },
                "encryption": {
                    "key_env": config.encryption.key_env.value.clone(),
                    "key_id": config.encryption.key_id.value.clone(),
                    "required": config.encryption.required.value,
                    "key_set": config.encryption.key_if_set().is_some(),
                },
                "llm": {
                    "base_url": llm.base_url.value.clone(),
                    "model": llm.model.value.clone(),
                    "timeout_secs": llm.timeout_secs.value,
                    "via_gateway": llm.via_gateway.value.clone(),
                    "gateway_port": llm.gateway_port.value,
                    "api_key_set": llm_key_set,
                    "api_key_masked": mask_if(llm_key_set),
                    "gateway_key_set": llm.resolve_gateway_key().is_some(),
                },
                "vlm": {
                    "base_url": config.vlm.base_url.value.clone(),
                    "model": config.vlm.model.value.clone().unwrap_or_default(),
                    "api_key_set": config.resolve_vlm_api_key().is_some(),
                },
                "embedding": {
                    "base_url": config.embedding.base_url.value.clone(),
                    "model": config.embedding.model.value.clone(),
                    "dimension": config.embedding.dimension.value.clone(),
                    "onnx_model_path": config.embedding.onnx_model_path.value.clone(),
                    "onnx_tokenizer_path": config.embedding.onnx_tokenizer_path.value.clone(),
                    "onnx_models_dir": config.embedding.onnx_models_dir.value.clone(),
                    "api_key_set": config.resolve_embedding_api_key().is_some(),
                },
                "rerank": {
                    "model_dir": config.rerank.model_dir.value.clone(),
                    "model": config.rerank.model.value.clone(),
                },
                "db": {
                    "tenant_id": config.db.tenant_id.value.clone(),
                    "project_id": config.db.project_id.value.clone(),
                    "connections": config
                        .db
                        .connections
                        .value
                        .iter()
                        .map(|connection| serde_json::json!({
                            "connection_id": connection.connection_id,
                            "engine": connection.engine,
                            "endpoint": connection.endpoint,
                            "database": connection.database,
                            "credential_env": connection.credential_env,
                        }))
                        .collect::<Vec<_>>(),
                },
                "gateway": {
                    "url": config.gateway.url.value.clone(),
                    "port": config.gateway.port.value.clone(),
                    "key_set": config.gateway.resolve_key().is_some(),
                },
                "hooks": {
                    "scopes": config.hooks.scopes.value.clone(),
                    "tenant_id": config.hooks.tenant_id.value.clone(),
                    "project_id": config.hooks.project_id.value.clone(),
                    "agent_id": config.hooks.agent_id.value.clone(),
                    "session_id": config.hooks.session_id.value.clone(),
                },
                "daemon": {
                    "poll_secs": config.daemon.poll_secs.value,
                    "idle_secs": config.daemon.idle_secs.value,
                },
                "extraction": {
                    "compile_model": config.extraction.compile_model.value.clone(),
                },
                "media": {
                    "tesseract_bin": config.media.tesseract_bin.value.clone(),
                    "base_url": config.media.base_url.value.clone(),
                    "model": config.media.model.value.clone(),
                    "api_key_set": config.resolve_media_api_key().is_some(),
                },
                "security": {
                    "root_api_key_set": config.resolve_root_api_key().is_some(),
                },
            });
            Ok(GatewayOutcome::data(result))
        }),
    )?;

    // `system.config_set` (SYS-54): field-level-merge any subset of sections
    // into the project layer. The typed decode (`UkmaConfigFile`,
    // `deny_unknown_fields`) is the whole validation: an unknown section or a
    // plaintext credential field (e.g. `llm.api_key`) is an INVALID_SCHEMA,
    // the same refusal the file itself makes. The merge set mirrors every
    // `UkmaConfigFile` section — `language` included (the published request
    // schema still lists the original thirteen; recorded deviation). Absent
    // fields keep the file's (or the default's) values; a present field
    // overwrites. The effective values take effect at the next gateway boot
    // (`restart_required`).
    {
        let ops = Arc::clone(system_ops);
        gateway.register(
            "system.config_set",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                let file_input: ukma_config::UkmaConfigFile = decode(input)?;
                let any_provided = [
                    file_input.profile.is_some(),
                    file_input.encryption.is_some(),
                    file_input.llm.is_some(),
                    file_input.vlm.is_some(),
                    file_input.embedding.is_some(),
                    file_input.rerank.is_some(),
                    file_input.db.is_some(),
                    file_input.gateway.is_some(),
                    file_input.hooks.is_some(),
                    file_input.daemon.is_some(),
                    file_input.extraction.is_some(),
                    file_input.media.is_some(),
                    file_input.security.is_some(),
                    file_input.language.is_some(),
                ]
                .into_iter()
                .any(|present| present);
                if !any_provided {
                    return Err(GatewayError::new(
                        "INVALID_ARGUMENT",
                        "at least one section is required",
                        false,
                    ));
                }
                // The published request schema constrains these six fields to
                // `minimum: 1`; the typed decode cannot express a minimum, so
                // enforce it here — the same refusal the legacy
                // `system.llm_config_set` makes for its `timeout_secs`.
                let checks: Vec<(&str, Option<u64>)> = vec![
                    (
                        "llm.timeout_secs",
                        file_input.llm.as_ref().and_then(|llm| llm.timeout_secs),
                    ),
                    (
                        "llm.gateway_port",
                        file_input
                            .llm
                            .as_ref()
                            .and_then(|llm| llm.gateway_port.map(u64::from)),
                    ),
                    (
                        "embedding.dimension",
                        file_input
                            .embedding
                            .as_ref()
                            .and_then(|embedding| embedding.dimension.map(u64::from)),
                    ),
                    (
                        "gateway.port",
                        file_input
                            .gateway
                            .as_ref()
                            .and_then(|gateway| gateway.port.map(u64::from)),
                    ),
                    (
                        "daemon.poll_secs",
                        file_input.daemon.as_ref().and_then(|daemon| daemon.poll_secs),
                    ),
                    (
                        "daemon.idle_secs",
                        file_input.daemon.as_ref().and_then(|daemon| daemon.idle_secs),
                    ),
                ];
                for (name, secs) in checks {
                    if secs.is_some_and(|secs| secs < 1) {
                        return Err(GatewayError::new(
                            "INVALID_ARGUMENT",
                            format!("{name} must be at least 1"),
                            false,
                        ));
                    }
                }
                let fingerprint = format!("config-file|{input}");
                let mut inner = ops.lock();
                if let Some(replay) =
                    system_ops_guard("system.config_set", &inner, ctx, &fingerprint)?
                {
                    return Ok(GatewayOutcome::data(replay));
                }
                let path = ukma_config::project_config_path();
                let mut file: ukma_config::UkmaConfigFile = std::fs::read_to_string(&path)
                    .ok()
                    .filter(|text| !text.trim().is_empty())
                    .and_then(|text| serde_json::from_str(&text).ok())
                    .unwrap_or_default();
                let mut written = Vec::new();
                // Field-level merge: a provided section's present (Some)
                // fields overwrite; its absent fields keep the file's values.
                macro_rules! merge_section {
                    ($section:ident, $($field:ident),+ $(,)?) => {
                        if let Some(in_section) = file_input.$section.as_ref() {
                            let section = file.$section.get_or_insert_with(Default::default);
                            $( if in_section.$field.is_some() { section.$field = in_section.$field.clone(); } )+
                            written.push(stringify!($section).to_string());
                        }
                    };
                }
                merge_section!(profile, kind, db_path, tenant_id, project_id, postgres_url, qdrant_url, mysql_url, neo4j_url);
                merge_section!(encryption, key_env, key_id, required);
                merge_section!(llm, base_url, api_key_env, model, timeout_secs, via_gateway, gateway_key_env, gateway_port);
                merge_section!(vlm, base_url, api_key_env, model);
                merge_section!(embedding, base_url, api_key_env, model, dimension, onnx_model_path, onnx_tokenizer_path, onnx_models_dir);
                merge_section!(rerank, model_dir, model);
                merge_section!(db, tenant_id, project_id, connections);
                merge_section!(gateway, url, key_env, port);
                merge_section!(hooks, scopes, tenant_id, project_id, agent_id, session_id);
                merge_section!(daemon, poll_secs, idle_secs);
                merge_section!(extraction, compile_model);
                merge_section!(media, tesseract_bin, base_url, api_key_env, model);
                merge_section!(security, root_api_key_env);
                merge_section!(language, analyzer, folding, cross_lingual_expansion, detection);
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
                let result = serde_json::json!({
                    "written": true,
                    "path": path.display().to_string(),
                    "sections": written,
                    "restart_required": true,
                });
                system_ops_remember(&mut inner, ctx, &fingerprint, result.clone());
                Ok(GatewayOutcome::data(result))
            }),
        )?;
    }
    Ok(())
}
