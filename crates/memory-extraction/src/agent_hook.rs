//! In-process agent hook (P5-T2 completion).
//!
//! `UkmaAgentHook` is the concrete `AgentHook` implementation the trait's module
//! doc comment named but that did not exist yet: it routes through
//! `MemoryService`, so an in-process agent runtime gets the same per-turn
//! recall/capture as the out-of-process `ukma hook` CLI, without spawning a
//! child process.
//!
//! Mapping (mirrors `ukma-hooks`'s `HookRunner`):
//!
//! | lifecycle point | operations |
//! |---|---|
//! | `on_turn_start` | `memory.search` (planned), top-k summaries injected |
//! | `on_turn_end` | `memory.session_append` ×2 (user, assistant) |
//! | `on_session_start` | bind the session id for subsequent capture |
//! | `on_session_end` | `memory.session_commit` (archive; no model) |
//!
//! Honest boundary (ADR-065): the hook process holds no model. It *recalls*
//! (search) and *captures* (appends turns + commits the session); it does not
//! invent memory proposals.
//!
//! **Where extraction actually happens (OP-C2, 2026-12-31)**: a caller performs
//! the extraction and submits the proposals through `memory.extract` (the
//! domain's `store_extraction` handler); nothing in the gateway calls a model.
//! The in-process pipeline this comment used to name (`ExtractionService` /
//! `SessionCommitHook`) is **unwired** — it has no production caller anywhere
//! in the workspace (`docs/UKMA_L0-L5_Optimization_Plan.md` OP-C2). Wiring it
//! needs an explicit seam at L4 plus a design note; it is not a missing line.
//!
//! Every failure degrades to `None` (or a `TurnResult` with a warning) so a
//! hook can never block or fail the agent.

use std::sync::{Arc, Mutex};

use intelligence_core::agent_hook::{AgentHook, TurnContext, TurnResult, UkmaHookConfig};
use memory_domain::domain::{AppendTurn, CommitSession, DetailLevel, MemoryQuery, SearchMemory};
use memory_domain::service::MemoryService;
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

/// A concrete in-process hook bound to one memory service.
pub struct UkmaAgentHook {
    service: Arc<MemoryService>,
    context: RequestContext,
    config: UkmaHookConfig,
    session_id: Mutex<Option<String>>,
}

impl std::fmt::Debug for UkmaAgentHook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UkmaAgentHook")
            .field("config", &self.config)
            .finish()
    }
}

impl UkmaAgentHook {
    /// Build a hook over a shared service and a base request context (tenant,
    /// project, principal and the granted scopes are fixed per agent instance;
    /// the session id is bound at session start or via [`Self::with_session`]).
    pub fn new(service: Arc<MemoryService>, context: RequestContext) -> Self {
        Self {
            service,
            context,
            config: UkmaHookConfig::default(),
            session_id: Mutex::new(None),
        }
    }

    /// Replace the hook configuration.
    pub fn with_config(mut self, config: UkmaHookConfig) -> Self {
        self.config = config;
        self
    }

    /// Pre-bind a session id so capture works even before `on_session_start`.
    pub fn with_session(self, session_id: String) -> Self {
        *ukma_types::lock::lock_recover(&self.session_id) = Some(session_id);
        self
    }

    /// The currently bound session id (if any).
    pub fn session_id(&self) -> Option<String> {
        ukma_types::lock::lock_recover(&self.session_id).clone()
    }

    fn bound(&self) -> Option<(RequestContext, String)> {
        let session = self.session_id().unwrap_or_default();
        if session.is_empty() {
            return None;
        }
        let mut context = self.context.clone();
        context.scope.session_id = Some(session.clone());
        Some((context, session))
    }

    fn recall(&self, user_message: &str) -> Option<TurnContext> {
        let query = user_message.trim();
        if query.is_empty() {
            return None;
        }
        let (context, _) = self.bound()?;
        let request = SearchMemory {
            query: MemoryQuery {
                query: query.to_string(),
                kinds: Vec::new(),
                language: None,
                after: None,
                before: None,
                min_trust: None,
                max_results: self.config.max_memories_per_turn.clamp(1, 50) as u32,
                detail: DetailLevel::Summary,
                max_tokens: 20_000,
                rerank: None,
                namespaces: Vec::new(),
                plan: true,
                tenant_wide: false,
            },
        };
        let Ok(page) = self.service.search(&context, &request) else {
            return None;
        };
        let mut memories = Vec::new();
        for view in page.items {
            let line = format!(
                "- [{}] {}",
                view.kind.as_str(),
                view.summary
                    .as_deref()
                    .or(view.abstract_line.as_deref())
                    .unwrap_or(&view.reference.id)
            );
            memories.push(line);
        }
        if memories.is_empty() {
            None
        } else {
            Some(TurnContext {
                memories,
                procedures: Vec::new(),
                instructions: Vec::new(),
            })
        }
    }
}

impl AgentHook for UkmaAgentHook {
    fn on_turn_start(&self, user_message: &str) -> Option<TurnContext> {
        self.recall(user_message)
    }

    fn on_turn_end(&self, user_message: &str, assistant_response: &str) -> Option<TurnResult> {
        let (context, session) = self.bound()?;
        let mut appended = 0usize;
        for (role, text) in [("user", user_message), ("assistant", assistant_response)] {
            if text.trim().is_empty() {
                continue;
            }
            match self.service.session_append(
                &context,
                &AppendTurn {
                    session_id: session.clone(),
                    role: (*role).to_string(),
                    text: text.to_string(),
                    index: None,
                },
            ) {
                Ok(_) => appended += 1,
                Err(error) => {
                    return Some(TurnResult {
                        new_memories: 0,
                        warnings: vec![format!("turn capture failed ({role}): {error}")],
                    })
                }
            }
        }
        if appended == 0 {
            return None;
        }
        // Honest boundary: the hook holds no model, so it records the turns but
        // extracts no memory facts here — no in-process extractor is wired
        // (OP-C2); a client submits proposals via `memory.extract`.
        Some(TurnResult {
            new_memories: 0,
            warnings: Vec::new(),
        })
    }

    fn on_session_start(&self, session_id: &str) {
        if !session_id.is_empty() {
            *ukma_types::lock::lock_recover(&self.session_id) = Some(session_id.to_string());
        }
    }

    fn on_session_end(&self, session_id: &str) {
        // The parameter wins; fall back to the bound session. A commit with no
        // turns is a no-op we swallow: a hook must never fail the agent.
        let target = if session_id.is_empty() {
            self.session_id()
        } else {
            Some(session_id.to_string())
        };
        let Some(session) = target else {
            return;
        };
        let mut context = self.context.clone();
        context.scope.session_id = Some(session.clone());
        let _ = self.service.session_commit(
            &context,
            &CommitSession {
                session_id: session,
                retain_recent_turns: None,
                extract: false,
            },
        );
    }
}

/// Build a request context for a hook (tenant, project, principal, and the
/// read + write scopes the recall and capture paths need).
pub fn hook_context(
    tenant_id: &str,
    project_id: &str,
    agent_id: &str,
    session_id: &str,
) -> RequestContext {
    RequestContext {
        request_id: "ukma-agent-hook".into(),
        trace_id: "ukma-agent-hook".into(),
        scope: ScopeRef {
            tenant_id: tenant_id.into(),
            project_id: project_id.into(),
            repo_id: None,
            workspace_id: None,
            agent_id: Some(agent_id.into()),
            session_id: Some(session_id.into()),
        },
        principal_id: "ukma-agent-hook".into(),
        scopes: vec!["memory:read".into(), "memory:write".into()],
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use memory_domain::domain::{EpisodeInput, EpisodeOutcome, EpisodeType, StoreEpisode};

    const TENANT: &str = "tenant-hook";
    const PROJECT: &str = "project-hook";
    const AGENT: &str = "agent-hook";
    const SESSION: &str = "session-hook";

    fn service() -> Arc<MemoryService> {
        Arc::new(MemoryService::new())
    }

    fn hook(service: Arc<MemoryService>) -> UkmaAgentHook {
        UkmaAgentHook::new(service, hook_context(TENANT, PROJECT, AGENT, SESSION))
            .with_session(SESSION.to_string())
    }

    /// Seed one episodic record so a recall has something to find.
    fn seed(service: &MemoryService, idem: &str, summary: &str) {
        let mut context = hook_context(TENANT, PROJECT, AGENT, SESSION);
        context.idempotency_key = Some(idem.to_string());
        service
            .store_episode(
                &context,
                &StoreEpisode {
                    input: EpisodeInput {
                        session_id: SESSION.into(),
                        agent_id: AGENT.into(),
                        agent_depth: 0,
                        episode_type: EpisodeType::ConversationTurn,
                        summary: summary.into(),
                        full_text_ref: None,
                        key_facts: Vec::new(),
                        outcome: EpisodeOutcome::Success,
                        importance_score: 0.5,
                        evidence: Vec::new(),
                        source_refs: Vec::new(),
                        language: String::new(),
                    },
                },
            )
            .expect("episode stored");
    }

    #[test]
    fn capture_appends_both_turns_to_the_session() {
        let service = service();
        let hook = hook(service.clone());
        let result = hook
            .on_turn_end("what is the deploy command?", "run `ukma sync`")
            .expect("a turn produced a result");
        assert!(result.warnings.is_empty(), "no warnings: {:#?}", result);
        let context = hook_context(TENANT, PROJECT, AGENT, SESSION);
        let view = service
            .session_get(
                &context,
                &memory_domain::domain::GetSession {
                    session_id: SESSION.into(),
                    include_turns: true,
                },
            )
            .expect("session readable");
        // Both turns were captured (the bodies are redacted by default under
        // the retention policy, so the capture signal is the turn count and
        // the roles, not the body text).
        assert_eq!(view.turn_count, 2, "both turns appended");
        assert_eq!(view.turns.len(), 2, "both turn rows returned");
        assert!(
            view.turns.iter().any(|turn| turn.role == "user"),
            "a user turn was recorded"
        );
        assert!(
            view.turns.iter().any(|turn| turn.role == "assistant"),
            "an assistant turn was recorded"
        );
    }

    #[test]
    fn a_turn_with_no_session_degrades_to_none() {
        let hook = UkmaAgentHook::new(service(), hook_context(TENANT, PROJECT, AGENT, "unset"));
        assert!(hook.on_turn_end("hello", "world").is_none());
    }

    #[test]
    fn an_empty_turn_is_not_recorded() {
        let hook = hook(service());
        assert!(hook.on_turn_end("   ", "").is_none());
    }

    #[test]
    fn recall_with_no_memory_returns_none() {
        let hook = hook(service());
        assert!(hook.on_turn_start("anything?").is_none());
    }

    #[test]
    fn recall_finds_a_seeded_episode() {
        let service = service();
        seed(&service, "idem-recall", "the deploy command is `ukma sync`");
        let hook = hook(service);
        let context = hook
            .on_turn_start("what is the deploy command?")
            .expect("a recall");
        assert!(!context.memories.is_empty(), "memories injected");
        let joined = context.memories.join("\n");
        assert!(
            joined.contains("ukma sync"),
            "the seeded fact is in: {joined}"
        );
    }

    #[test]
    fn session_start_binds_the_session_for_capture() {
        let hook = UkmaAgentHook::new(service(), hook_context(TENANT, PROJECT, AGENT, "before"));
        hook.on_session_start(SESSION);
        assert_eq!(hook.session_id().as_deref(), Some(SESSION));
        let result = hook.on_turn_end("bound", "ok").expect("captured");
        assert!(result.warnings.is_empty());
    }

    /// OP-C2: `on_session_end` commits the session and **extracts nothing**.
    ///
    /// The hook holds no model (ADR-065) and the in-process extraction pipeline
    /// (`ExtractionService` / `SessionCommitHook`) has no production caller, so
    /// the commit is an archive operation only. Pinned so that a future wiring
    /// of that pipeline has to come with its own test and a design note
    /// (`docs/UKMA_L0-L5_Optimization_Plan.md` OP-C2), rather than quietly
    /// turning this hook into an LLM caller.
    #[test]
    fn on_session_end_commits_the_session_and_extracts_nothing() {
        let service = service();
        let hook = hook(service.clone());
        hook.on_turn_end("what is the deploy command?", "run `ukma sync`")
            .expect("turn captured");
        let context = hook_context(TENANT, PROJECT, AGENT, SESSION);
        let before = service
            .memory_stats(&context, &memory_domain::domain::GetMemoryStats)
            .expect("stats before");

        hook.on_session_end(SESSION);

        let view = service
            .session_get(
                &context,
                &memory_domain::domain::GetSession {
                    session_id: SESSION.into(),
                    include_turns: false,
                },
            )
            .expect("session readable");
        assert!(
            view.archived_through.is_some() && !view.archives.is_empty(),
            "the commit archives the turns (the session state itself stays active): {view:?}"
        );
        let after = service
            .memory_stats(&context, &memory_domain::domain::GetMemoryStats)
            .expect("stats after");
        assert_eq!(
            after.total, before.total,
            "no memory record is invented by the hook (no extractor is wired)"
        );
        assert_eq!(
            after.by_kind.len(),
            before.by_kind.len(),
            "the kind breakdown does not grow"
        );
        // The commit is also idempotent from the hook's point of view: a second
        // end-of-session call must not fail the agent (its result is swallowed).
        hook.on_session_end(SESSION);
        assert_eq!(hook.session_id().as_deref(), Some(SESSION));
    }
}
