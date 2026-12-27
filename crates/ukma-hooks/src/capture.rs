//! MCP fallback capture (S11-S02, ADR-091).
//!
//! Every runtime except Claude Code has no native lifecycle callback, so it is
//! driven through the MCP tools: the agent appends its own messages, and this
//! state machine decides when a turn ends. The rules are deterministic (no
//! wall clock, no randomness):
//!
//! - a `user` event ends the open turn and opens a new one; while idle it
//!   opens a turn. A `tool` event does the same only while idle — the first
//!   user/tool message after idle is the turn opener, while a tool result
//!   inside an open turn is assistant-side content;
//! - `assistant` events extend the assistant side of the open turn (an
//!   assistant message before any opener is a preamble, not a turn);
//! - `flush()` is the idle boundary: it appends the open turn;
//! - `commit_session()` flushes, then runs `memory.session_commit` (a durable
//!   extraction request), and — when an extractor is wired — runs it over the
//!   session's turns and stores the proposals.
//!
//! No turn is dropped: every opener event opens a turn, and every open turn is
//! appended at the next boundary (a new opener, `flush()`, or
//! `commit_session()`). Events that arrive before the session is pinned fail
//! with `UNPINNED` instead of being written to the wrong session.

use std::sync::Arc;

use memory_domain::domain::{
    AppendTurn, CommitSession, ExtractionProposal, ExtractionReceipt, GetSession, MemoryError,
    StoreExtraction,
};
use memory_domain::service::MemoryService;
use memory_extraction::{ExtractionOutcome, ExtractionService, TurnInput};
use ukma_contracts::RequestContext;

/// The side of the transcript an event belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TranscriptRole {
    /// A user message (always a turn opener).
    User,
    /// An assistant message (assistant-side content).
    Assistant,
    /// A tool result: a turn opener while idle, assistant-side content inside
    /// an open turn.
    Tool,
}

/// One message from an agent transcript.
#[derive(Debug, Clone, PartialEq)]
pub struct TranscriptEvent {
    /// Which side of the turn the event is on.
    pub role: TranscriptRole,
    /// The message body.
    pub text: String,
}

impl TranscriptEvent {
    /// A user message.
    pub fn user(text: impl Into<String>) -> Self {
        Self {
            role: TranscriptRole::User,
            text: text.into(),
        }
    }

    /// An assistant message.
    pub fn assistant(text: impl Into<String>) -> Self {
        Self {
            role: TranscriptRole::Assistant,
            text: text.into(),
        }
    }

    /// A tool result.
    pub fn tool(text: impl Into<String>) -> Self {
        Self {
            role: TranscriptRole::Tool,
            text: text.into(),
        }
    }
}

/// Why a capture operation could not proceed.
#[derive(Debug, Clone, PartialEq)]
pub struct CaptureError {
    /// A registered error code (domain codes pass through unchanged).
    pub code: &'static str,
    /// A human reason; it never includes an API key or other secret.
    pub reason: String,
}

impl CaptureError {
    /// The capture has no pinned session.
    fn unpinned() -> Self {
        Self {
            code: "UNPINNED",
            reason: "the session is not pinned; pin before feeding events".to_string(),
        }
    }

    /// A pin was requested for a different session than the pinned one.
    fn pin_conflict() -> Self {
        Self {
            code: "SESSION_PINNED",
            reason: "the capture is pinned to a different session".to_string(),
        }
    }

    /// A domain failure, with its registered code preserved.
    fn from_domain(error: MemoryError) -> Self {
        Self {
            code: error.code(),
            reason: error.to_string(),
        }
    }
}

impl std::fmt::Display for CaptureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.reason)
    }
}

impl std::error::Error for CaptureError {}

/// How a capture session ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaptureConfig {
    /// Whether `commit_session` records a durable extraction request (and runs
    /// the wired extractor).
    pub extract_on_session_end: bool,
}

impl Default for CaptureConfig {
    fn default() -> Self {
        Self {
            extract_on_session_end: true,
        }
    }
}

/// What happened to the extraction on commit.
#[derive(Debug, Clone, PartialEq)]
pub enum ExtractionState {
    /// `extract` was off; no request was recorded.
    NotRequested,
    /// The request was recorded, but no model is wired; nothing is invented.
    Requested,
    /// The model produced `proposals`, stored as inert proposals (a review
    /// promotes them).
    Stored {
        /// Proposals stored.
        proposals: u32,
        /// The model that produced them.
        model_id: String,
    },
    /// The model or the store failed; the code is a registered code.
    Failed {
        /// A registered error code.
        code: &'static str,
        /// A human reason.
        reason: String,
    },
}

/// What `commit_session` did.
#[derive(Debug, Clone, PartialEq)]
pub struct CommitOutcome {
    /// The archive position the commit archived through.
    pub archived_through: Option<u32>,
    /// The durable extraction request id, when one was recorded.
    pub job_id: Option<String>,
    /// The extraction that stored proposals, when one was stored.
    pub extraction_id: Option<String>,
    /// What happened to the extraction.
    pub extraction: ExtractionState,
}

/// The buffer of one open turn.
struct TurnBuffer {
    /// The opener (user or, while idle, a tool result).
    user: String,
    /// Assistant-side pieces, in order.
    assistant: Vec<String>,
}

/// The deterministic turn-boundary state machine for runtimes without a
/// native lifecycle callback.
pub struct McpFallbackCapture {
    /// The memory service every append, read and commit goes through.
    service: Arc<MemoryService>,
    /// The extractor `commit_session` runs, when one is wired.
    extractor: Option<Arc<ExtractionService>>,
    /// The active configuration.
    config: CaptureConfig,
    /// The session every captured turn is appended to.
    pinned: Option<String>,
    /// The turn that has an opener but has not hit a boundary yet.
    open: Option<TurnBuffer>,
    /// The appended turns, as (opener, assistant side) pairs, in order.
    /// ADR-064: the store redacts bodies under the default retention, so
    /// the capture's own memory is the extraction source.
    ledger: Vec<(String, String)>,
    /// Turns appended (a turn with no text is not a turn).
    turns_appended: u32,
    /// Messages appended.
    messages_appended: u32,
}

impl McpFallbackCapture {
    /// Build a capture around one memory service.
    pub fn new(service: Arc<MemoryService>) -> Self {
        Self {
            service,
            extractor: None,
            config: CaptureConfig::default(),
            pinned: None,
            open: None,
            ledger: Vec::new(),
            turns_appended: 0,
            messages_appended: 0,
        }
    }

    /// Attach the extractor `commit_session` runs (the S11-S01 wiring).
    pub fn with_extractor(mut self, extractor: Arc<ExtractionService>) -> Self {
        self.extractor = Some(extractor);
        self
    }

    /// Replace the configuration.
    pub fn with_config(mut self, config: CaptureConfig) -> Self {
        self.config = config;
        self
    }

    /// The active configuration.
    pub fn config(&self) -> &CaptureConfig {
        &self.config
    }

    /// Whether the session is pinned.
    pub fn is_pinned(&self) -> bool {
        self.pinned.is_some()
    }

    /// The pinned session id, when pinned.
    pub fn pinned_session(&self) -> Option<&str> {
        self.pinned.as_deref()
    }

    /// Pin the capture to one session. Idempotent for the same id; a
    /// different id is a conflict, because a capture never writes to two
    /// sessions.
    pub fn pin(&mut self, session_id: &str) -> Result<(), CaptureError> {
        match self.pinned.as_deref() {
            None => {
                self.pinned = Some(session_id.to_string());
                Ok(())
            }
            Some(pinned) if pinned == session_id => Ok(()),
            Some(_) => Err(CaptureError::pin_conflict()),
        }
    }

    /// Whether a turn is open (it is appended at the next boundary).
    pub fn has_open_turn(&self) -> bool {
        self.open.is_some()
    }

    /// Turns appended so far.
    pub fn turns_appended(&self) -> u32 {
        self.turns_appended
    }

    /// Messages appended so far.
    pub fn messages_appended(&self) -> u32 {
        self.messages_appended
    }

    /// Feed one transcript event; applies the deterministic boundary rules.
    pub fn feed(
        &mut self,
        ctx: &RequestContext,
        event: &TranscriptEvent,
    ) -> Result<(), CaptureError> {
        let session = self.pinned.clone().ok_or_else(CaptureError::unpinned)?;
        match event.role {
            TranscriptRole::User => {
                // A user message always ends the open turn (the boundary) and
                // opens the next one. `append_turn` takes the buffer itself.
                if self.open.is_some() {
                    self.append_turn(ctx, &session)?;
                }
                self.open = Some(TurnBuffer {
                    user: event.text.clone(),
                    assistant: Vec::new(),
                });
            }
            TranscriptRole::Assistant => {
                // Assistant-side content of the open turn. A message before any
                // opener is a preamble, not a turn: a turn needs an opener, so
                // nothing is dropped.
                if let Some(open) = self.open.as_mut() {
                    if !event.text.trim().is_empty() {
                        open.assistant.push(event.text.clone());
                    }
                }
            }
            TranscriptRole::Tool => {
                if let Some(open) = self.open.as_mut() {
                    // A tool result inside an open turn is assistant-side
                    // content.
                    if !event.text.trim().is_empty() {
                        open.assistant.push(event.text.clone());
                    }
                } else {
                    // The first tool message after idle is a turn opener.
                    self.open = Some(TurnBuffer {
                        user: event.text.clone(),
                        assistant: Vec::new(),
                    });
                }
            }
        }
        Ok(())
    }

    /// The idle boundary: append the open turn, if any.
    pub fn flush(&mut self, ctx: &RequestContext) -> Result<(), CaptureError> {
        let Some(session) = self.pinned.clone() else {
            // No pin means no session was ever captured into; an open
            // buffer with no session to hold it is a configuration error.
            if self.open.is_some() {
                return Err(CaptureError::unpinned());
            }
            return Ok(());
        };
        if self.open.is_some() {
            self.append_turn(ctx, &session)?;
        }
        Ok(())
    }

    /// Flush, then `memory.session_commit`; runs the wired extractor over
    /// the capture's turn ledger and stores the proposals.
    pub fn commit_session(&mut self, ctx: &RequestContext) -> Result<CommitOutcome, CaptureError> {
        let session = self
            .pinned
            .as_ref()
            .ok_or_else(CaptureError::unpinned)?
            .clone();
        self.flush(ctx)?;
        // ADR-064: the store redacts turn bodies under the default
        // retention, so the extraction source is the capture's own ledger,
        // not the store's view. A session that was never appended into
        // does not exist in the store yet: committing it would invent an
        // archive event for nothing, so the commit is skipped and the
        // honest outcome is a recorded request with no turns (or nothing,
        // when extraction was not requested).
        let inputs: Vec<TurnInput> = self
            .ledger
            .iter()
            .enumerate()
            .filter(|(_, (user, assistant))| {
                !user.trim().is_empty() || !assistant.trim().is_empty()
            })
            .map(|(index, (user, assistant))| TurnInput {
                index: index as u32,
                user_message: user.clone(),
                assistant_message: assistant.clone(),
            })
            .collect();
        let view = self.service.session_get(
            ctx,
            &GetSession {
                session_id: session.clone(),
                include_turns: false,
            },
        );
        let (job_id, archived_through) = match view {
            Err(error) if error.code() == "NOT_FOUND" => (None, None),
            Err(error) => return Err(CaptureError::from_domain(error)),
            Ok(_) => {
                let committed = self
                    .service
                    .session_commit(
                        ctx,
                        &CommitSession {
                            session_id: session.clone(),
                            retain_recent_turns: None,
                            extract: self.config.extract_on_session_end,
                        },
                    )
                    .map_err(CaptureError::from_domain)?;
                (committed.job_id, committed.archived_through)
            }
        };
        if !self.config.extract_on_session_end {
            // No request was recorded; the commit outcome is honest about
            // it.
            return Ok(CommitOutcome {
                archived_through,
                job_id,
                extraction_id: None,
                extraction: ExtractionState::NotRequested,
            });
        }
        let Some(extractor) = self.extractor.as_ref().map(Arc::clone) else {
            // Unwired: the durable request is recorded (when there is
            // anything to record), nothing is invented (the fail-closed
            // honesty of ADR-065).
            return Ok(CommitOutcome {
                archived_through,
                job_id,
                extraction_id: None,
                extraction: ExtractionState::Requested,
            });
        };
        if inputs.is_empty() {
            // No turns to extract; the request is recorded, and saying
            // "nothing was there" is honest, not an Empty failure.
            return Ok(CommitOutcome {
                archived_through,
                job_id,
                extraction_id: None,
                extraction: ExtractionState::Requested,
            });
        }
        let (extraction_id, extraction) = match extractor.extract(&inputs) {
            Ok(outcome) => {
                let receipt = self.store(ctx, &session, &outcome)?;
                (
                    Some(receipt.extraction_id.clone()),
                    ExtractionState::Stored {
                        proposals: receipt.proposal_ids.len() as u32,
                        model_id: outcome.model_id,
                    },
                )
            }
            Err(failure) => (
                None,
                ExtractionState::Failed {
                    code: failure.code(),
                    reason: failure.to_string(),
                },
            ),
        };
        Ok(CommitOutcome {
            archived_through,
            job_id,
            extraction_id,
            extraction,
        })
    }

    /// Append one buffered turn in transcript order (user, then assistant).
    fn append_turn(&mut self, ctx: &RequestContext, session: &str) -> Result<(), CaptureError> {
        let Some(buffer) = self.open.take() else {
            return Ok(());
        };
        let user = buffer.user.trim().to_string();
        let assistant = buffer.assistant.join("\n");
        // An empty turn is not a turn: a turn with no text on either side
        // appends nothing.
        if user.is_empty() && assistant.is_empty() {
            return Ok(());
        }
        if !user.is_empty() {
            self.service
                .session_append(
                    ctx,
                    &AppendTurn {
                        session_id: session.to_string(),
                        role: "user".to_string(),
                        text: user.clone(),
                        index: None,
                    },
                )
                .map_err(CaptureError::from_domain)?;
            self.messages_appended += 1;
        }
        // The assistant side is always appended, even when empty: a turn
        // is (opener, assistant side), and an empty assistant side is a
        // real state (the session ended before assistant content
        // arrived), not noise to drop.
        self.service
            .session_append(
                ctx,
                &AppendTurn {
                    session_id: session.to_string(),
                    role: "assistant".to_string(),
                    text: assistant.clone(),
                    index: None,
                },
            )
            .map_err(CaptureError::from_domain)?;
        self.messages_appended += 1;
        self.turns_appended += 1;
        self.ledger.push((user, assistant));
        Ok(())
    }

    /// Store an extraction pass as inert proposals (`memory.extract`):
    /// recording never edits memory; a review promotes them.
    fn store(
        &self,
        ctx: &RequestContext,
        session: &str,
        outcome: &ExtractionOutcome,
    ) -> Result<ExtractionReceipt, CaptureError> {
        let proposals: Vec<ExtractionProposal> = outcome
            .proposals
            .iter()
            .map(|proposal| {
                let mut payload = serde_json::Map::new();
                match proposal.payload.as_object() {
                    Some(object) => {
                        for (key, value) in object {
                            payload.insert(key.clone(), value.clone());
                        }
                    }
                    None => {
                        payload.insert("content".to_string(), proposal.payload.clone());
                    }
                }
                ExtractionProposal {
                    kind: proposal.kind.as_str().to_string(),
                    key: proposal.key.clone(),
                    payload,
                    confidence: proposal.confidence,
                    // The hook capture path has no translation producer;
                    // proposals stay single-language until one is added.
                    translation: None,
                }
            })
            .collect();
        self.service
            .store_extraction(
                ctx,
                &StoreExtraction {
                    source: "session".to_string(),
                    session_id: Some(session.to_string()),
                    proposals,
                },
            )
            .map_err(CaptureError::from_domain)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use memory_domain::service::MemoryService;
    use ukma_contracts::{Consistency, ScopeRef};

    fn ctx() -> RequestContext {
        RequestContext {
            request_id: "req-capture".into(),
            trace_id: "trace-capture".into(),
            scope: ScopeRef {
                tenant_id: "tenant-capture".into(),
                project_id: "project-capture".into(),
                repo_id: None,
                workspace_id: None,
                agent_id: Some("agent-capture".into()),
                session_id: None,
            },
            principal_id: "tester".into(),
            scopes: vec![
                "memory:read".into(),
                "memory:write".into(),
                "memory:session_manage".into(),
            ],
            deadline_at: None,
            consistency: Consistency::ReadYourWrites,
            required_generation: None,
            snapshot_id: None,
            idempotency_key: Some("idem-capture".into()),
            expected_etag: None,
            delegation_token: None,
        }
    }

    #[test]
    fn events_before_a_pin_are_rejected_not_miswritten() {
        let mut capture = McpFallbackCapture::new(Arc::new(MemoryService::new()));
        let ctx = ctx();
        let error = capture
            .feed(&ctx, &TranscriptEvent::user("before the pin"))
            .expect_err("unpinned");
        assert_eq!(error.code, "UNPINNED");
        assert_eq!(capture.messages_appended(), 0);
    }

    #[test]
    fn a_pin_is_idempotent_for_the_same_id_and_conflicting_for_another() {
        let mut capture = McpFallbackCapture::new(Arc::new(MemoryService::new()));
        capture.pin("s-1").expect("first pin");
        capture.pin("s-1").expect("same pin");
        let error = capture.pin("s-2").expect_err("conflict");
        assert_eq!(error.code, "SESSION_PINNED");
    }

    #[test]
    fn a_user_message_ends_the_open_turn_and_opens_the_next() {
        let mut capture = McpFallbackCapture::new(Arc::new(MemoryService::new()));
        let ctx = ctx();
        capture.pin("s-1").expect("pin");
        capture
            .feed(&ctx, &TranscriptEvent::user("q1"))
            .expect("t1");
        capture
            .feed(&ctx, &TranscriptEvent::assistant("a1"))
            .expect("t1 assistant");
        assert!(capture.has_open_turn());
        capture
            .feed(&ctx, &TranscriptEvent::user("q2"))
            .expect("boundary");
        // The boundary appended turn 1.
        assert_eq!(capture.turns_appended(), 1);
        assert_eq!(capture.messages_appended(), 2);
        capture.flush(&ctx).expect("flush");
        assert_eq!(capture.turns_appended(), 2);
        assert_eq!(capture.messages_appended(), 4);
    }

    #[test]
    fn a_tool_message_opens_a_turn_only_while_idle_and_is_content_inside() {
        let mut capture = McpFallbackCapture::new(Arc::new(MemoryService::new()));
        let ctx = ctx();
        capture.pin("s-1").expect("pin");
        // While idle, a tool result is the opener.
        capture
            .feed(&ctx, &TranscriptEvent::tool("tool said so"))
            .expect("tool opener");
        assert!(capture.has_open_turn());
        // Inside the open turn, a tool result is assistant-side content.
        capture
            .feed(&ctx, &TranscriptEvent::tool("more tool output"))
            .expect("tool content");
        assert_eq!(capture.turns_appended(), 0, "no boundary yet");
        capture.flush(&ctx).expect("flush");
        assert_eq!(capture.turns_appended(), 1);
        assert_eq!(capture.messages_appended(), 2, "opener + assistant side");
    }

    #[test]
    fn an_assistant_message_before_any_opener_is_a_preamble_not_a_turn() {
        let mut capture = McpFallbackCapture::new(Arc::new(MemoryService::new()));
        let ctx = ctx();
        capture.pin("s-1").expect("pin");
        capture
            .feed(&ctx, &TranscriptEvent::assistant("preamble"))
            .expect("preamble");
        assert!(!capture.has_open_turn());
        capture.flush(&ctx).expect("flush");
        assert_eq!(capture.turns_appended(), 0);
        assert_eq!(capture.messages_appended(), 0);
    }

    #[test]
    fn an_unpinned_commit_fails_closed() {
        let mut capture = McpFallbackCapture::new(Arc::new(MemoryService::new()));
        let ctx = ctx();
        let error = capture.commit_session(&ctx).expect_err("unpinned");
        assert_eq!(error.code, "UNPINNED");
    }

    #[test]
    fn a_commit_without_an_extractor_records_the_request_and_invents_nothing() {
        let mut capture = McpFallbackCapture::new(Arc::new(MemoryService::new()));
        let ctx = ctx();
        capture.pin("s-1").expect("pin");
        capture
            .feed(&ctx, &TranscriptEvent::user("q"))
            .expect("turn");
        capture
            .feed(&ctx, &TranscriptEvent::assistant("a"))
            .expect("turn assistant");
        let outcome = capture.commit_session(&ctx).expect("commit");
        assert!(outcome.job_id.is_some(), "a durable request is recorded");
        assert!(
            matches!(outcome.extraction, ExtractionState::Requested),
            "unwired => Requested, not a fabricated proposal"
        );
    }

    #[test]
    fn an_unwired_commit_of_an_empty_session_is_honest_requested() {
        let mut capture = McpFallbackCapture::new(Arc::new(MemoryService::new()));
        let ctx = ctx();
        capture.pin("s-empty").expect("pin");
        let outcome = capture.commit_session(&ctx).expect("commit");
        assert!(
            matches!(outcome.extraction, ExtractionState::Requested),
            "no turns => Requested (nothing was there), not a failure"
        );
    }
}
