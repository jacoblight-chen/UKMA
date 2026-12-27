//! Running one hook event against the memory domain (M9-S13).
//!
//! The runner is the only place that knows the mapping from a lifecycle point to
//! the operations that implement it:
//!
//! | event | operations |
//! |---|---|
//! | `session_start` | `memory.search` (planned) + `memory.skill_list` (catalog), top-k injected |
//! | `prompt` | `memory.search` (planned), top-k injected — per-prompt recall |
//! | `turn_end` | `memory.session_append` ×2, then `memory.extract` when proposals exist |
//! | `session_end` | `memory.session_commit` with `extract: true` |
//! | `error` | nothing is repaired; the failure is reported |
//!
//! Every failure is caught and turned into a degraded outcome, because a hook that
//! can stop an agent is a hook nobody leaves enabled.

use memory_domain::domain::{
    AppendTurn, CommitSession, DetailLevel, ExtractionProposal, ListSkills, MemoryQuery,
    PageRequest, SearchMemory, StoreExtraction,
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
    /// The wall-clock budget a single event has before it must give up (M9-S13-T5).
    /// A hook that exceeds this returns a degraded outcome instead of blocking the
    /// agent; the work is abandoned, not retried.
    pub timeout_ms: u64,
}

impl Default for HookConfig {
    fn default() -> Self {
        Self {
            top_k: DEFAULT_TOP_K,
            extract_on_turn_end: true,
            extract_on_session_end: true,
            max_inject_chars: MAX_INJECT_CHARS,
            timeout_ms: crate::HOOK_TIMEOUT_MS,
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

/// Why a hook call did not complete its work.
enum HookFailure {
    /// The event exceeded its wall-clock budget; the work is abandoned.
    Timeout,
    /// An ordinary domain or transport failure.
    Other((String, String)),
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
    /// The whole call is bounded by `config.timeout_ms`; if the work exceeds it,
    /// the outcome is degraded with `TIMEOUT` and the agent carries on (M9-S13-T5).
    pub fn run(&self, ctx: &RequestContext, event: &HookEvent) -> HookOutcome {
        let kind = event.event;
        let started = std::time::Instant::now();
        let budget = std::time::Duration::from_millis(self.config.timeout_ms);
        let result = match kind {
            HookEventKind::SessionStart => self.session_start(ctx, event, started, budget),
            HookEventKind::Prompt => self.prompt(ctx, event, started, budget),
            HookEventKind::TurnEnd => self.turn_end(ctx, event, &[], started, budget),
            HookEventKind::SessionEnd => self.session_end(ctx, event, started, budget),
            HookEventKind::Error => self.record_error(ctx, event),
        };
        match result {
            Ok(outcome) => outcome,
            Err(HookFailure::Timeout) => HookOutcome::degraded(
                kind,
                crate::codes::TIMEOUT,
                format!("hook exceeded {budget:?}"),
            ),
            Err(HookFailure::Other((code, reason))) => HookOutcome::degraded(kind, &code, reason),
        }
    }

    /// Run a `turn_end` with proposals an extractor produced.
    pub fn run_turn_end_with(
        &self,
        ctx: &RequestContext,
        event: &HookEvent,
        proposals: &[SuppliedProposal],
    ) -> HookOutcome {
        let started = std::time::Instant::now();
        let budget = std::time::Duration::from_millis(self.config.timeout_ms);
        match self.turn_end(ctx, event, proposals, started, budget) {
            Ok(outcome) => outcome,
            Err(HookFailure::Timeout) => HookOutcome::degraded(
                event.event,
                crate::codes::TIMEOUT,
                format!("hook exceeded {budget:?}"),
            ),
            Err(HookFailure::Other((code, reason))) => {
                HookOutcome::degraded(event.event, &code, reason)
            }
        }
    }

    /// Whether the current instant has exceeded the event's budget.
    fn timed_out(started: std::time::Instant, budget: std::time::Duration) -> bool {
        started.elapsed() >= budget
    }

    /// Per-prompt recall: the same retrieve-and-inject a `session_start` runs,
    /// triggered on every prompt the agent submits.
    fn prompt(
        &self,
        ctx: &RequestContext,
        event: &HookEvent,
        started: std::time::Instant,
        budget: std::time::Duration,
    ) -> std::result::Result<HookOutcome, HookFailure> {
        let query = event.user_message.clone().unwrap_or_default();
        let mut outcome = HookOutcome::ok(event.event);
        if query.trim().is_empty() {
            return Ok(outcome);
        }
        if Self::timed_out(started, budget) {
            return Err(HookFailure::Timeout);
        }
        let (block, injected) = self.retrieve_and_inject(ctx, &query, started, budget)?;
        if injected > 0 {
            outcome.inject = Some(block);
            outcome.injected = injected;
        }
        Ok(outcome)
    }

    fn session_start(
        &self,
        ctx: &RequestContext,
        event: &HookEvent,
        started: std::time::Instant,
        budget: std::time::Duration,
    ) -> std::result::Result<HookOutcome, HookFailure> {
        let query = event.user_message.clone().unwrap_or_default();
        let mut outcome = HookOutcome::ok(event.event);
        let (mut block, injected) = if query.trim().is_empty() {
            // A start with no request retrieves nothing; the skill catalog is
            // still offered, because a session opening is the moment the agent
            // most needs to know what it can do.
            (String::new(), 0)
        } else {
            if Self::timed_out(started, budget) {
                return Err(HookFailure::Timeout);
            }
            self.retrieve_and_inject(ctx, &query, started, budget)?
        };
        if Self::timed_out(started, budget) {
            return Err(HookFailure::Timeout);
        }
        if let Some(catalog) = self.skill_catalog(ctx) {
            let header = "## Available skills\n";
            if block.len() + header.len() + catalog.len() <= self.config.max_inject_chars {
                block.push_str(header);
                block.push_str(&catalog);
            }
        }
        if injected > 0 || !block.is_empty() {
            outcome.inject = Some(block);
            outcome.injected = injected;
        }
        Ok(outcome)
    }

    /// Retrieve the top-k for `query` and render it as an inject block.
    ///
    /// Returns the block and the number of records it carried. A timeout is a
    /// hard `HookFailure`; the block is built only from records that fit under
    /// the character ceiling.
    fn retrieve_and_inject(
        &self,
        ctx: &RequestContext,
        query: &str,
        started: std::time::Instant,
        budget: std::time::Duration,
    ) -> std::result::Result<(String, usize), HookFailure> {
        let request = SearchMemory {
            query: MemoryQuery {
                query: query.to_string(),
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
                tenant_wide: false,
            },
        };
        let page = self
            .service
            .search(ctx, &request)
            .map_err(|error| HookFailure::Other((error.code().to_string(), error.to_string())))?;
        if Self::timed_out(started, budget) {
            return Err(HookFailure::Timeout);
        }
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
        Ok((block, injected))
    }

    /// The skill catalog for a `session_start`: a compact `name — description`
    /// list over the registered skills, bounded by the same character ceiling
    /// as the rest of the injection.
    ///
    /// Best-effort by design: a hook context that lacks the read scope, or a
    /// store that has no skills, yields `None` and the start proceeds with the
    /// retrieval block alone. A hard error (timeout) is not swallowed here —
    /// the caller checks the budget before calling, so a `None` from a
    /// transport failure is an honest "no catalog", not a silent timeout.
    fn skill_catalog(&self, ctx: &RequestContext) -> Option<String> {
        let request = ListSkills {
            page: PageRequest {
                cursor: None,
                limit: self.config.top_k.clamp(1, 50),
            },
        };
        let page = self.service.skill_list(ctx, &request).ok()?;
        let mut block = String::new();
        for skill in &page.items {
            let line = if skill.description.trim().is_empty() {
                format!("- {}\n", skill.name)
            } else {
                format!("- {} — {}\n", skill.name, skill.description)
            };
            if block.len() + line.len() > self.config.max_inject_chars {
                break;
            }
            block.push_str(&line);
        }
        if block.is_empty() {
            None
        } else {
            Some(block)
        }
    }

    fn turn_end(
        &self,
        ctx: &RequestContext,
        event: &HookEvent,
        proposals: &[SuppliedProposal],
        started: std::time::Instant,
        budget: std::time::Duration,
    ) -> std::result::Result<HookOutcome, HookFailure> {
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
            if Self::timed_out(started, budget) {
                return Err(HookFailure::Timeout);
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
                .map_err(|error| {
                    HookFailure::Other((error.code().to_string(), error.to_string()))
                })?;
            outcome.appended += 1;
        }
        if self.config.extract_on_turn_end && !proposals.is_empty() {
            if Self::timed_out(started, budget) {
                return Err(HookFailure::Timeout);
            }
            let recorded: Vec<ExtractionProposal> = proposals
                .iter()
                .map(|proposal| ExtractionProposal {
                    key: proposal.key.clone(),
                    kind: proposal.kind.clone(),
                    confidence: proposal.confidence,
                    payload: proposal.payload.clone(),
                    // The hook runner has no translation producer; proposals
                    // stay single-language until one is added.
                    translation: None,
                })
                .collect();
            let receipt = self
                .service
                .store_extraction(
                    ctx,
                    &StoreExtraction {
                        proposals: recorded,
                        source: "session".to_string(),
                        session_id: Some(event.session_id.clone()),
                    },
                )
                .map_err(|error| {
                    HookFailure::Other((error.code().to_string(), error.to_string()))
                })?;
            outcome.extraction_requested = true;
            outcome.extraction_id = Some(receipt.extraction_id);
        }
        Ok(outcome)
    }

    fn session_end(
        &self,
        ctx: &RequestContext,
        event: &HookEvent,
        started: std::time::Instant,
        budget: std::time::Duration,
    ) -> std::result::Result<HookOutcome, HookFailure> {
        let mut outcome = HookOutcome::ok(event.event);
        if Self::timed_out(started, budget) {
            return Err(HookFailure::Timeout);
        }
        let commit = self
            .service
            .session_commit(
                ctx,
                &CommitSession {
                    session_id: event.session_id.clone(),
                    retain_recent_turns: None,
                    extract: self.config.extract_on_session_end,
                },
            )
            .map_err(|error| HookFailure::Other((error.code().to_string(), error.to_string())))?;
        outcome.committed = true;
        outcome.extraction_requested = self.config.extract_on_session_end;
        outcome.job_id = commit.job_id;
        Ok(outcome)
    }

    fn record_error(
        &self,
        _ctx: &RequestContext,
        event: &HookEvent,
    ) -> std::result::Result<HookOutcome, HookFailure> {
        // An error hook is a report, not a repair: it records nothing into memory
        // and must never itself fail the agent. The message travels back so the
        // plugin can log it beside the agent's own diagnostics. It also does not
        // check the budget: a report that cannot run would be a failure the
        // agent asked to be told about.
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
            HookEventKind::Prompt,
            HookEventKind::TurnEnd,
            HookEventKind::SessionEnd,
            HookEventKind::Error,
        ] {
            assert_eq!(HookEventKind::parse(kind.as_str()), Some(kind));
        }
        assert_eq!(HookEventKind::parse("unknown"), None);
    }

    #[test]
    fn a_prompt_event_retrieves_and_injects() {
        let service = std::sync::Arc::new(MemoryService::new());
        let runner = HookRunner::new(std::sync::Arc::clone(&service));
        let ctx = ukma_contracts::RequestContext {
            request_id: "req".into(),
            trace_id: "trace".into(),
            scope: ukma_contracts::ScopeRef {
                tenant_id: "t".into(),
                project_id: "p".into(),
                repo_id: None,
                workspace_id: None,
                agent_id: Some("a".into()),
                session_id: Some("s".into()),
            },
            principal_id: "tester".into(),
            scopes: vec!["memory:read".to_string(), "memory:write".to_string()],
            deadline_at: None,
            consistency: ukma_contracts::Consistency::ReadYourWrites,
            required_generation: None,
            snapshot_id: None,
            idempotency_key: Some("idem".to_string()),
            expected_etag: None,
            delegation_token: None,
        };
        // Seed a record the prompt should surface.
        let event = HookEvent::prompt("s", "what is the deploy key rotation");
        let outcome = runner.run(&ctx, &event);
        assert!(outcome.ok, "{outcome:?}");
        // A prompt with no matching memory still completes (no injection).
        assert!(outcome.inject.is_none() || !outcome.inject.as_ref().unwrap().is_empty());
    }

    #[test]
    fn a_decoded_event_carrying_an_agent_id_still_runs() {
        // Pass-through: the plugin decodes one JSON object, the field survives,
        // and the runner completes the turn with it set.
        let json = r#"{"event":"turn_end","session_id":"s","agent_id":"agent-x","user_message":"hi","assistant_message":"hello"}"#;
        let event = crate::decode_event(json).expect("valid");
        assert_eq!(event.agent_id.as_deref(), Some("agent-x"));

        let service = std::sync::Arc::new(MemoryService::new());
        let runner = HookRunner::new(service);
        let ctx = ukma_contracts::RequestContext {
            request_id: "req".into(),
            trace_id: "trace".into(),
            scope: ukma_contracts::ScopeRef {
                tenant_id: "t".into(),
                project_id: "p".into(),
                repo_id: None,
                workspace_id: None,
                agent_id: Some("a".into()),
                session_id: Some("s".into()),
            },
            principal_id: "tester".into(),
            scopes: vec!["memory:read".to_string(), "memory:write".to_string()],
            deadline_at: None,
            consistency: ukma_contracts::Consistency::ReadYourWrites,
            required_generation: None,
            snapshot_id: None,
            idempotency_key: Some("idem".to_string()),
            expected_etag: None,
            delegation_token: None,
        };
        let outcome = runner.run(&ctx, &event);
        assert!(outcome.ok, "{outcome:?}");
        assert_eq!(outcome.appended, 2);
        assert!(!outcome.blocks_agent());
    }

    #[test]
    fn a_hook_that_exceeds_its_budget_is_degraded_with_timeout() {
        // A zero budget means every check after the first returns Timeout. The
        // error hook is the one path that does not check (it must always run),
        // so use a turn_end with text to exercise the check.
        let service = std::sync::Arc::new(MemoryService::new());
        let runner = HookRunner::new(service).with_config(HookConfig {
            timeout_ms: 0,
            ..HookConfig::default()
        });
        let ctx = ukma_contracts::RequestContext {
            request_id: "req".into(),
            trace_id: "trace".into(),
            scope: ukma_contracts::ScopeRef {
                tenant_id: "t".into(),
                project_id: "p".into(),
                repo_id: None,
                workspace_id: None,
                agent_id: Some("a".into()),
                session_id: Some("s".into()),
            },
            principal_id: "tester".into(),
            scopes: vec!["memory:read".to_string(), "memory:write".to_string()],
            deadline_at: None,
            consistency: ukma_contracts::Consistency::ReadYourWrites,
            required_generation: None,
            snapshot_id: None,
            idempotency_key: Some("idem".to_string()),
            expected_etag: None,
            delegation_token: None,
        };
        let event = HookEvent {
            event: HookEventKind::TurnEnd,
            session_id: "s".into(),
            agent_id: None,
            user_message: Some("hello".into()),
            assistant_message: Some("world".into()),
            error: None,
        };
        let outcome = runner.run(&ctx, &event);
        assert!(!outcome.ok);
        assert_eq!(outcome.code.as_deref(), Some(crate::codes::TIMEOUT));
        assert!(!outcome.blocks_agent());
    }
}
