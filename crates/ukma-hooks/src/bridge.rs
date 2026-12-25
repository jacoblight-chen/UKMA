//! Platform payload bridge (W-114).
//!
//! An agent runtime's native hook payload is not the canonical [`HookEvent`]
//! shape, so a one-shot hook process installed with `--platform <name>` hands
//! the raw payload to this module and this module translates it into a
//! canonical event. The bridge is pure (no I/O), so it is unit-testable in
//! isolation. The state bridge (the `turn_end` → prior `prompt` link) lives in
//! the CLI, which owns the process-level file I/O.
//!
//! The bridge is lenient: a preview platform (Copilot) may rename fields across
//! releases, so each field is read from a small set of plausible names, a
//! missing optional field is `None`, and the only hard failure is an
//! unparseable payload — mapped to a degraded outcome so the agent carries on
//! (a hook never blocks).
//!
//! Disambiguation rule (a wrong edge is worse than a missing one):
//! - `session_start` / `prompt` carry exactly one text, and it is the user's,
//!   so an ambiguous `message` / `content` / `text` field is the user side;
//! - `turn_end`'s user side is authoritative from the state bridge (captured on
//!   the `prompt` event); the payload's own text is the assistant's (the turn's
//!   output). If the payload also carries an explicit user field and no state
//!   was captured, that explicit field is used.

use serde_json::Value;

use crate::codes;
use crate::protocol::{HookEvent, HookEventKind, HookOutcome};

/// The platforms whose native payload is not the canonical [`HookEvent`] shape
/// and therefore requires translation.
pub const PLATFORMS: &[&str] = &["copilot", "claude", "cursor", "dsh"];

/// Candidate names for the session identity, in priority order.
const SESSION_IDS: &[&str] = &[
    "session_id",
    "sessionId",
    "conversation_id",
    "conversationId",
    "thread_id",
    "threadId",
    "session",
];

/// Candidate names for the agent identity.
const AGENT_IDS: &[&str] = &["agent_id", "agentId", "agent"];

/// Explicit (unambiguous) user-side names.
const USER_EXPLICIT: &[&str] = &["user_message", "userMessage", "prompt", "query", "input"];

/// Ambiguous text fields — the user's in a `prompt` / `session_start`, the
/// assistant's in a `turn_end` (see the module disambiguation rule).
const USER_TEXT: &[&str] = &["message", "content", "text"];

/// Explicit (unambiguous) assistant-side names.
const ASSISTANT_EXPLICIT: &[&str] = &[
    "assistant_message",
    "assistantMessage",
    "assistant",
    "output",
    "response",
    "result",
];

/// Candidate names for error text.
const ERROR_SIDES: &[&str] = &["error", "error_message", "errorMessage", "reason"];

/// Read the first non-empty, trimmed string among `names` from `value`.
/// The result borrows from `value`, not from `names`.
fn field<'a>(value: &'a Value, names: &[&str]) -> Option<&'a str> {
    for name in names {
        if let Some(text) = value.get(name).and_then(Value::as_str) {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                return Some(trimmed);
            }
        }
    }
    None
}

/// Whether `platform` is one this bridge translates.
pub fn is_known(platform: &str) -> bool {
    PLATFORMS.contains(&platform)
}

/// Translate one native payload into a canonical event.
///
/// `prior_user` is the state bridge: for a `turn_end` whose platform payload
/// carries no user side (Copilot's `agentStop`), the CLI supplies the user
/// message it captured on the `prompt` event. An unknown `platform` is a named
/// refusal (likely a typo), not a silent generic translate.
pub fn translate(
    platform: &str,
    kind: HookEventKind,
    raw: &str,
    prior_user: Option<&str>,
) -> Result<HookEvent, Box<HookOutcome>> {
    if !is_known(platform) {
        return Err(Box::new(HookOutcome::degraded(
            kind,
            codes::INVALID_EVENT,
            format!(
                "unknown platform: {platform}; expected one of {}",
                PLATFORMS.join(", ")
            ),
        )));
    }
    let value: Value = serde_json::from_str(raw).map_err(|error| {
        Box::new(HookOutcome::degraded(
            kind,
            codes::INVALID_EVENT,
            format!("not JSON: {error}"),
        ))
    })?;
    if !value.is_object() {
        return Err(Box::new(HookOutcome::degraded(
            kind,
            codes::INVALID_EVENT,
            "the platform payload is not a JSON object".to_string(),
        )));
    }
    let session_id = field(&value, SESSION_IDS)
        .map(str::to_string)
        .unwrap_or_else(|| format!("{platform}-session"));
    let agent_id = field(&value, AGENT_IDS).map(str::to_string);
    let event = match kind {
        HookEventKind::SessionStart | HookEventKind::Prompt => {
            // The single text in these payloads is the user's.
            let user = field(&value, USER_EXPLICIT)
                .or_else(|| field(&value, USER_TEXT))
                .map(str::to_string);
            HookEvent {
                event: kind,
                session_id,
                agent_id,
                user_message: user,
                assistant_message: None,
                error: None,
            }
        }
        HookEventKind::TurnEnd => {
            // The user side is authoritative from the state bridge; fall back to
            // an explicit user field the platform may also carry (e.g. a DSH
            // plugin passing the full turn). The payload's own text is the
            // assistant's.
            let user = prior_user
                .map(str::to_string)
                .or_else(|| field(&value, USER_EXPLICIT).map(str::to_string));
            let assistant = field(&value, ASSISTANT_EXPLICIT)
                .or_else(|| field(&value, USER_TEXT))
                .map(str::to_string);
            HookEvent {
                event: kind,
                session_id,
                agent_id,
                user_message: user,
                assistant_message: assistant,
                error: None,
            }
        }
        HookEventKind::SessionEnd => HookEvent {
            event: kind,
            session_id,
            agent_id,
            user_message: None,
            assistant_message: None,
            error: None,
        },
        HookEventKind::Error => HookEvent {
            event: kind,
            session_id,
            agent_id,
            user_message: None,
            assistant_message: None,
            error: field(&value, ERROR_SIDES).map(str::to_string),
        },
    };
    Ok(event)
}

/// Peek the session identity out of a native payload without a full translate.
/// The state bridge uses it to know which file to read before translating a
/// `turn_end`.
pub fn peek_session_id(raw: &str) -> Option<String> {
    let value: Value = serde_json::from_str(raw).ok()?;
    field(&value, SESSION_IDS).map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copilot_prompt_payload_translates_to_a_prompt_event() {
        let raw = r#"{"sessionId":"s-1","prompt":"rotate the deploy key"}"#;
        let event = translate("copilot", HookEventKind::Prompt, raw, None).expect("translates");
        assert_eq!(event.event, HookEventKind::Prompt);
        assert_eq!(event.session_id, "s-1");
        assert_eq!(event.user_message.as_deref(), Some("rotate the deploy key"));
        assert_eq!(event.assistant_message, None);
    }

    #[test]
    fn a_copilot_turn_end_reads_the_user_from_the_state_bridge() {
        // Copilot's agentStop payload carries the turn output (assistant side)
        // but not the user side; the user comes from the state bridge.
        let raw = r#"{"thread_id":"s-2","message":"done: rotated the key"}"#;
        let event = translate(
            "copilot",
            HookEventKind::TurnEnd,
            raw,
            Some("rotate the deploy key"),
        )
        .expect("translates");
        assert_eq!(event.event, HookEventKind::TurnEnd);
        assert_eq!(event.session_id, "s-2");
        assert_eq!(event.user_message.as_deref(), Some("rotate the deploy key"));
        assert_eq!(
            event.assistant_message.as_deref(),
            Some("done: rotated the key")
        );
    }

    #[test]
    fn a_dsh_turn_end_reads_the_user_from_an_explicit_field() {
        // A DSH plugin passes the full turn; no state bridge is needed.
        let raw = r#"{"session_id":"s-3","user_message":"hi","assistant":"hello"}"#;
        let event = translate("dsh", HookEventKind::TurnEnd, raw, None).expect("translates");
        assert_eq!(event.user_message.as_deref(), Some("hi"));
        assert_eq!(event.assistant_message.as_deref(), Some("hello"));
    }

    #[test]
    fn an_unknown_platform_degrades_instead_of_panic() {
        let outcome = translate("emacs", HookEventKind::Prompt, r#"{"prompt":"x"}"#, None)
            .expect_err("unknown platform degrades");
        assert!(!outcome.ok);
        assert_eq!(outcome.code, Some(codes::INVALID_EVENT.to_string()));
    }

    #[test]
    fn a_non_object_payload_degrades() {
        let outcome = translate("copilot", HookEventKind::Prompt, r#"[1,2,3]"#, None)
            .expect_err("non-object degrades");
        assert!(!outcome.ok);
        assert_eq!(outcome.code, Some(codes::INVALID_EVENT.to_string()));
    }

    #[test]
    fn a_missing_optional_field_is_none_not_a_failure() {
        let raw = r#"{"sessionId":"s-4"}"#;
        let event =
            translate("copilot", HookEventKind::SessionStart, raw, None).expect("translates");
        assert_eq!(event.session_id, "s-4");
        assert_eq!(event.user_message, None);
        assert_eq!(event.agent_id, None);
    }

    #[test]
    fn peek_session_id_reads_the_session_without_a_full_translate() {
        assert_eq!(
            peek_session_id(r#"{"conversationId":"s-5"}"#),
            Some("s-5".to_string())
        );
        assert_eq!(peek_session_id(r#"[1,2]"#), None);
    }

    #[test]
    fn is_known_reports_the_supported_platforms() {
        for platform in PLATFORMS {
            assert!(is_known(platform), "{platform} is a known platform");
        }
        assert!(!is_known("emacs"));
    }
}
