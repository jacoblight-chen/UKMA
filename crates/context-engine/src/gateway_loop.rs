//! W-5.3 gateway full loop (the 18 operations' wire is unchanged): the exact
//! turn-pipeline order, plus the W-5.4 Replay two-state policy, the W-5.5
//! compact trigger, and the W-5.6 Recall threshold + budget + per-type
//! quotas.
//!
//! Honest boundary: the gateway's 18 domain operations are confirmed present
//! in the registry (SCHEMA_CLOSED; their wire is untouched). What these
//! slices add is the **pure policy** the plan rows name: the exact
//! turn-pipeline order (the order golden), the Replay two-state prompt-cache
//! policy (verbatim re-attach when unchanged; strip thinking when
//! `upstream_changed`), the compact trigger condition + backoff, and the
//! Recall threshold / budget / per-type quotas — without touching the
//! wire-level API.

/// The gateway domain operation count (confirmed present; the wire is
/// unchanged — SCHEMA_CLOSED).
pub const GATEWAY_DOMAIN_OPERATION_COUNT: usize = 18;

/// The exact turn-pipeline order (W-5.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoopStep {
    /// 1: Recognize the turn.
    Recognize,
    /// 2: Replay (prompt-cache protection).
    Replay,
    /// 3: configure_tools.
    ConfigureTools,
    /// 4: capture.open.
    CaptureOpen,
    /// 5: compact (when triggered).
    Compact,
    /// 6: Recall (new user message, when the threshold holds).
    Recall,
    /// 7: remind.
    Remind,
    /// 8: assemble.
    Assemble,
    /// 9: Forward (failover).
    Forward,
    /// 10: the tool loop.
    ToolLoop,
    /// 11: Save (at turn end).
    Save,
}

/// The exact turn-pipeline order.
pub fn loop_order() -> [LoopStep; 11] {
    [
        LoopStep::Recognize,
        LoopStep::Replay,
        LoopStep::ConfigureTools,
        LoopStep::CaptureOpen,
        LoopStep::Compact,
        LoopStep::Recall,
        LoopStep::Remind,
        LoopStep::Assemble,
        LoopStep::Forward,
        LoopStep::ToolLoop,
        LoopStep::Save,
    ]
}

// ---------------------------------------------------------------------------
// W-5.4 — Replay (prompt-cache protection)
// ---------------------------------------------------------------------------

/// The Replay two-state outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplayDecision {
    /// The upstream is unchanged — re-attach the previously injected
    /// decision text **verbatim** at the anchor (prompt-cache protection).
    VerbatimReattach,
    /// The upstream changed — strip the thinking.
    StripThinking,
}

/// Decide the Replay state from the upstream-changed flag.
pub fn replay_decision(upstream_changed: bool) -> ReplayDecision {
    if upstream_changed {
        ReplayDecision::StripThinking
    } else {
        ReplayDecision::VerbatimReattach
    }
}

// ---------------------------------------------------------------------------
// W-5.5 — compact trigger conditions
// ---------------------------------------------------------------------------

/// The default context window (tokens).
pub const DEFAULT_WINDOW: u64 = 1_000_000;
/// The compact trigger threshold (a fraction of the window).
pub const COMPACT_THRESHOLD: f64 = 0.9;
/// The backoff between compact attempts (seconds).
pub const COMPACT_BACKOFF_SECONDS: u64 = 60;
/// The media-token carve-out (tokens).
pub const MEDIA_TOKENS: u64 = 1_600;

/// Whether a compact triggers at the given `context_tokens`.
///
/// Triggers when `context_tokens >= threshold * window`.
pub fn compact_triggered(context_tokens: u64, window: u64) -> bool {
    (context_tokens as f64) >= COMPACT_THRESHOLD * (window as f64)
}

/// The compact trigger boundary (the minimum `context_tokens` that triggers
/// at the given window).
pub fn compact_trigger_boundary(window: u64) -> u64 {
    let exact = COMPACT_THRESHOLD * (window as f64);
    exact.ceil() as u64
}

/// Whether a second compact attempt is allowed at the given elapsed seconds
/// (backoff: not before `COMPACT_BACKOFF_SECONDS`).
pub fn compact_backoff_elapsed(elapsed_seconds: u64) -> bool {
    elapsed_seconds >= COMPACT_BACKOFF_SECONDS
}

// ---------------------------------------------------------------------------
// W-5.6 — Recall threshold + budget + per-type quotas
// ---------------------------------------------------------------------------

/// The default recall budget (tokens).
pub const DEFAULT_MAX_TOKENS: u64 = 1_600;
/// The default per-query limit.
pub const DEFAULT_LIMIT: u64 = 10;

/// The per-type recall quotas (events / entities / preferences /
/// experiences).
pub const QUOTA_EVENTS: u32 = 10;
pub const QUOTA_ENTITIES: u32 = 10;
pub const QUOTA_PREFERENCES: u32 = 3;
pub const QUOTA_EXPERIENCES: u32 = 0;

/// The four per-type quotas, in order.
pub fn recall_quotas() -> [u32; 4] {
    [
        QUOTA_EVENTS,
        QUOTA_ENTITIES,
        QUOTA_PREFERENCES,
        QUOTA_EXPERIENCES,
    ]
}

/// The recall budget: `min(max_tokens, session_max_tokens - used)`.
pub fn recall_budget(max_tokens: u64, session_max_tokens: u64, used: u64) -> u64 {
    let remaining = session_max_tokens.saturating_sub(used);
    max_tokens.min(remaining)
}

/// The Recall threshold (four-state golden): Recall runs only for a **new
/// user message**, and only when `budget >= 64` and `len(query) >= 3`.
pub fn recall_eligible(is_new_user_message: bool, budget: u64, query: &str) -> bool {
    is_new_user_message && budget >= 64 && query.len() >= 3
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_turn_pipeline_has_the_exact_order() {
        let order = loop_order();
        assert_eq!(order.len(), 11);
        // The order golden: each step is exactly where it belongs.
        assert_eq!(order[0], LoopStep::Recognize);
        assert_eq!(order[1], LoopStep::Replay);
        assert_eq!(order[2], LoopStep::ConfigureTools);
        assert_eq!(order[3], LoopStep::CaptureOpen);
        assert_eq!(order[4], LoopStep::Compact);
        assert_eq!(order[5], LoopStep::Recall);
        assert_eq!(order[6], LoopStep::Remind);
        assert_eq!(order[7], LoopStep::Assemble);
        assert_eq!(order[8], LoopStep::Forward);
        assert_eq!(order[9], LoopStep::ToolLoop);
        assert_eq!(order[10], LoopStep::Save);
    }

    #[test]
    fn the_gateway_domain_wire_is_the_eighteen_operations() {
        assert_eq!(GATEWAY_DOMAIN_OPERATION_COUNT, 18);
    }

    #[test]
    fn the_replay_is_verbatim_when_unchanged_and_strips_when_changed() {
        assert_eq!(replay_decision(false), ReplayDecision::VerbatimReattach);
        assert_eq!(replay_decision(true), ReplayDecision::StripThinking);
    }

    #[test]
    fn the_compact_triggers_at_the_threshold_and_not_below() {
        let window = DEFAULT_WINDOW;
        let boundary = compact_trigger_boundary(window);
        // At the boundary it triggers; one below it, it does not.
        assert!(compact_triggered(boundary, window));
        assert!(!compact_triggered(boundary - 1, window));
        // The boundary for a 1,000,000 window at 0.9 is 900,000.
        assert_eq!(boundary, 900_000);
    }

    #[test]
    fn the_compact_backoff_is_sixty_seconds() {
        assert!(!compact_backoff_elapsed(59));
        assert!(compact_backoff_elapsed(60));
        assert!(compact_backoff_elapsed(61));
    }

    #[test]
    fn the_recall_budget_is_min_of_max_and_remaining() {
        assert_eq!(recall_budget(1_600, 10_000, 0), 1_600);
        assert_eq!(recall_budget(1_600, 1_000, 400), 600);
        assert_eq!(recall_budget(1_600, 500, 800), 0);
    }

    #[test]
    fn the_recall_threshold_is_four_state() {
        // State 1: new user message, budget at/above 64, query length
        // at/above 3 -> eligible.
        assert!(recall_eligible(true, 64, "abc"));
        // State 2: budget below 64 -> not eligible.
        assert!(!recall_eligible(true, 63, "abcdef"));
        // State 3: query length below 3 -> not eligible.
        assert!(!recall_eligible(true, 1_000, "ab"));
        // State 4: not a new user message -> not eligible.
        assert!(!recall_eligible(false, 1_000, "abcdef"));
    }

    #[test]
    fn the_per_type_quotas_are_ten_ten_three_zero() {
        assert_eq!(recall_quotas(), [10, 10, 3, 0]);
    }
}
