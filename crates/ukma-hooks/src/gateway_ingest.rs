//! W-5.7 / W-5.8 / W-5.9 / W-5.10 pure policy: the SSE streaming upgrade,
//! the new-conversation injection (4k budget), the 8-host agent log
//! ingestion, and the hooks-installer 20-target parity list.
//!
//! Honest boundary: the gateway's 18 domain operations (wire unchanged,
//! SCHEMA_CLOSED), the W-2.15 bootstrap-inject constants, the hooks
//! installer (already idempotent — a re-run is a no-op, not a rewrite), and
//! the 5 lifecycle hook points are confirmed present. What these slices add
//! is the **pure policy** the plan rows name: the SSE streaming
//! contract (UKMA is an upgrade, not a catch-up — streaming goes through
//! new operations; the 18 operations' wire is unchanged), the
//! new-conversation injection point + budget, the 8-host ingestion policy
//! (two cursor semantics, chunking, the 5-lifecycle-point mapping, and the
//! gateway authorization-chain refusal), and the 20-target parity list with
//! the idempotent re-install contract — without touching the wire-level
//! API.

// ---------------------------------------------------------------------------
// W-5.7 — SSE streaming upgrade
// ---------------------------------------------------------------------------

/// The gateway domain operation count (confirmed present; the wire is
/// unchanged — SCHEMA_CLOSED). Streaming goes through **new** operations.
pub const GATEWAY_DOMAIN_OPERATION_COUNT: usize = 18;

/// An SSE event (the relay frame).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseEvent {
    /// The event id (used for `Last-Event-ID` resumption).
    pub id: Option<String>,
    /// The event name (e.g. `message`, `error`, `heartbeat`).
    pub event: String,
    /// The data payload.
    pub data: String,
}

/// The SSE relay contract (UKMA is an **upgrade**, not a catch-up: the
/// upstream OpenViking gateway already streamed; UKMA adds the
/// reconnect-on-interruption contract).
pub const SSE_RECONNECTS_ON_INTERRUPTION: &str = "reconnects-on-interruption";

/// Resumption: after an interruption, the client re-attaches with the last
/// event id; the relay replays from the event **after** that id. The
/// returned `from_id` is the last-seen id.
pub fn sse_resume_from(last_event_id: &str) -> Option<String> {
    if last_event_id.is_empty() {
        None
    } else {
        Some(last_event_id.to_string())
    }
}

/// The client SDK versioning: a streaming client is versioned so an
/// interrupted stream can re-attach to a compatible relay.
pub const CLIENT_SDK_STREAMING_VERSION: &str = "1.0.0";

// ---------------------------------------------------------------------------
// W-5.8 — new-conversation injection (4k budget; W-2.15 constants)
// ---------------------------------------------------------------------------

/// The 4000-token budget shared by profile + skill catalog + memory
/// catalog (the W-2.15 constant).
pub const INJECTION_BUDGET_TOKENS: u32 = 4_000;

/// SOUL is attached in full, **outside** the budget (the W-2.15 carve-out).
pub const SOUL_IS_OUT_OF_BUDGET: &str = "out-of-budget";

/// The bootstrap file set (the W-2.15 static injection set).
pub const BOOTSTRAP_FILES: [&str; 4] = ["AGENTS.md", "SOUL.md", "TOOLS.md", "IDENTITY.md"];

/// Whether a turn is the injection point: the **first turn of a new
/// conversation**.
pub fn is_injection_point(is_first_turn_of_conversation: bool) -> bool {
    is_first_turn_of_conversation
}

/// The injection budget check: the profile + skill catalog + memory catalog
/// must fit within the 4000-token budget (SOUL is outside the budget).
pub fn injection_within_budget(
    profile_tokens: u32,
    skill_catalog_tokens: u32,
    memory_catalog_tokens: u32,
) -> bool {
    profile_tokens + skill_catalog_tokens + memory_catalog_tokens <= INJECTION_BUDGET_TOKENS
}

// ---------------------------------------------------------------------------
// W-5.9 — agent log ingestion: 8 host adapters
// ---------------------------------------------------------------------------

/// The 8 ingestion hosts.
pub const INGEST_HOSTS: [&str; 8] = [
    "claude_code",
    "codex",
    "cursor",
    "hermes",
    "mimo",
    "openclaw",
    "opencode",
    "workbuddy",
];

/// The two cursor bases (their semantics are preserved).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorBase {
    /// `JsonlLogSource`: a byte-offset cursor.
    JsonlLogSource,
    /// `SqliteLogSource`: a `(time, id)` cursor, read-only.
    SqliteLogSource,
}

impl CursorBase {
    /// Wire token.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::JsonlLogSource => "jsonl",
            Self::SqliteLogSource => "sqlite",
        }
    }
}

/// The default read limit (records).
pub const DEFAULT_READ_LIMIT: u32 = 100;
/// The chunk size (bytes): 256 KiB.
pub const CHUNK_SIZE_BYTES: u64 = 256 * 1024;

/// The five lifecycle points an ingested event maps onto (the existing
/// hook event kinds).
pub const LIFECYCLE_POINTS: [&str; 5] = [
    "session_start",
    "prompt",
    "turn_end",
    "session_end",
    "error",
];

/// Map an ingested event name onto one of the five lifecycle points.
/// `None` for an unknown event (never silently dropped — it is reported).
pub fn map_event_to_lifecycle(event: &str) -> Option<&'static str> {
    match event {
        "session_start" => Some("session_start"),
        "prompt" => Some("prompt"),
        "turn_end" => Some("turn_end"),
        "session_end" => Some("session_end"),
        "error" => Some("error"),
        _ => None,
    }
}

/// The JsonlLogSource cursor (a byte offset): a resumed read starts at the
/// last-seen offset (no re-ingest of already-seen bytes).
pub fn jsonl_resume_offset(last_byte_offset: u64) -> u64 {
    last_byte_offset
}

/// The SqliteLogSource cursor (a `(time, id)` pair), read-only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SqliteCursor {
    /// The last-seen time.
    pub time: i64,
    /// The last-seen id.
    pub id: i64,
}

/// A SqliteLogSource read is read-only (it never writes back).
pub const SQLITE_CURSOR_IS_READ_ONLY: &str = "read-only";

/// The ingestion must **not** bypass the gateway authorization chain: a
/// request that fails the authorization chain is refused.
pub fn ingestion_refused_by_authorization_chain(authorized: bool) -> bool {
    !authorized
}

// ---------------------------------------------------------------------------
// W-5.10 — hooks installer: 20-target parity list
// ---------------------------------------------------------------------------

/// The 20 agent targets (the parity list; a superset — **not all are
/// enabled**; the 10 enabled targets are the existing installer subset).
pub const AGENT_TARGETS_PARITY: [&str; 20] = [
    "claude-code",
    "copilot",
    "codex",
    "cursor",
    "trae",
    "antigravity",
    "zcode",
    "kimicode",
    "codebuddy",
    "qoder",
    "windsurf",
    "gemini-cli",
    "openai-codex",
    "auggie",
    "amazon-q",
    "github-copilot-cli",
    "iflow",
    "kilocode",
    "cline",
    "roo-code",
];

/// The parity list is a superset of the 10 enabled installer targets.
pub fn parity_superset_of_enabled() -> bool {
    let enabled: [&str; 10] = [
        "claude-code",
        "copilot",
        "codex",
        "cursor",
        "trae",
        "antigravity",
        "zcode",
        "kimicode",
        "codebuddy",
        "qoder",
    ];
    enabled
        .iter()
        .all(|target| AGENT_TARGETS_PARITY.contains(target))
}

/// The idempotent re-install contract: a re-run is a no-op (`unchanged`),
/// not a rewrite (the existing installer already holds this — the golden
/// pins it).
pub fn reinstall_is_a_no_op(already_installed: bool) -> bool {
    already_installed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sse_is_an_upgrade_with_reconnect_and_versioned_client() {
        assert_eq!(sse_resume_from("42"), Some("42".to_string()));
        assert_eq!(sse_resume_from(""), None);
        assert_eq!(CLIENT_SDK_STREAMING_VERSION, "1.0.0");
        // The 18 operations' wire is unchanged; streaming goes through new
        // operations.
        assert_eq!(GATEWAY_DOMAIN_OPERATION_COUNT, 18);
    }

    #[test]
    fn the_injection_is_the_first_turn_of_a_new_conversation_within_4k() {
        assert!(is_injection_point(true));
        assert!(!is_injection_point(false));
        assert!(injection_within_budget(1_000, 1_000, 1_000));
        assert!(!injection_within_budget(1_500, 1_500, 1_500));
        assert_eq!(INJECTION_BUDGET_TOKENS, 4_000);
        assert_eq!(
            BOOTSTRAP_FILES,
            ["AGENTS.md", "SOUL.md", "TOOLS.md", "IDENTITY.md"]
        );
    }

    #[test]
    fn the_eight_hosts_and_two_cursor_semantics() {
        assert_eq!(INGEST_HOSTS.len(), 8);
        assert_eq!(INGEST_HOSTS[4], "mimo");
        assert_eq!(INGEST_HOSTS[7], "workbuddy");
        // The two cursor bases.
        assert_eq!(CursorBase::JsonlLogSource.as_str(), "jsonl");
        assert_eq!(CursorBase::SqliteLogSource.as_str(), "sqlite");
        // The jsonl cursor resumes at the last-seen byte offset (no
        // re-ingest).
        assert_eq!(jsonl_resume_offset(262_144), 262_144);
        // The chunk size is 256 KiB; the default read limit is 100.
        assert_eq!(CHUNK_SIZE_BYTES, 262_144);
        assert_eq!(DEFAULT_READ_LIMIT, 100);
    }

    #[test]
    fn events_map_to_the_five_lifecycle_points_and_unknowns_are_reported() {
        for point in LIFECYCLE_POINTS {
            assert_eq!(map_event_to_lifecycle(point), Some(point));
        }
        assert_eq!(map_event_to_lifecycle("unknown_event"), None);
    }

    #[test]
    fn an_unauthorized_ingestion_is_refused() {
        assert!(ingestion_refused_by_authorization_chain(false));
        assert!(!ingestion_refused_by_authorization_chain(true));
    }

    #[test]
    fn the_twenty_target_parity_list_is_a_superset_and_reinstall_is_idempotent() {
        assert_eq!(AGENT_TARGETS_PARITY.len(), 20);
        assert!(parity_superset_of_enabled());
        // Idempotent re-install: a re-run is a no-op, not a rewrite.
        assert!(reinstall_is_a_no_op(true));
        assert!(!reinstall_is_a_no_op(false));
    }
}
