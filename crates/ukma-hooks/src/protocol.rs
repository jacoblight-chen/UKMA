//! The hook protocol (M9-S13, REQ-MC-16).
//!
//! An agent runtime calls a hook at four points in its life. The plugin is a thin
//! process that marshals one event to this crate over JSON, so the protocol is the
//! wire format: one request object in, one outcome object out, no shared state.
//!
//! The rule that shapes every type here: **a hook must never block or fail the
//! agent**. A memory call that times out, a gateway that is down, a malformed
//! event — all of them produce an outcome with `ok: false` and a reason, and the
//! agent continues without injected context. Memory is an optimisation of the
//! agent's context, not a dependency of it.

use serde::{Deserialize, Serialize};

/// Where the agent is in its lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HookEventKind {
    /// The agent is about to start; context may be injected.
    SessionStart,
    /// The agent is about to submit one prompt; context may be injected
    /// (per-prompt recall, M9-S13 extension).
    Prompt,
    /// One turn finished; the pair should be recorded.
    TurnEnd,
    /// The session is over; the transcript should be committed.
    SessionEnd,
    /// The agent errored; the failure is recorded but nothing is repaired.
    Error,
}

impl HookEventKind {
    /// Wire token.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SessionStart => "session_start",
            Self::Prompt => "prompt",
            Self::TurnEnd => "turn_end",
            Self::SessionEnd => "session_end",
            Self::Error => "error",
        }
    }

    /// Parse a wire token.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "session_start" => Some(Self::SessionStart),
            "prompt" => Some(Self::Prompt),
            "turn_end" => Some(Self::TurnEnd),
            "session_end" => Some(Self::SessionEnd),
            "error" => Some(Self::Error),
            _ => None,
        }
    }
}

/// One hook event, as a plugin sends it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HookEvent {
    /// Which lifecycle point this is.
    pub event: HookEventKind,
    /// Session the agent is in.
    pub session_id: String,
    /// Agent identity, for the turn author.
    #[serde(default)]
    pub agent_id: Option<String>,
    /// The user's message (`session_start` uses it as the retrieval query).
    #[serde(default)]
    pub user_message: Option<String>,
    /// The assistant's reply (`turn_end` only).
    #[serde(default)]
    pub assistant_message: Option<String>,
    /// The failure text (`error` only).
    #[serde(default)]
    pub error: Option<String>,
}

impl HookEvent {
    /// A start event that will retrieve with `query`.
    pub fn session_start(session_id: &str, query: &str) -> Self {
        Self {
            event: HookEventKind::SessionStart,
            session_id: session_id.to_string(),
            agent_id: None,
            user_message: Some(query.to_string()),
            assistant_message: None,
            error: None,
        }
    }

    /// A prompt about to be submitted; `text` is the retrieval query.
    pub fn prompt(session_id: &str, text: &str) -> Self {
        Self {
            event: HookEventKind::Prompt,
            session_id: session_id.to_string(),
            agent_id: None,
            user_message: Some(text.to_string()),
            assistant_message: None,
            error: None,
        }
    }

    /// A completed turn.
    pub fn turn_end(session_id: &str, user: &str, assistant: &str) -> Self {
        Self {
            event: HookEventKind::TurnEnd,
            session_id: session_id.to_string(),
            agent_id: None,
            user_message: Some(user.to_string()),
            assistant_message: Some(assistant.to_string()),
            error: None,
        }
    }

    /// The end of a session.
    pub fn session_end(session_id: &str) -> Self {
        Self {
            event: HookEventKind::SessionEnd,
            session_id: session_id.to_string(),
            agent_id: None,
            user_message: None,
            assistant_message: None,
            error: None,
        }
    }

    /// An agent failure.
    pub fn error(session_id: &str, message: &str) -> Self {
        Self {
            event: HookEventKind::Error,
            session_id: session_id.to_string(),
            agent_id: None,
            user_message: None,
            assistant_message: None,
            error: Some(message.to_string()),
        }
    }
}

/// What the plugin should do with the outcome.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HookOutcome {
    /// Whether the hook completed its work.
    pub ok: bool,
    /// Which lifecycle point ran.
    pub event: String,
    /// Text to inject into the agent's context, when there is any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inject: Option<String>,
    /// How many records were injected.
    #[serde(default)]
    pub injected: usize,
    /// Turns appended by this call.
    #[serde(default)]
    pub appended: usize,
    /// Whether an extraction was requested.
    #[serde(default)]
    pub extraction_requested: bool,
    /// Whether the session was committed.
    #[serde(default)]
    pub committed: bool,
    /// Why the hook did not complete. Present whenever `ok` is false.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The registered error code, when the failure came from the gateway.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// The extraction the hook recorded, when one was (S11-S02: the plugin
    /// can diff and review it without re-asking the service).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extraction_id: Option<String>,
    /// The durable extraction job the commit recorded, when one was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job_id: Option<String>,
}

impl HookOutcome {
    /// A successful outcome for `event`.
    pub fn ok(event: HookEventKind) -> Self {
        Self {
            ok: true,
            event: event.as_str().to_string(),
            ..Self::default()
        }
    }

    /// A non-blocking failure: the agent continues without this hook's work.
    pub fn degraded(event: HookEventKind, code: &str, reason: impl Into<String>) -> Self {
        Self {
            ok: false,
            event: event.as_str().to_string(),
            reason: Some(reason.into()),
            code: Some(code.to_string()),
            ..Self::default()
        }
    }

    /// Whether the agent's own execution should be interrupted. Never.
    pub fn blocks_agent(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_five_wire_tokens_round_trip() {
        for kind in [
            HookEventKind::SessionStart,
            HookEventKind::Prompt,
            HookEventKind::TurnEnd,
            HookEventKind::SessionEnd,
            HookEventKind::Error,
        ] {
            let token = kind.as_str();
            assert_eq!(HookEventKind::parse(token), Some(kind));
        }
    }

    #[test]
    fn a_wire_token_outside_the_five_is_refused() {
        assert_eq!(HookEventKind::parse("teleport"), None);
        assert_eq!(
            HookEventKind::parse("SESSION_START"),
            None,
            "tokens are case-sensitive"
        );
        assert_eq!(HookEventKind::parse(""), None);
    }

    #[test]
    fn an_unknown_event_variant_is_refused_by_serde() {
        let json = r#"{"event":"teleport","session_id":"s"}"#;
        let err = serde_json::from_str::<HookEvent>(json).expect_err("unknown variant");
        assert!(err.to_string().contains("unknown variant"), "{err}");
    }

    #[test]
    fn an_unknown_field_in_an_event_is_refused() {
        let json = r#"{"event":"turn_end","session_id":"s","warp":true}"#;
        let err = serde_json::from_str::<HookEvent>(json).expect_err("deny_unknown_fields");
        assert!(err.to_string().contains("unknown field"), "{err}");
    }

    #[test]
    fn an_unknown_field_in_an_outcome_is_refused() {
        let json = r#"{"ok":true,"event":"turn_end","extra":1}"#;
        let err = serde_json::from_str::<HookOutcome>(json).expect_err("deny_unknown_fields");
        assert!(err.to_string().contains("unknown field"), "{err}");
    }

    #[test]
    fn an_event_with_every_field_round_trips() {
        let event = HookEvent {
            event: HookEventKind::Error,
            session_id: "s-1".into(),
            agent_id: Some("claude-code".into()),
            user_message: Some("user text".into()),
            assistant_message: Some("assistant text".into()),
            error: Some("the model returned 500".into()),
        };
        let json = serde_json::to_string(&event).expect("serialize");
        let back: HookEvent = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back, event);
    }

    #[test]
    fn an_agent_id_survives_the_wire_round_trip() {
        let mut event = HookEvent::turn_end("s", "hi", "hello");
        event.agent_id = Some("agent-x".into());
        let json = serde_json::to_string(&event).expect("serialize");
        let back: HookEvent = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back.agent_id.as_deref(), Some("agent-x"));
    }

    #[test]
    fn an_absent_agent_id_defaults_to_none() {
        let event: HookEvent =
            serde_json::from_str(r#"{"event":"turn_end","session_id":"s"}"#).expect("decode");
        assert_eq!(event.agent_id, None);
        assert_eq!(event.user_message, None);
        assert_eq!(event.assistant_message, None);
        assert_eq!(event.error, None);
    }

    #[test]
    fn a_degraded_outcome_round_trips_keeping_code_and_reason() {
        let outcome = HookOutcome::degraded(
            HookEventKind::TurnEnd,
            crate::codes::TIMEOUT,
            "hook exceeded budget",
        );
        let json = serde_json::to_string(&outcome).expect("serialize");
        let back: HookOutcome = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back, outcome);
        assert_eq!(back.code.as_deref(), Some(crate::codes::TIMEOUT));
        assert_eq!(back.reason.as_deref(), Some("hook exceeded budget"));
    }

    #[test]
    fn an_injected_outcome_round_trips_keeping_the_block() {
        let mut outcome = HookOutcome::ok(HookEventKind::SessionStart);
        outcome.inject = Some("- [semantic] the deploy key rotates\n".into());
        outcome.injected = 1;
        let json = serde_json::to_string(&outcome).expect("serialize");
        assert!(json.contains("\"inject\""), "{json}");
        let back: HookOutcome = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back, outcome);
    }

    #[test]
    fn an_ok_outcome_serialises_without_the_failure_fields() {
        let outcome = HookOutcome::ok(HookEventKind::SessionStart);
        let json = serde_json::to_string(&outcome).expect("serialize");
        assert!(!json.contains("\"reason\""), "{json}");
        assert!(!json.contains("\"code\""), "{json}");
        assert!(!json.contains("\"inject\""), "{json}");
        assert!(!json.contains("\"extraction_id\""), "{json}");
        assert!(!json.contains("\"job_id\""), "{json}");
        let back: HookOutcome = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back, outcome);
    }

    #[test]
    fn a_blockless_outcome_never_blocks() {
        let ok = HookOutcome::ok(HookEventKind::Error);
        let degraded = HookOutcome::degraded(
            HookEventKind::Error,
            crate::codes::TRANSPORT,
            "gateway down",
        );
        assert!(!ok.blocks_agent());
        assert!(!degraded.blocks_agent());
    }
}
