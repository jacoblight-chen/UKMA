//! C6 (P4) — federation: the separate-process bridge design (D6 C-b,
//! optional; C-a clean-room remains the default; C-c code merge is
//! prohibited).
//!
//! **C-b**: UKMA talks to an OpenViking process via its HTTP API/SDK. The
//! AGPL obligations stay on the OpenViking process; UKMA holds no AGPL code —
//! the bridge only sends and receives **opaque JSON** over a transport.
//!
//! This module is a clean-room design port (D6 C-a) of the *bridge protocol*
//! (the message envelope + invariants), **not** a copy of OpenViking's API:
//! the envelope shape is UKMA's own, and the tests assert the invariants
//! (request/response correlation, a well-formed envelope, the AGPL boundary,
//! the stateless-per-message + deadline-bounded behaviour) without spawning an
//! OpenViking process or linking any AGPL code.
//!
//! **The C6 decision (recorded, P4 exit gate):**
//! - the default integration mode is **C-a** (the clean-room design port, D6);
//! - **C-b** (separate-process federation) is an *optional*, feature-gated
//!   extension — it is never the default path;
//! - **C-c** (code merge) is **prohibited** without explicit user acceptance
//!   recorded in the state file.

/// A federation request: a message UKMA sends to an OpenViking process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FederationRequest {
    /// The correlation id (the matching response carries the same id).
    pub id: String,
    /// The operation id (a UKMA op, e.g. `memory.search`).
    pub op: String,
    /// The opaque JSON payload (UKMA holds no AGPL code; the payload is opaque
    /// to the bridge — it is forwarded, not parsed as AGPL structures).
    pub payload: Vec<u8>,
    /// The deadline (RFC3339), or `None` for no deadline.
    pub deadline_at: Option<String>,
}

/// A federation response: a message from an OpenViking process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FederationResponse {
    /// The correlation id (matches the request).
    pub id: String,
    /// Whether the call succeeded.
    pub ok: bool,
    /// The opaque JSON data (present when `ok`).
    pub data: Option<Vec<u8>>,
    /// The error code (present when not `ok`).
    pub error_code: Option<String>,
}

impl FederationResponse {
    /// A response is correlated with its request when the ids match.
    pub fn is_correlated(&self, request: &FederationRequest) -> bool {
        self.id == request.id
    }
    /// The well-formed envelope invariant: an `ok` response carries `data` and
    /// no error code; a non-`ok` response carries an error code and no data.
    /// (A malformed envelope is a protocol violation — a wrong edge is worse
    /// than a missing one, so it is rejected, not guessed.)
    pub fn is_well_formed(&self) -> bool {
        if self.ok {
            self.data.is_some() && self.error_code.is_none()
        } else {
            self.data.is_none() && self.error_code.is_some()
        }
    }
}

/// A health (liveness) check result for a federation peer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Health {
    /// The peer is alive and ready.
    Ready,
    /// The peer is not ready (not alive, or not yet ready).
    NotReady,
}

/// Whether a transport round-trip at `now_ms` is within its deadline. The
/// bridge is stateless per message and deadline-bounded: a timeout degrades to
/// `NotReady` / an error, it never hangs (a wrong edge is worse than a
/// missing one).
pub fn within_deadline(now_ms: u64, deadline_ms: Option<u64>) -> bool {
    match deadline_ms {
        Some(deadline) => now_ms <= deadline,
        None => true,
    }
}

// ---------------------------------------------------------------------------
// The C6 integration-mode decision (recorded, golden-tested).
// ---------------------------------------------------------------------------

/// The default integration mode: C-a (the clean-room design port, D6).
pub const DEFAULT_INTEGRATION_MODE: &str = "c-a-clean-room";
/// C-b (separate-process federation) is an optional, feature-gated extension —
/// never the default path.
pub const SEPARATE_PROCESS_FEDERATION_IS_OPTIONAL: bool = true;
/// C-c (code merge) is prohibited without explicit user acceptance.
pub const CODE_MERGE_IS_PROHIBITED: bool = true;

// ---------------------------------------------------------------------------
// The C6 connector protocol (TC2-federation, clean-room design port, D6).
//
// Re-expresses the upstream `openviking/connector/` semantics — the business
// envelope, the three-state delegation verdict, the argument/credential
// registries and credential hygiene — as pure, side-effect-free functions. The
// shared git-source / SHA / credential primitives are reused from
// `memory-domain::source_guard` (never a second implementation). The actual
// `httpx` transport, the ExternalTask queue and the task tracker are host
// plumbing, documented here as a contract, not re-implemented.
// ---------------------------------------------------------------------------

use std::collections::BTreeMap;

use serde_json::Value;

use memory_domain::{is_full_commit_sha, is_git_repo_url, MemoryError};

/// A connector business-envelope error: the inner APIs return HTTP 200 for
/// both success and business errors, so the `code` field — not the status
/// line — is the authority.
///
/// Clean-room port of `_unwrap_connector_response`.
pub fn unwrap_connector_response(payload: &Value) -> Result<&Value, MemoryError> {
    let obj = payload
        .as_object()
        .ok_or_else(|| MemoryError::InvalidArgument {
            field: "response".into(),
            reason: "connector returned a non-object JSON response".into(),
        })?;
    // Flat dictionaries remain accepted for compatibility with deployments that
    // do not wrap responses in `code` / `data`.
    if !obj.contains_key("code") && !obj.contains_key("data") {
        return Ok(payload);
    }
    let code = obj.get("code");
    let is_success = matches!(
        code,
        Some(Value::Number(n)) if n.as_i64() == Some(0)
    ) || matches!(code, Some(Value::String(s)) if s == "0");
    if !is_success {
        let code_str = code
            .map(|c| c.to_string())
            .unwrap_or_else(|| "unknown".to_string());
        let message = obj
            .get("message")
            .and_then(|m| m.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| "unknown connector error".to_string());
        return Err(MemoryError::PolicyDenied {
            reason: format!("connector request failed (code={code_str}): {message}"),
        });
    }
    let data = obj
        .get("data")
        .ok_or_else(|| MemoryError::InvalidArgument {
            field: "data".into(),
            reason: "connector success response contains no data object".into(),
        })?;
    if data.as_object().is_none() {
        return Err(MemoryError::InvalidArgument {
            field: "data".into(),
            reason: "connector success response contains no data object".into(),
        });
    }
    Ok(data)
}

/// A credential-redacted error: neither remote business messages nor response
/// bodies may expose credentials. The `from None` of the upstream is
/// re-expressed as a generic reason that names the operation only.
pub fn redacted_credential_error(operation: &str) -> MemoryError {
    MemoryError::PolicyDenied {
        reason: format!("external {operation} request failed."),
    }
}

/// The three-state delegation verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DelegateVerdict {
    /// Delegate to the Connector.
    Delegate,
    /// Degrade to the standard (native) pipeline.
    Degrade,
    /// Reject: the request cannot be safely routed.
    Reject(RejectReason),
}

/// Why a request is rejected (fail-closed).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RejectReason {
    /// The Connector is disabled or does not allow the source type, and the
    /// request declared the type, carried credentials, or is connector-only.
    ConnectorDisabledOrTypeNotAllowed,
    /// An abbreviated commit SHA cannot be delegated (only a full 40-hex SHA
    /// may be fetched by SHA over the wire), and the request declared the type
    /// or carried credentials.
    AbbreviatedCommitSha,
    /// The request carries parameters the Connector does not support, and the
    /// source is connector-only.
    UnsupportedParameters,
    /// A credentialed request cannot degrade: secrets never enter a durable
    /// native job.
    CredentialedRequestCannotDegrade,
}

/// Connector configuration (the allow-list is configuration input).
#[derive(Debug, Clone, Default)]
pub struct ConnectorConfig {
    /// Whether the Connector integration is enabled.
    pub enabled: bool,
    /// The source types the Connector is allowed to import.
    pub allowed_add_types: Vec<&'static str>,
}

/// Map a resource path to `(add_type, connector_only)`; `None` when no type
/// matches (the request is not a Connector source).
///
/// Clean-room port of `detect_connector_add_type`. Detection mirrors the
/// standard pipeline's own routing (a repository-URL predicate), not a raw URL
/// scheme: `tos://` is connector-only; a git repository URL is shared.
pub fn detect_add_type(
    path: &str,
    declared: Option<&str>,
    hosts: &[&str],
) -> Option<(String, bool)> {
    if let Some(declared) = declared {
        // A declared add_type is trusted as to its identity; `tos` is the
        // connector-only type.
        return Some((declared.to_string(), declared == "tos"));
    }
    if path.starts_with("tos://") {
        return Some(("tos".to_string(), true));
    }
    if is_git_repo_url(path, hosts) {
        return Some(("git".to_string(), false));
    }
    None
}

/// OP-D3 (2026-12-31): no caller in this workspace (`scripts/audit/dead_public.py`).
/// Kept as public surface — the `add_resource` argument allow-list; a host asked for it and no caller in this workspace reads it; removing it is an API-change
/// decision, recorded in `docs/UKMA_L0-L5_Optimization_Plan.md`.
/// The `add_resource` args each Connector type forwards to its plugin via
/// `param_config`.
pub fn supported_args(add_type: &str) -> &'static [&'static str] {
    match add_type {
        "tos" => &["tos_prefix", "exclude"],
        "git" => &["branch", "ref", "commit"],
        _ => &[],
    }
}

/// The `add_resource` arg keys carrying source credentials. They are stripped
/// out of `param_config` and transported in the top-level `auth_config`.
pub fn credential_args(add_type: &str) -> &'static [&'static str] {
    match add_type {
        "git" => &["token", "username"],
        _ => &[],
    }
}

/// The reserved `args` key for source credentials of declared add_types outside
/// the registries; it is lifted verbatim into `auth_config`.
pub const CONNECTOR_ARGS_AUTH_CONFIG_KEY: &str = "auth_config";

/// The sorted credential-arg keys of *add_type* that are present in *args*.
pub fn credential_arg_names(add_type: &str, args: &BTreeMap<String, String>) -> Vec<String> {
    let creds: Vec<&str> = credential_args(add_type).to_vec();
    let mut names: Vec<String> = args
        .keys()
        .filter(|k| creds.contains(&k.as_str()))
        .cloned()
        .collect();
    names.sort();
    names
}

/// Split *args* into `(param_config, auth_config)`.
///
/// Credential args and the reserved `auth_config` key go into `auth_config`
/// (which Connector and plugin logs redact); every other key travels to the
/// plugin via `param_config`. Credentials are **never** merged into
/// `param_config`.
pub fn split_credentials(
    add_type: &str,
    args: &BTreeMap<String, String>,
) -> (BTreeMap<String, String>, BTreeMap<String, String>) {
    let mut param = BTreeMap::new();
    let mut auth = BTreeMap::new();
    let creds: Vec<&str> = credential_args(add_type).to_vec();
    for (k, v) in args {
        if k == CONNECTOR_ARGS_AUTH_CONFIG_KEY || creds.contains(&k.as_str()) {
            auth.insert(k.clone(), v.clone());
        } else {
            param.insert(k.clone(), v.clone());
        }
    }
    (param, auth)
}

/// Build the `doc/add` payload from the split config.
///
/// `auth_config` is a top-level field, never merged into `param_config`;
/// source-specific settings stay inside `param_config`.
pub fn build_doc_add_payload(
    add_type: &str,
    args: &BTreeMap<String, String>,
    to: Option<&str>,
    include_child: bool,
) -> Value {
    let (param, auth) = split_credentials(add_type, args);
    let mut payload = serde_json::json!({
        "add_type": add_type,
        "backend": "ov",
        "include_child": include_child,
    });
    if let Some(to) = to {
        payload["to"] = Value::String(to.to_string());
    }
    if !param.is_empty() {
        payload["param_config"] = Value::Object(
            param
                .into_iter()
                .map(|(k, v)| (k, Value::String(v)))
                .collect(),
        );
    }
    if !auth.is_empty() {
        payload["auth_config"] = Value::Object(
            auth.into_iter()
                .map(|(k, v)| (k, Value::String(v)))
                .collect(),
        );
    }
    payload
}

/// The three-state delegation decision.
///
/// Clean-room port of `ConnectorDelegate.should_delegate`:
/// - no type match -> `Degrade` (route to the standard pipeline);
/// - disabled / not-allowed -> `Reject` when the request declared the type,
///   carried credentials, or is connector-only; else `Degrade`;
/// - git with an abbreviated commit SHA -> `Reject` when declared or
///   credentialed; else `Degrade` (the standard pipeline resolves it locally);
/// - no unsupported params -> `Delegate`;
/// - unsupported params -> `Reject` when connector-only or credentialed;
///   else `Degrade`.
pub fn should_delegate(
    path: &str,
    hosts: &[&str],
    declared_add_type: Option<&str>,
    connector_args: &BTreeMap<String, String>,
    unsupported_params: &[&str],
    config: &ConnectorConfig,
) -> DelegateVerdict {
    let Some((add_type, connector_only)) = detect_add_type(path, declared_add_type, hosts) else {
        return DelegateVerdict::Degrade;
    };
    let credential_args = credential_arg_names(&add_type, connector_args);
    let has_creds = !credential_args.is_empty();

    let allowed = config.enabled && config.allowed_add_types.iter().any(|t| *t == add_type);
    if !allowed {
        if declared_add_type.is_some() || has_creds || connector_only {
            return DelegateVerdict::Reject(RejectReason::ConnectorDisabledOrTypeNotAllowed);
        }
        return DelegateVerdict::Degrade;
    }

    if add_type == "git" {
        if let Some(commit) = connector_args.get("commit") {
            if !is_full_commit_sha(commit) {
                if declared_add_type.is_some() || has_creds {
                    return DelegateVerdict::Reject(RejectReason::AbbreviatedCommitSha);
                }
                return DelegateVerdict::Degrade;
            }
        }
    }

    if unsupported_params.is_empty() {
        return DelegateVerdict::Delegate;
    }
    if connector_only {
        return DelegateVerdict::Reject(RejectReason::UnsupportedParameters);
    }
    if has_creds {
        return DelegateVerdict::Reject(RejectReason::CredentialedRequestCannotDegrade);
    }
    DelegateVerdict::Degrade
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> FederationRequest {
        FederationRequest {
            id: "req-1".to_string(),
            op: "memory.search".to_string(),
            payload: vec![1, 2, 3],
            deadline_at: Some("2026-12-08T00:00:00Z".to_string()),
        }
    }

    #[test]
    fn c6_the_decision_is_c_b_optional_c_a_default_c_c_prohibited() {
        // The P4 exit gate: the C6 decision is recorded.
        assert_eq!(
            DEFAULT_INTEGRATION_MODE, "c-a-clean-room",
            "the default integration mode is C-a (clean-room, D6)"
        );
        // These are compile-time constants; the assertions document intent.
        #[allow(clippy::assertions_on_constants)]
        {
            assert!(
                SEPARATE_PROCESS_FEDERATION_IS_OPTIONAL,
                "C-b separate-process federation is optional (feature-gated, never the default)"
            );
            assert!(
                CODE_MERGE_IS_PROHIBITED,
                "C-c code merge is prohibited without explicit user acceptance"
            );
        }
    }

    #[test]
    fn c6_federation_response_correlates_with_its_request() {
        let req = request();
        let ok = FederationResponse {
            id: "req-1".to_string(),
            ok: true,
            data: Some(vec![4, 5]),
            error_code: None,
        };
        assert!(ok.is_correlated(&req), "a matching id correlates");
        // A mismatched id does not correlate.
        let other = FederationResponse {
            id: "req-2".to_string(),
            ..ok.clone()
        };
        assert!(
            !other.is_correlated(&req),
            "a mismatched id does not correlate"
        );
    }

    #[test]
    fn c6_federation_envelope_is_well_formed() {
        // An ok response: data present, no error code -> well-formed.
        let ok = FederationResponse {
            id: "req-1".to_string(),
            ok: true,
            data: Some(vec![1]),
            error_code: None,
        };
        assert!(ok.is_well_formed());
        // An error response: error code present, no data -> well-formed.
        let err = FederationResponse {
            id: "req-1".to_string(),
            ok: false,
            data: None,
            error_code: Some("NOT_FOUND".to_string()),
        };
        assert!(err.is_well_formed());
        // Malformed: ok but no data -> not well-formed (rejected, not guessed).
        let bad_ok = FederationResponse {
            id: "req-1".to_string(),
            ok: true,
            data: None,
            error_code: None,
        };
        assert!(!bad_ok.is_well_formed());
        // Malformed: not ok but no error code -> not well-formed.
        let bad_err = FederationResponse {
            id: "req-1".to_string(),
            ok: false,
            data: None,
            error_code: None,
        };
        assert!(!bad_err.is_well_formed());
    }

    #[test]
    fn c6_the_agpl_boundary_is_opaque_json_only() {
        // The payload / data are opaque bytes: the bridge forwards them, it
        // never parses them as AGPL structures (UKMA holds no AGPL code).
        let req = request();
        assert_eq!(req.payload, vec![1, 2, 3]);
        // The op id is a UKMA op (the envelope is UKMA's own shape, not a
        // copy of OpenViking's API).
        assert_eq!(req.op, "memory.search");
        // A response round-trips opaque data without the bridge interpreting it.
        let resp = FederationResponse {
            id: "req-1".to_string(),
            ok: true,
            data: Some(vec![9, 9, 9]),
            error_code: None,
        };
        assert_eq!(resp.data.as_ref().unwrap(), &vec![9, 9, 9][..]);
    }

    #[test]
    fn c6_the_bridge_is_deadline_bounded_and_never_hangs() {
        // Within the deadline.
        assert!(within_deadline(100, Some(200)));
        // No deadline: always within.
        assert!(within_deadline(100, None));
        // Past the deadline: out of bounds -> the call degrades, it never hangs.
        assert!(!within_deadline(300, Some(200)));
    }

    // ---- C6 connector protocol (TC2-federation, clean-room design port) ----

    #[test]
    fn c6_connector_envelope_validates_the_business_code() {
        // Non-object JSON is rejected (a wrong edge is worse than a missing one).
        assert!(unwrap_connector_response(&Value::String("x".into())).is_err());
        // Flat dictionaries remain accepted for compatibility.
        let flat = serde_json::json!({ "task_id": "t-1" });
        assert!(unwrap_connector_response(&flat).is_ok());
        // A non-zero code is a business error even though the HTTP status is 200.
        let biz_err = serde_json::json!({ "code": 42, "message": "quota" });
        assert!(unwrap_connector_response(&biz_err).is_err());
        // A zero code with no data object is rejected.
        let no_data = serde_json::json!({ "code": 0 });
        assert!(unwrap_connector_response(&no_data).is_err());
        // A zero code with a data object returns the data.
        let ok = serde_json::json!({ "code": 0, "data": { "task_id": "t-1" } });
        assert_eq!(unwrap_connector_response(&ok).unwrap()["task_id"], "t-1");
    }

    #[test]
    fn c6_connector_redaction_never_exposes_credentials() {
        // The redacted error names the operation only — it never carries a
        // remote business message or a response body.
        let err = redacted_credential_error("oauth access token");
        match err {
            MemoryError::PolicyDenied { reason } => {
                assert_eq!(reason, "external oauth access token request failed.");
                assert!(!reason.to_lowercase().contains("secret"));
                assert!(!reason.to_lowercase().contains("token=abc"));
            }
            other => panic!("expected PolicyDenied, got {other:?}"),
        }
    }

    #[test]
    fn c6_connector_add_type_detection() {
        let hosts = ["github.com"];
        // `tos://` is connector-only.
        assert_eq!(
            detect_add_type("tos://bucket/path", None, &hosts),
            Some(("tos".to_string(), true))
        );
        // A git repository URL is shared (the standard pipeline can also import it).
        assert_eq!(
            detect_add_type("https://github.com/o/r", None, &hosts),
            Some(("git".to_string(), false))
        );
        // A non-source path is not a Connector source.
        assert_eq!(
            detect_add_type("https://example.com/o/r", None, &hosts),
            None
        );
    }

    fn enabled_config() -> ConnectorConfig {
        ConnectorConfig {
            enabled: true,
            allowed_add_types: vec!["tos", "git"],
        }
    }

    #[test]
    fn c6_connector_verdict_no_type_match_degrades() {
        let args = BTreeMap::new();
        let verdict = should_delegate(
            "https://example.com/o/r",
            &["github.com"],
            None,
            &args,
            &[],
            &enabled_config(),
        );
        assert_eq!(verdict, DelegateVerdict::Degrade);
    }

    #[test]
    fn c6_connector_verdict_disabled_rejects_declared_and_degrades_plain() {
        let config = ConnectorConfig {
            enabled: false,
            allowed_add_types: vec!["tos", "git"],
        };
        let hosts = ["github.com"];
        // Declared add_type while disabled -> reject.
        let args = BTreeMap::new();
        let v = should_delegate(
            "https://github.com/o/r",
            &hosts,
            Some("git"),
            &args,
            &[],
            &config,
        );
        assert_eq!(
            v,
            DelegateVerdict::Reject(RejectReason::ConnectorDisabledOrTypeNotAllowed)
        );
        // Plain (no declaration, no creds, not connector-only) while disabled -> degrade.
        let v = should_delegate("https://github.com/o/r", &hosts, None, &args, &[], &config);
        assert_eq!(v, DelegateVerdict::Degrade);
        // Connector-only (`tos`) while disabled -> reject.
        let v = should_delegate("tos://bucket", &hosts, None, &args, &[], &config);
        assert_eq!(
            v,
            DelegateVerdict::Reject(RejectReason::ConnectorDisabledOrTypeNotAllowed)
        );
    }

    #[test]
    fn c6_connector_abbreviated_sha_degrades_but_declared_or_credentialed_rejects() {
        let full = "a".repeat(40);
        let hosts = ["github.com"];
        // Abbreviated SHA, no declaration, no creds -> degrade (local clone resolves it).
        let mut args = BTreeMap::new();
        args.insert("commit".into(), "abc123".into());
        assert_eq!(
            should_delegate(
                "https://github.com/o/r",
                &hosts,
                None,
                &args,
                &[],
                &enabled_config()
            ),
            DelegateVerdict::Degrade
        );
        // Abbreviated SHA + declared -> reject.
        assert_eq!(
            should_delegate(
                "https://github.com/o/r",
                &hosts,
                Some("git"),
                &args,
                &[],
                &enabled_config()
            ),
            DelegateVerdict::Reject(RejectReason::AbbreviatedCommitSha)
        );
        // Abbreviated SHA + credential arg -> reject (fail-closed).
        let mut cred_args = BTreeMap::new();
        cred_args.insert("commit".into(), "abc123".into());
        cred_args.insert("token".into(), "t".into());
        assert_eq!(
            should_delegate(
                "https://github.com/o/r",
                &hosts,
                None,
                &cred_args,
                &[],
                &enabled_config()
            ),
            DelegateVerdict::Reject(RejectReason::AbbreviatedCommitSha)
        );
        // Full 40-hex SHA -> delegate.
        let mut full_args = BTreeMap::new();
        full_args.insert("commit".into(), full);
        assert_eq!(
            should_delegate(
                "https://github.com/o/r",
                &hosts,
                None,
                &full_args,
                &[],
                &enabled_config()
            ),
            DelegateVerdict::Delegate
        );
    }

    #[test]
    fn c6_connector_unsupported_rejects_connector_only_degrades_shared() {
        let hosts = ["github.com"];
        let args = BTreeMap::new();
        // `tos` is connector-only: an unsupported param -> reject.
        assert_eq!(
            should_delegate(
                "tos://bucket",
                &hosts,
                None,
                &args,
                &["not_a_supported_param"],
                &enabled_config()
            ),
            DelegateVerdict::Reject(RejectReason::UnsupportedParameters)
        );
        // `git` is shared: an unsupported param -> degrade (standard pipeline).
        assert_eq!(
            should_delegate(
                "https://github.com/o/r",
                &hosts,
                None,
                &args,
                &["not_a_supported_param"],
                &enabled_config()
            ),
            DelegateVerdict::Degrade
        );
    }

    #[test]
    fn c6_connector_credentialed_request_fails_closed_and_never_degrades() {
        let hosts = ["github.com"];
        // A credentialed shared source with an unsupported param -> reject
        // (secrets never enter a durable native job), not degrade.
        let mut args = BTreeMap::new();
        args.insert("token".into(), "secret".into());
        assert_eq!(
            should_delegate(
                "https://github.com/o/r",
                &hosts,
                None,
                &args,
                &["not_a_supported_param"],
                &enabled_config()
            ),
            DelegateVerdict::Reject(RejectReason::CredentialedRequestCannotDegrade)
        );
    }

    #[test]
    fn c6_connector_credentials_are_isolated_from_param_config() {
        // `git` credential args (`token`, `username`) + a reserved `auth_config`
        // key go to `auth_config`; everything else travels in `param_config`.
        let mut args = BTreeMap::new();
        args.insert("branch".into(), "main".into());
        args.insert("token".into(), "ghp_x".into());
        args.insert("auth_config".into(), "{\"k\":\"v\"}".into());
        let (param, auth) = split_credentials("git", &args);
        assert_eq!(param.get("branch").map(|s| s.as_str()), Some("main"));
        assert!(
            !param.contains_key("token"),
            "credentials never enter param_config"
        );
        assert!(!param.contains_key("auth_config"));
        assert!(auth.contains_key("token"));
        assert!(auth.contains_key("auth_config"));
        // The reserved key is lifted verbatim into auth_config.
        assert_eq!(
            auth.get("auth_config").map(|s| s.as_str()),
            Some("{\"k\":\"v\"}")
        );
        // The payload carries auth_config as a top-level field, never merged
        // into param_config.
        let payload = build_doc_add_payload("git", &args, Some("target.md"), true);
        assert!(payload.get("auth_config").is_some());
        let param_cfg = payload.get("param_config").unwrap();
        assert!(param_cfg.get("token").is_none());
    }

    #[test]
    fn c6_connector_credential_arg_names_are_sorted() {
        let mut args = BTreeMap::new();
        args.insert("username".into(), "oauth2".into());
        args.insert("token".into(), "t".into());
        args.insert("branch".into(), "main".into());
        let names = credential_arg_names("git", &args);
        assert_eq!(names, vec!["token", "username"]);
    }
}
