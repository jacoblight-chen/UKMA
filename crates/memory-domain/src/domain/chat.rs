//! Wire types for `memory.chat` (ADR-093): one turn of the chat agent.
//!
//! The turn is turn-granular: the caller supplies the message (and, when a
//! VLM is wired, image URLs); the response carries the assistant text plus
//! honest stats (tool calls, injected memories, warnings). The model is never
//! part of the wire contract.

use serde::{Deserialize, Serialize};

/// `memory.chat` request (ADR-093).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatTurn {
    /// The session the turn belongs to; absent when the caller has no
    /// session of its own (the turn runs on a transient session).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    /// The user message (non-empty).
    pub message: String,
    /// Image URLs to describe with the VLM when one is wired; an absent or
    /// empty list means a text-only turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub images: Option<Vec<String>>,
}

/// `memory.chat` response (ADR-093).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatTurnView {
    /// The final assistant text.
    pub response: String,
    /// The number of `search_memory` tool calls across the bounded loop.
    pub tool_calls: usize,
    /// The number of memories injected into the prompt for this turn.
    pub injected_memories: usize,
    /// Honest, non-fatal notes (e.g. "VLM unavailable; image not described",
    /// or a failed model call that degraded the answer).
    pub warnings: Vec<String>,
}
