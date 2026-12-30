//! Agent lifecycle hooks (M9-S13, REQ-MC-16, ADR-067 namespace).
//!
//! Five lifecycle points — `session_start`, `prompt`, `turn_end`, `session_end`,
//! `error` — are exposed as one JSON protocol so any agent runtime can call
//! them from a small plugin:
//!
//! ```text
//! ukma hook --event turn_end   < event.json   # one JSON object in, one out
//! ```
//!
//! Two properties are non-negotiable and every type here encodes them:
//!
//! - **A hook never blocks the agent.** A timeout, a refused scope, a gateway that
//!   is down — all become `{ok: false, code, reason}` and the agent carries on
//!   without injected context.
//! - **An install is idempotent.** `install` reports what it changed and re-running
//!   it changes nothing.

pub mod bridge;
pub mod capture;
pub mod gateway_ingest;
pub mod installer;
pub mod protocol;
pub mod queue;
pub mod runner;

pub use installer::{
    install, plan_install, FileAction, HookTarget, InstallPlan, InstallReport, PlannedFile,
    Workspace,
};
pub use protocol::{HookEvent, HookEventKind, HookOutcome};
pub use queue::OfflineQueue;
pub use runner::{HookConfig, HookRunner, SuppliedProposal, DEFAULT_TOP_K, MAX_INJECT_CHARS};

/// The wall-clock budget a hook has before it must give up.
///
/// The plugin enforces it; the protocol records it so an installer and a runtime
/// agree on the number instead of each inventing one.
pub const HOOK_TIMEOUT_MS: u64 = 1_500;

/// The command an installed hook runs. `{{binary}}` is replaced with the resolved
/// path, and the event is appended as `--event <kind>`.
pub const HOOK_COMMAND: &str = "{{binary}} hook";

/// Why a hook call produced a degraded outcome.
pub mod codes {
    /// The hook exceeded `HOOK_TIMEOUT_MS`.
    pub const TIMEOUT: &str = "TIMEOUT";
    /// The gateway could not be reached at all.
    pub const TRANSPORT: &str = "TRANSPORT";
    /// The event was not a valid hook event.
    pub const INVALID_EVENT: &str = "INVALID_ARGUMENT";
}

/// Decode an event from JSON, mapping any failure to a boxed degraded
/// outcome. The error is boxed so the wire protocol stays one small value:
/// the error of a decode is a diagnostic the plugin prints, not a
/// first-class result. Call sites that only need the fields go through
/// [`Deref`](std::ops::Deref).
pub fn decode_event(json: &str) -> Result<HookEvent, Box<HookOutcome>> {
    serde_json::from_str::<HookEvent>(json).map_err(|error| {
        Box::new(HookOutcome::degraded(
            HookEventKind::Error,
            codes::INVALID_EVENT,
            format!("not a hook event: {error}"),
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_malformed_event_is_a_degraded_outcome_not_a_panic() {
        let outcome = decode_event("{").expect_err("malformed");
        assert!(!outcome.ok);
        assert_eq!(outcome.code.as_deref(), Some(codes::INVALID_EVENT));
        assert!(!outcome.blocks_agent());
    }

    #[test]
    fn an_unknown_event_kind_is_refused() {
        let json = r#"{"event":"teleport","session_id":"s"}"#;
        let outcome = decode_event(json).expect_err("unknown kind");
        assert_eq!(outcome.code.as_deref(), Some(codes::INVALID_EVENT));
    }

    #[test]
    fn a_minimal_turn_end_decodes() {
        let json =
            r#"{"event":"turn_end","session_id":"s","user_message":"a","assistant_message":"b"}"#;
        let event = decode_event(json).expect("valid");
        assert_eq!(event.event, HookEventKind::TurnEnd);
        assert_eq!(event.session_id, "s");
    }

    #[test]
    fn the_timeout_is_a_number_the_installer_can_write() {
        assert_eq!(HOOK_TIMEOUT_MS, 1_500);
    }
}
