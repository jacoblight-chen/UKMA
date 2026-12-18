//! Pro operation bindings (register_pro).
//!
//! The 35 CodeGraph Pro operations (10 code analysis + 17 security + 8
//! Tier-3 bounty detectors; the 8 close the A-r2 documented gap).
//! Each operation reads its key from the request input (`revision`, `file`, or
//! `query`) and returns the detector's JSON payload.

use crate::context::OpContext;
use crate::error::{from_domain, GatewayError};
use crate::gateway::{Gateway, GatewayOutcome};
use serde_json::Value;
use std::sync::Arc;

pub(crate) fn register_pro(
    gateway: &mut Gateway,
    service: &Arc<code_intelligence::pro::ProService>,
) -> Result<(), String> {
    // 10 code analysis operations.
    bind_pro!(
        gateway,
        "pro.analyze_coupling",
        service,
        analyze_coupling,
        "revision"
    );
    bind_pro!(
        gateway,
        "pro.find_unused_code",
        service,
        find_unused_code,
        "revision"
    );
    bind_pro!(
        gateway,
        "pro.find_duplicates",
        service,
        find_duplicates,
        "revision"
    );
    bind_pro!(
        gateway,
        "pro.find_similar",
        service,
        find_similar,
        "revision"
    );
    bind_pro!(
        gateway,
        "pro.cluster_symbols",
        service,
        cluster_symbols,
        "revision"
    );
    {
        let service = Arc::clone(service);
        gateway.register(
            "pro.compare_symbols",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                let request_context = ctx.to_request_context();
                let revision = input
                    .get("revision")
                    .and_then(Value::as_str)
                    .ok_or_else(|| GatewayError::invalid_schema("revision is required"))?;
                let a = input
                    .get("a")
                    .and_then(Value::as_str)
                    .ok_or_else(|| GatewayError::invalid_schema("a is required"))?;
                let b = input
                    .get("b")
                    .and_then(Value::as_str)
                    .ok_or_else(|| GatewayError::invalid_schema("b is required"))?;
                service
                    .compare_symbols(&request_context, revision, a, b)
                    .map_err(from_domain)
                    .map(|payload| GatewayOutcome::data(serde_json::json!({ "report": payload })))
            }),
        )?;
    }
    bind_pro!(
        gateway,
        "pro.cross_project_search",
        service,
        cross_project_search,
        "query"
    );
    bind_pro!(
        gateway,
        "pro.mine_git_history",
        service,
        mine_git_history,
        "revision"
    );
    bind_pro!(
        gateway,
        "pro.mine_git_history_for_file",
        service,
        mine_git_history_for_file,
        "file"
    );
    bind_pro!(
        gateway,
        "pro.search_git_history",
        service,
        search_git_history,
        "query"
    );

    // 17 security operations.
    bind_pro!(
        gateway,
        "pro.scan_security",
        service,
        scan_security,
        "revision"
    );
    bind_pro!(
        gateway,
        "pro.security_control_flow",
        service,
        security_control_flow,
        "revision"
    );
    bind_pro!(
        gateway,
        "pro.security_trace_data_flow",
        service,
        security_trace_data_flow,
        "revision"
    );
    bind_pro!(
        gateway,
        "pro.security_generate_sbom",
        service,
        security_generate_sbom,
        "revision"
    );
    bind_pro!(
        gateway,
        "pro.security_audit_deps",
        service,
        security_audit_deps,
        "revision"
    );
    bind_pro!(
        gateway,
        "pro.security_check_unchecked_returns",
        service,
        security_check_unchecked_returns,
        "revision"
    );
    bind_pro!(
        gateway,
        "pro.security_check_resource_leaks",
        service,
        security_check_resource_leaks,
        "revision"
    );
    bind_pro!(
        gateway,
        "pro.security_check_misconfig",
        service,
        security_check_misconfig,
        "revision"
    );
    bind_pro!(
        gateway,
        "pro.security_check_input_validation",
        service,
        security_check_input_validation,
        "revision"
    );
    bind_pro!(
        gateway,
        "pro.security_check_error_exposure",
        service,
        security_check_error_exposure,
        "revision"
    );
    bind_pro!(
        gateway,
        "pro.security_scan_iac",
        service,
        security_scan_iac,
        "revision"
    );
    bind_pro!(
        gateway,
        "pro.security_check_licenses",
        service,
        security_check_licenses,
        "revision"
    );
    bind_pro!(
        gateway,
        "pro.security_check_secrets_entropy",
        service,
        security_check_secrets_entropy,
        "revision"
    );
    bind_pro!(
        gateway,
        "pro.security_detect_injection",
        service,
        security_detect_injection,
        "revision"
    );
    bind_pro!(
        gateway,
        "pro.security_check_search_path",
        service,
        security_check_search_path,
        "revision"
    );
    bind_pro!(
        gateway,
        "pro.security_check_crypto",
        service,
        security_check_crypto,
        "revision"
    );
    bind_pro!(
        gateway,
        "pro.security_check_default_crypto",
        service,
        security_check_default_crypto,
        "revision"
    );
    bind_pro!(
        gateway,
        "pro.security_check_encoding_mismatch",
        service,
        security_check_encoding_mismatch,
        "revision"
    );
    bind_pro!(
        gateway,
        "pro.security_check_jwt_completeness",
        service,
        security_check_jwt_completeness,
        "revision"
    );
    bind_pro!(
        gateway,
        "pro.security_check_trust_anchor_source",
        service,
        security_check_trust_anchor_source,
        "revision"
    );
    bind_pro!(
        gateway,
        "pro.security_export_sarif",
        service,
        security_export_sarif,
        "revision"
    );
    // `pro.security_orchestrated_scan` — multi-field (manual binding).
    {
        let service = Arc::clone(service);
        gateway.register(
            "pro.security_orchestrated_scan",
            Arc::new(move |ctx: &OpContext, input: &Value| {
                let request_context = ctx.to_request_context();
                let revision = input
                    .get("revision")
                    .and_then(Value::as_str)
                    .ok_or_else(|| GatewayError::invalid_schema("revision is required"))?;
                let engines: Vec<String> = input
                    .get("engines")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default();
                let severity = input.get("severity").and_then(Value::as_str);
                let path_filter = input.get("path_filter").and_then(Value::as_str);
                service
                    .security_orchestrated_scan(
                        &request_context,
                        revision,
                        &engines,
                        severity,
                        path_filter,
                    )
                    .map_err(from_domain)
                    .map(|payload| GatewayOutcome::data(serde_json::json!({ "report": payload })))
            }),
        )?;
    }
    bind_pro!(
        gateway,
        "pro.security_codeql_warmup",
        service,
        security_codeql_warmup,
        "revision"
    );
    // The 8 Tier-3 bounty detectors (A-r2 gap closure).
    bind_pro!(
        gateway,
        "pro.security_check_integer_overflow",
        service,
        security_check_integer_overflow,
        "revision"
    );
    bind_pro!(
        gateway,
        "pro.security_check_null_deref",
        service,
        security_check_null_deref,
        "revision"
    );
    bind_pro!(
        gateway,
        "pro.security_check_ssrf",
        service,
        security_check_ssrf,
        "revision"
    );
    bind_pro!(
        gateway,
        "pro.security_check_idor",
        service,
        security_check_idor,
        "revision"
    );
    bind_pro!(
        gateway,
        "pro.security_check_fail_open_verify",
        service,
        security_check_fail_open_verify,
        "revision"
    );
    bind_pro!(
        gateway,
        "pro.security_check_fd_path_asymmetry",
        service,
        security_check_fd_path_asymmetry,
        "revision"
    );
    bind_pro!(
        gateway,
        "pro.security_check_path_join_absolute_rhs",
        service,
        security_check_path_join_absolute_rhs,
        "revision"
    );
    bind_pro!(
        gateway,
        "pro.security_check_rest_handler_missing_auth",
        service,
        security_check_rest_handler_missing_auth,
        "revision"
    );
    Ok(())
}
