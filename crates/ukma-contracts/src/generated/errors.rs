//! GENERATED FILE — do not edit by hand.
//!
//! Source: `contracts/api/error-registry.yaml` (§31.3 closed union + §15
//! retry semantics). Regenerate: `python scripts/gen_contracts.py`; drift is
//! enforced by `cargo run -p ukma-contract-check`.
//!
//! This is the ONE source of `retryable` (RM-E6): the gateway asks
//! [`is_retryable`] rather than keeping a second hand-written list.

/// Every declared error code with its retry flag, in registry order.
pub const RETRYABILITY: &[(&str, bool)] = &[
    ("INVALID_SCHEMA", false),
    ("INVALID_ARGUMENT", false),
    ("UNAUTHENTICATED", false),
    ("FORBIDDEN", false),
    ("NOT_FOUND", false),
    ("SOURCE_REVISION_MISMATCH", true),
    ("ETAG_MISMATCH", false),
    ("IDEMPOTENCY_CONFLICT", false),
    ("CURSOR_EXPIRED", false),
    ("CAPABILITY_UNAVAILABLE", false),
    ("CONSISTENCY_UNSUPPORTED", false),
    ("INDEX_STALE", true),
    ("INDEX_NOT_READY", true),
    ("SOURCE_PARSE_FAILED", true),
    ("UNSUPPORTED_MEDIA_TYPE", false),
    ("SOURCE_UNAVAILABLE", true),
    ("SOURCE_TOO_LARGE", false),
    ("RESOURCE_LIMIT", false),
    ("INSUFFICIENT_CONTEXT_BUDGET", false),
    ("CONTEXT_BUDGET_EXCEEDED", true),
    ("CONFLICTING_EVIDENCE", true),
    ("EVIDENCE_REQUIRED", false),
    ("LINK_STATE_CONFLICT", false),
    ("CROSS_SCOPE_DENIED", false),
    ("DELEGATION_EXPIRED", false),
    ("POLICY_DENIED", false),
    ("STORAGE_COMMIT_UNKNOWN", true),
    ("STORAGE_UNAVAILABLE", true),
    ("INDEX_PROJECTION_FAILED", true),
    ("JOB_NOT_CANCELLABLE", false),
    ("JOB_NOT_FOUND", false),
    ("ALREADY_DELETED", false),
    ("DELETION_BLOCKED", false),
    ("PRIVACY_CONFIG_INVALID", false),
    ("ENCRYPTION_UNAVAILABLE", false),
    ("MODEL_PROFILE_MISMATCH", false),
    ("EXTRACTION_FAILED", false),
    ("PACK_FORMAT_UNSUPPORTED", false),
    ("PACK_INTEGRITY_FAILED", false),
    ("MODEL_UNAVAILABLE", true),
    ("TIMEOUT", true),
    ("RATE_LIMITED", true),
    ("INTERNAL", true),
    ("LIVE_UNREACHABLE", true),
    ("LIVE_INVOKE_DENIED", false),
    ("NAMESPACE_PATH_RO", false),
    ("WATCH_INVALID_TARGET", false),
    ("GRAPH_RESTORE_INCOMPLETE", true),
    ("GATEWAY_UNAVAILABLE", true),
    ("UPSTREAM_UNREACHABLE", true),
    ("BUDGET_EXCEEDED", false),
    ("SNAPSHOT_RESTORE_INCOMPLETE", true),
    ("USER_FROZEN", false),
];

/// Whether a retry of `code` may succeed (§15).
///
/// `conditional` is treated as `false` (the caller must re-check the
/// precondition), and an unknown code is `false`: the registry forbids
/// inventing codes, and the gateway maps an unlisted code to `INTERNAL`
/// (retryable) before answering.
pub fn is_retryable(code: &str) -> bool {
    matches!(
        code,
        "SOURCE_REVISION_MISMATCH"
            | "INDEX_STALE"
            | "INDEX_NOT_READY"
            | "SOURCE_PARSE_FAILED"
            | "SOURCE_UNAVAILABLE"
            | "CONTEXT_BUDGET_EXCEEDED"
            | "CONFLICTING_EVIDENCE"
            | "STORAGE_COMMIT_UNKNOWN"
            | "STORAGE_UNAVAILABLE"
            | "INDEX_PROJECTION_FAILED"
            | "MODEL_UNAVAILABLE"
            | "TIMEOUT"
            | "RATE_LIMITED"
            | "INTERNAL"
            | "LIVE_UNREACHABLE"
            | "GRAPH_RESTORE_INCOMPLETE"
            | "GATEWAY_UNAVAILABLE"
            | "UPSTREAM_UNREACHABLE"
            | "SNAPSHOT_RESTORE_INCOMPLETE"
    )
}
