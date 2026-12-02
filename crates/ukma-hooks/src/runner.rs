//! Running one hook event against the memory domain (M9-S13).
//!
//! The runner is the only place that knows the mapping from a lifecycle point to
//! the operations that implement it:
//!
//! | event | operations |
//! |---|---|
//! | `session_start` | `memory.search` (planned), top-k summaries injected |
//! | `turn_end` | `memory.session_append` ×2, then `memory.extract` when proposals exist |
//! | `session_end` | `memory.session_commit` with `extract: true` |
//! | `error` | nothing is repaired; the failure is reported |
//!
//! Every failure is caught and turned into a degraded outcome, because a hook that
//! can stop an agent is a hook nobody leaves enabled.

use memory_domain::domain::{
    AppendTurn, CommitSession, DetailLevel, ExtractionProposal, MemoryQuery, SearchMemory,
    StoreExtraction,
};
use memory_domain::service::MemoryService;
use ukma_contracts::RequestContext;

use crate::protocol::{HookEvent, HookEventKind, HookOutcome};

/// How many records a `session_start` may inject.
pub const DEFAULT_TOP_K: u32 = 5;
/// Character ceiling for the injected block, so a start hook cannot flood the
/// agent's prompt.
pub const MAX_INJECT_CHARS: usize = 4_000;

/// How a hook is configured.
#[derive(Debug, Clone, PartialEq)]
pub struct HookConfig {
    /// Records a start hook may inject.
    pub top_k: u32,
    /// Whether `turn_end` asks for extraction.
    pub extract_on_turn_end: bool,
    /// Whether `session_end` asks for extraction over the archived range.
    pub extract_on_session_end: bool,
    /// Character ceiling for the injected block.
    pub max_inject_chars: usize,
}

impl Default for HookConfig {
    fn default() -> Self {
        Self {
            top_k: DEFAULT_TOP_K,
            extract_on_turn_end: true,
            extract_on_session_end: true,
            max_inject_chars: MAX_INJECT_CHARS,
        }
    }
}

/// One pre-computed extraction proposal the caller supplies.
///
/// The hook process has no model, so it cannot invent proposals; it accepts the
/// ones an extractor produced (or none) and records only what it was given.
#[derive(Debug, Clone, PartialEq)]
pub struct SuppliedProposal {
    /// Claim identity.
    pub key: String,
    /// Memory kind token.
    pub kind: String,
    /// Model confidence in `[0,1]`.
    pub confidence: f64,
    /// Structured payload.
    pub payload: serde_json::Map<String, serde_json::Value>,
}

/// A hook runner bound to one memory service.
pub struct HookRunner {
    service: std::sync::Arc<MemoryService>,
    config: HookConfig,
}

impl HookRunner {
    /// Build a runner.
    pub fn new(service: std::sync::Arc<MemoryService>) -> Self {
        Self {
            service,
            config: HookConfig::default(),
        }
    }

    /// Replace the configuration.
    pub fn with_config(mut self, config: HookConfig) -> Self {
        self.config = config;
        self
    }

    /// The active configuration.
    pub fn config(&self) -> &HookConfig {
        &self.config
    }

    /// Run one event. Never returns an error: a failure is a degraded outcome.
    pub fn run(&self, ctx: &RequestContext, event: &HookEvent) -> HookOutcome {
        let kind = event.event;
        let result = match kind {
            HookEventKind::SessionStart => self.session_start(ctx, event),
            HookEventKind::TurnEnd => self.turn_end(ctx, event, &[]),
            HookEventKind::SessionEnd => self.session_end(ctx, event),
            HookEventKind::Error => self.record_error(ctx, event),
        };
        match result {
            Ok(outcome) => outcome,
            Err((code, reason)) => HookOutcome::degraded(kind, &code, reason),
        }
    }

    /// Run a `turn_end` with proposals an extractor produced.
    pub fn run_turn_end_with(
        &self,
        ctx: &RequestContext,
        event: &HookEvent,
        proposals: &[SuppliedProposal],
    ) -> HookOutcome {
        match self.turn_end(ctx, event, proposals) {
            Ok(outcome) => outcome,
            Err((code, reason)) => HookOutcome::degraded(event.event, &code, reason),
        }
    }

    fn session_start(
        &self,
        ctx: &RequestContext,
        event: &HookEvent,
    ) -> std::result::Result<HookOutcome, (String, String)> {
        let query = event.user_message.clone().unwrap_or_default();
        let mut outcome = HookOutcome::ok(event.event);
        if query.trim().is_empty() {
            // Nothing to retrieve for: a start with no request injects nothing.
            return Ok(outcome);
        }
        let request = SearchMemory {
            query: MemoryQuery {
                query,
                kinds: Vec::new(),
                language: None,
                after: None,
                before: None,
                min_trust: None,
                max_results: self.config.top_k.clamp(1, 50),
                detail: DetailLevel::Summary,
                max_tokens: 20_000,
                rerank: None,
                namespaces: Vec::new(),
                plan: true,
            },
        };
        let page = self
            .service
            .search(ctx, &request)
            .map_err(|error| (error.code().to_string(), error.to_string()))?;
        let mut block = String::new();
        let mut injected = 0usize;
        for view in page.items {
            let line = format!(
                "- [{}] {}\n",
                view.kind.as_str(),
                view.summary
                    .as_deref()
                    .or(view.abstract_line.as_deref())
                    .unwrap_or(&view.reference.id)
            );
            if block.len() + line.len() > self.config.max_inject_chars {
                break;
            }
            block.push_str(&line);
            injected += 1;
        }
        if injected > 0 {
            outcome.inject = Some(block);
            outcome.injected = injected;
        }
        Ok(outcome)
    }

    fn turn_end(
        &self,
        ctx: &RequestContext,
        event: &HookEvent,
        proposals: &[SuppliedProposal],
    ) -> std::result::Result<HookOutcome, (String, String)> {
        let mut outcome = HookOutcome::ok(event.event);
        let user = event.user_message.clone().unwrap_or_default();
        let assistant = event.assistant_message.clone().unwrap_or_default();
        if user.trim().is_empty() && assistant.trim().is_empty() {
            // A turn with no text has nothing to record; that is not a failure.
            return Ok(outcome);
        }
        // A turn is two records, and they are appended in order so the transcript
        // reads back the way it happened.
        for (role, text) in [("user", &user), ("assistant", &assistant)] {
            if text.trim().is_empty() {
                continue;
            }
            self.service
                .session_append(
                    ctx,
                    &AppendTurn {
                        session_id: event.session_id.clone(),
                        role: (*role).to_string(),
                        text: text.clone(),
                        index: None,
                    },
                )
                .map_err(|error| (error.code().to_string(), error.to_string()))?;
            outcome.appended += 1;
        }
        if self.config.extract_on_turn_end && !proposals.is_empty() {
            let recorded: Vec<ExtractionProposal> = proposals
                .iter()
                .map(|proposal| ExtractionProposal {
                    key: proposal.key.clone(),
                    kind: proposal.kind.clone(),
                    confidence: proposal.confidence,
                    payload: proposal.payload.clone(),
                })
                .collect();
            self.service
                .store_extraction(
                    ctx,
                    &StoreExtraction {
                        proposals: recorded,
                        source: "session".to_string(),
                        session_id: Some(event.session_id.clone()),
                    },
                )
                .map_err(|error| (error.code().to_string(), error.to_string()))?;
            outcome.extraction_requested = true;
        }
        Ok(outcome)
    }

    fn session_end(
        &self,
        ctx: &RequestContext,
        event: &HookEvent,
    ) -> std::result::Result<HookOutcome, (String, String)> {
        let mut outcome = HookOutcome::ok(event.event);
        self.service
            .session_commit(
                ctx,
                &CommitSession {
                    session_id: event.session_id.clone(),
                    retain_recent_turns: None,
                    extract: self.config.extract_on_session_end,
                },
            )
            .map_err(|error| (error.code().to_string(), error.to_string()))?;
        outcome.committed = true;
        outcome.extraction_requested = self.config.extract_on_session_end;
        Ok(outcome)
    }

    fn record_error(
        &self,
        _ctx: &RequestContext,
        event: &HookEvent,
    ) -> std::result::Result<HookOutcome, (String, String)> {
        // An error hook is a report, not a repair: it records nothing into memory
        // and must never itself fail the agent. The message travels back so the
        // plugin can log it beside the agent's own diagnostics.
        let mut outcome = HookOutcome::ok(event.event);
        if let Some(message) = event.error.as_deref() {
            outcome.reason = Some(message.to_string());
        }
        Ok(outcome)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::HookEventKind;

    #[test]
    fn an_outcome_never_blocks_the_agent() {
        let degraded = HookOutcome::degraded(HookEventKind::TurnEnd, "TIMEOUT", "slow");
        assert!(!degraded.ok);
        assert!(!degraded.blocks_agent());
        assert!(!HookOutcome::ok(HookEventKind::SessionEnd).blocks_agent());
    }

    #[test]
    fn event_kinds_round_trip() {
        for kind in [
            HookEventKind::SessionStart,
            HookEventKind::TurnEnd,
            HookEventKind::SessionEnd,
            HookEventKind::Error,
        ] {
            assert_eq!(HookEventKind::parse(kind.as_str()), Some(kind));
        }
        assert_eq!(HookEventKind::parse("unknown"), None);
    }
}
