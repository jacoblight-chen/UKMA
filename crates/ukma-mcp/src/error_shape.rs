//! W-3.14 (U7): success-shaped error shaping on the MCP surface.
//!
//! The plan row: a capability-missing outcome (NotIndexed / WSL / a missing
//! model, etc.) is a *guidance* response, not an error; `isError` is reserved
//! for the path-refusal class (`PathRefusalError`), the one case the host must
//! treat as a hard failure.
//!
//! Design: a closed gateway error is shaped into exactly one of two forms —
//!
//! - **Guidance** (the default): the JSON-RPC call *succeeds* (`result`, not
//!   `error`), the tool result is `isError: false`, and the single content
//!   block is the registry code plus a "what to do instead" line. This keeps a
//!   capability-missing or transient outcome on the success path so the model
//!   can read the remedy instead of the call being flagged as failed.
//! - **Tool error** (the path-refusal class only): the tool result is
//!   `isError: true` with the code and safe message, unchanged.
//!
//! The shaping is pure and closed: every code comes from the closed union in
//! `contracts/api/error-registry.yaml`, and every guidance line is a `&'static
//! str` (no dynamic text, no source text or credentials leak).

use crate::error::{FORBIDDEN, INTERNAL, NOT_FOUND, TIMEOUT};

/// A closed gateway error shaped for the MCP surface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShapedError {
    /// `true` only for the path-refusal class (a hard tool error).
    pub is_error: bool,
    /// The single content block: the code, the safe message, and — when shaped
    /// as guidance — a "what to do instead" line.
    pub text: String,
}

/// The path-refusal class: the only outcome surfaced as `isError: true`.
///
/// The plan row names `PathRefusalError` as the sole error kind. In the closed
/// error union, a refused *path* (the policy gate rejecting an operation on
/// grounds of retention / protection / safety) is `POLICY_DENIED` — a refusal of
/// the path itself, distinct from a missing capability or a transient state.
pub const PATH_REFUSAL: &str = "POLICY_DENIED";

/// Shape a closed gateway error for the MCP surface.
///
/// `code` must be a member of the closed union; an unknown code is treated as
/// guidance (never elevated to a tool error), so an unrecognised code can never
/// masquerade as a hard failure.
pub fn shape(code: &str, safe_message: &str) -> ShapedError {
    if code == PATH_REFUSAL {
        // The one hard failure: the path was refused.
        return ShapedError {
            is_error: true,
            text: format!("{code}: {safe_message}"),
        };
    }
    let guidance = guidance_for(code);
    ShapedError {
        is_error: false,
        text: format!("{code}: {safe_message} — {guidance}"),
    }
}

/// The "what to do instead" line for a code, or the default for any code that
/// has no dedicated line. Closed set: every value is a `&'static str`.
fn guidance_for(code: &str) -> &'static str {
    match code {
        // A capability the adapter / model cannot provide: say so and point at
        // the fallback (the graph-only / retrieval path), never fail.
        "CAPABILITY_UNAVAILABLE" => {
            "this capability is unavailable on this adapter; fall back to the graph / retrieval path"
        }
        // The index lags or is not ready yet: a transient state, retry or re-index.
        "INDEX_NOT_READY" => "the index is not ready yet; wait and retry, or trigger a re-index",
        "INDEX_STALE" => "the index is stale; retry, or trigger a re-index",
        // The source could not be read / parsed: transient or a bad revision.
        "SOURCE_UNAVAILABLE" => "the source could not be read; verify the revision and retry",
        "SOURCE_PARSE_FAILED" => "the source could not be parsed; check the diagnostics and retry",
        "SOURCE_REVISION_MISMATCH" => {
            "the source revision changed; fetch the latest revision and resubmit"
        }
        "SOURCE_TOO_LARGE" => "the source exceeds the size limit; narrow the request and resubmit",
        // Concurrency / idempotency: resubmit with a fresh token or key.
        "ETAG_MISMATCH" => "the revision changed; fetch the latest and resubmit",
        "IDEMPOTENCY_CONFLICT" => "an idempotency key was reused with a different payload; resubmit with a fresh key",
        // Limits: the request was too broad; narrow it (never silently truncated).
        "RESOURCE_LIMIT" => "the request exceeds a configured bound; narrow it and resubmit",
        "CURSOR_EXPIRED" => "the pagination cursor expired; restart the query with a fresh cursor",
        // Budget: not enough context; reduce the request scope.
        "INSUFFICIENT_CONTEXT_BUDGET" => "the context budget is insufficient; reduce the request scope",
        "CONTEXT_BUDGET_EXCEEDED" => "the operation exceeds the context budget; reduce the scope and retry",
        // Authorization: the principal cannot see / do this; request the scope.
        FORBIDDEN => "the principal lacks the required scope; request it, or use a principal that holds it",
        "UNAUTHENTICATED" => "no valid principal was presented; authenticate and retry",
        "DELEGATION_EXPIRED" => "the delegation token expired or was revoked; obtain a fresh token",
        "CROSS_SCOPE_DENIED" => "the target is outside this principal's scope; use an in-scope target",
        // Lookup: the resource is absent; adjust the target.
        NOT_FOUND => "the resource does not exist in this scope; verify the target id",
        // Consistency: the requested read level cannot be satisfied; downgrade the request.
        "CONSISTENCY_UNSUPPORTED" => "the requested consistency level is unsupported; lower the consistency and retry",
        // Validation: the argument was bad; fix it and resubmit.
        "INVALID_SCHEMA" | "INVALID_ARGUMENT" => {
            "the request failed validation; fix the highlighted field and resubmit"
        }
        "UNSUPPORTED_MEDIA_TYPE" => "no parser is registered for the media type; use a supported type",
        "CONFLICTING_EVIDENCE" => "the evidence conflicts; both sides are retained — resolve and resubmit",
        "EVIDENCE_REQUIRED" => "the mutation requires evidence; supply it and resubmit",
        "LINK_STATE_CONFLICT" => "the link state transition is illegal; use a permitted transition",
        // Transient: retry.
        "STORAGE_COMMIT_UNKNOWN" => "the commit outcome is unknown; resolve via the idempotency receipt",
        "STORAGE_UNAVAILABLE" => "the store is unavailable; retry",
        TIMEOUT => "the operation timed out; retry",
        // Anything unrecognised is guidance by default so it can never
        // masquerade as a hard failure.
        INTERNAL => "an internal error occurred; retry, or report if it persists",
        _ => "the operation could not be completed; adjust the request and retry",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_capability_missing_code_is_guidance_not_an_error() {
        let shaped = shape(
            "CAPABILITY_UNAVAILABLE",
            "the embedding model is unavailable",
        );
        assert!(
            !shaped.is_error,
            "capability-missing is guidance, not a tool error"
        );
        assert!(shaped.text.starts_with("CAPABILITY_UNAVAILABLE:"));
        assert!(shaped
            .text
            .contains("fall back to the graph / retrieval path"));
    }

    #[test]
    fn the_path_refusal_class_is_the_only_tool_error() {
        let refusal = shape(PATH_REFUSAL, "the path is refused by policy");
        assert!(
            refusal.is_error,
            "a path refusal is the one hard tool error"
        );
        assert_eq!(refusal.text, "POLICY_DENIED: the path is refused by policy");

        // Every guidance code is a non-error.
        for code in [
            "CAPABILITY_UNAVAILABLE",
            "INDEX_NOT_READY",
            "INDEX_STALE",
            "SOURCE_UNAVAILABLE",
            "SOURCE_PARSE_FAILED",
            "SOURCE_REVISION_MISMATCH",
            "SOURCE_TOO_LARGE",
            "ETAG_MISMATCH",
            "IDEMPOTENCY_CONFLICT",
            "RESOURCE_LIMIT",
            "CURSOR_EXPIRED",
            "INSUFFICIENT_CONTEXT_BUDGET",
            "CONTEXT_BUDGET_EXCEEDED",
            "UNAUTHENTICATED",
            "DELEGATION_EXPIRED",
            "CROSS_SCOPE_DENIED",
            NOT_FOUND,
            "CONSISTENCY_UNSUPPORTED",
            "INVALID_ARGUMENT",
            "UNSUPPORTED_MEDIA_TYPE",
            "CONFLICTING_EVIDENCE",
            "EVIDENCE_REQUIRED",
            "LINK_STATE_CONFLICT",
            "STORAGE_COMMIT_UNKNOWN",
            "STORAGE_UNAVAILABLE",
            TIMEOUT,
            INTERNAL,
        ] {
            assert!(
                !shape(code, "m").is_error,
                "`{code}` is guidance, not a tool error"
            );
        }
    }

    #[test]
    fn the_guidance_keeps_the_code_and_message() {
        let shaped = shape("INDEX_NOT_READY", "projection not visible");
        assert!(shaped
            .text
            .starts_with("INDEX_NOT_READY: projection not visible — "));
        assert!(shaped.text.ends_with("retry, or trigger a re-index"));
    }

    #[test]
    fn an_unknown_code_is_never_elevated_to_a_tool_error() {
        let shaped = shape("NOT_A_REAL_CODE", "whatever");
        assert!(
            !shaped.is_error,
            "an unrecognised code is guidance, never a hard tool error"
        );
        assert!(shaped.text.contains("adjust the request and retry"));
    }
}
