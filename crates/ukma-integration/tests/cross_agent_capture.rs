//! S11-S02 (ADR-091) — cross-agent capture: the hook matrix, the MCP
//! fallback capture, the installer's hook wiring, and two end-to-end chains.
//!
//! Gate G-102: `cargo test -p ukma-integration --test cross_agent_capture`
//!
//! 1. the hook matrix covers every known runtime: 1 native, 20 mcp_fallback,
//!    1 manual;
//! 2. the fallback capture never drops a turn (deterministic boundaries);
//! 3. `ukma install` writes managed hooks (idempotent, preserving user
//!    hooks) and `ukma uninstall` removes only the installer's own;
//! 4. the native (Claude Code) chain: hook `turn_end` with a supplied
//!    proposal -> review promotes it -> `session_end` records a durable
//!    extraction job -> search finds the record;
//! 5. the mcp_fallback chain, four runtimes: capture + wired extractor ->
//!    `commit_session` (durable job + stored proposals) -> review promotes
//!    -> search finds the record.

use std::sync::Arc;

use intelligence_core::llm_provider::{
    ChatMessage, ChatResponse, LlmError, LlmProvider, LlmResult, ToolDefinition,
};
use memory_domain::domain::{
    DetailLevel, ExtractionDiffRequest, ExtractionReviewDecision, GetSession, MemoryQuery,
    ReviewExtraction, SearchMemory,
};
use memory_domain::service::MemoryService;
use memory_extraction::{ExtractionConfig, ExtractionService};
use ukma_cli::setup::agents::{self, CaptureMode};
use ukma_cli::setup::install::{self, InstallRequest, UninstallRequest};
use ukma_cli::setup::SetupContext;
use ukma_hooks::capture::{CommitOutcome, ExtractionState, McpFallbackCapture, TranscriptEvent};
use ukma_hooks::protocol::{HookEvent, HookEventKind};
use ukma_hooks::runner::{HookRunner, SuppliedProposal};
use ukma_integration::ctx;

/// A scripted model: routes by a substring of the system prompt.
struct ScriptedLlm {
    extraction: String,
}

impl LlmProvider for ScriptedLlm {
    fn chat(
        &self,
        messages: &[ChatMessage],
        _tools: &[ToolDefinition],
        _max_tokens: Option<u32>,
        _temperature: Option<f32>,
    ) -> LlmResult<ChatResponse> {
        let system = messages
            .iter()
            .find(|message| message.role == "system")
            .map(|message| message.content.clone())
            .unwrap_or_default();
        if system.contains("memory extraction engine") {
            return Ok(ChatResponse {
                content: self.extraction.clone(),
                tool_calls: Vec::new(),
                prompt_tokens: Some(0),
                completion_tokens: Some(0),
            });
        }
        Err(LlmError::InvalidRequest {
            field: "routing".to_string(),
            reason: "no scripted route for the system prompt".to_string(),
        })
    }
    fn available(&self) -> bool {
        true
    }
    fn id(&self) -> &str {
        "scripted"
    }
}

/// The scripted extraction reply: one semantic proposal.
fn extraction_reply() -> String {
    r#"[{"kind":"semantic","confidence":0.9,"payload":{"subject":"build uses sqlite","content":"the build uses sqlite for storage"}}]"#
        .to_string()
}

/// 1. The capability matrix: one native, twenty fallbacks, one manual.
#[test]
fn the_hook_matrix_covers_every_known_runtime() {
    let matrix = agents::hook_matrix();
    assert_eq!(matrix.len(), 22, "every known runtime is probed");
    assert_eq!(
        matrix
            .iter()
            .filter(|probe| probe.capture_mode == CaptureMode::Native)
            .count(),
        1,
        "exactly one runtime has a native lifecycle hook"
    );
    assert_eq!(
        matrix
            .iter()
            .filter(|probe| probe.capture_mode == CaptureMode::McpFallback)
            .count(),
        21,
        "every other installable runtime is an mcp fallback"
    );
    assert_eq!(
        matrix
            .iter()
            .filter(|probe| probe.capture_mode == CaptureMode::Manual)
            .count(),
        0,
        "no runtime is manual anymore"
    );
    let native = matrix
        .iter()
        .find(|probe| probe.capture_mode == CaptureMode::Native)
        .expect("a native row");
    assert_eq!(native.id, "claude-code");
    assert!(native.hooks_supported);
    // JetBrains moved from Manual to an MCP fallback, so it is now installable.
    let jetbrains = matrix
        .iter()
        .find(|probe| probe.id == "jetbrains")
        .expect("a jetbrains row");
    assert_eq!(jetbrains.capture_mode, CaptureMode::McpFallback);
    // The four e2e fallback runtimes are installable fallback rows.
    for id in ["copilot-cli", "codex", "gemini-cli", "opencode"] {
        let probe = matrix
            .iter()
            .find(|probe| probe.id == id)
            .expect("a matrix row");
        assert_eq!(
            probe.capture_mode,
            CaptureMode::McpFallback,
            "{id} is an mcp fallback"
        );
    }
    // All 22 targets are installable; none are manual.
    assert_eq!(
        agents::AGENTS
            .iter()
            .filter(|agent| agent.is_supported())
            .count(),
        22
    );
}

/// 2. No turn is dropped: tool openers, preamble, empty text, and a pin
///    conflict are all handled without losing a message.
#[test]
fn the_fallback_capture_never_drops_a_turn() {
    let service = Arc::new(MemoryService::new());
    let mut capture = McpFallbackCapture::new(Arc::clone(&service));
    let ctx = ctx();
    capture.pin("s-e2e").expect("pin");
    // A tool result while idle opens the turn; assistant content extends it;
    // a user message is the boundary that appends turn 1 and opens turn 2.
    capture
        .feed(&ctx, &TranscriptEvent::tool("ls: a, b"))
        .expect("opener");
    capture
        .feed(&ctx, &TranscriptEvent::assistant("two files"))
        .expect("assistant content");
    capture
        .feed(&ctx, &TranscriptEvent::user("which database?"))
        .expect("boundary");
    assert_eq!(capture.turns_appended(), 1);
    capture
        .feed(&ctx, &TranscriptEvent::assistant("sqlite"))
        .expect("turn 2 assistant");
    capture.flush(&ctx).expect("flush");
    assert_eq!(capture.turns_appended(), 2);
    assert_eq!(capture.messages_appended(), 4);
    let view = service
        .session_get(
            &ctx,
            &GetSession {
                session_id: "s-e2e".to_string(),
                include_turns: true,
            },
        )
        .expect("session view");
    assert_eq!(view.turns.len(), 4, "no turn is dropped");
    assert_eq!(view.turns[0].role, "user");
    // ADR-064: raw bodies are opt-in; under the default retention the
    // store withholds the bodies, so the capture's ledger is the
    // extraction source (asserted by the e2e tests below).
    assert!(view.turns[0].redacted, "the default policy redacts bodies");
    assert!(view.turns[0].text.is_none());
    assert_eq!(view.turns[1].role, "assistant");
    assert_eq!(view.turns[2].role, "user");
    assert_eq!(view.turns[3].role, "assistant");

    // An empty turn is not a turn: an empty opener appends nothing.
    let mut empty = McpFallbackCapture::new(Arc::clone(&service));
    empty.pin("s-empty").expect("pin");
    empty
        .feed(&ctx, &TranscriptEvent::user("   "))
        .expect("empty opener");
    empty
        .feed(&ctx, &TranscriptEvent::assistant(""))
        .expect("empty assistant");
    empty.flush(&ctx).expect("flush");
    assert_eq!(empty.turns_appended(), 0, "an empty turn is not a turn");

    // An unpinned capture rejects instead of miswriting; a conflicting pin is
    // refused, so a capture never writes to two sessions.
    let mut unpinned = McpFallbackCapture::new(Arc::clone(&service));
    let error = unpinned
        .feed(&ctx, &TranscriptEvent::user("before the pin"))
        .expect_err("unpinned feed fails");
    assert_eq!(error.code, "UNPINNED");
    let mut conflict = McpFallbackCapture::new(Arc::clone(&service));
    conflict.pin("s-1").expect("first pin");
    let error = conflict.pin("s-2").expect_err("conflicting pin fails");
    assert_eq!(error.code, "SESSION_PINNED");
}

/// A scratch filesystem context for the installer tests.
struct Scratch {
    root: std::path::PathBuf,
    context: SetupContext,
}

impl Scratch {
    fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!("ukma-s02-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let home = root.join("home");
        let project = root.join("project");
        let bin = root.join("bin");
        std::fs::create_dir_all(&home).expect("home");
        std::fs::create_dir_all(&project).expect("project");
        std::fs::create_dir_all(&bin).expect("bin");
        Self {
            context: SetupContext {
                home,
                cwd: project,
                binary: bin.join(SetupContext::binary_name()),
            },
            root,
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// 3. `ukma install` writes the managed hook entries (idempotent, preserving
///    user hooks) and `ukma uninstall` removes only the installer's own.
#[test]
fn install_writes_managed_hooks_and_uninstall_removes_only_theirs() {
    let scratch = Scratch::new("installer");
    let ctx = &scratch.context;
    let request = InstallRequest {
        targets: vec!["claude-code".to_string(), "codex".to_string()],
        ..InstallRequest::default()
    };
    let report = install::install(ctx, &request).expect("install");
    // The report shows the capture column for every agent.
    let claude = report
        .actions
        .iter()
        .find(|action| action.id == "claude-code")
        .expect("a row");
    assert_eq!(claude.capture, Some(CaptureMode::Native));
    let codex = report
        .actions
        .iter()
        .find(|action| action.id == "codex")
        .expect("a row");
    assert_eq!(codex.capture, Some(CaptureMode::McpFallback));
    // The MCP wiring landed.
    let claude_config = ctx.home.join(".claude.json");
    assert!(
        claude_config.exists(),
        "the claude-code configuration was written"
    );
    let codex_config = ctx.home.join(".codex").join("config.toml");
    assert!(codex_config.exists(), "the codex configuration was written");
    // A user hook was present before the install? Seed one and re-run: the
    // install must keep it and change nothing.
    let hooks_path = ctx.home.join(".claude").join("settings.json");
    let user_hook = serde_json::json!({
        "hooks": {
            "Stop": [
                { "hooks": [ { "type": "command", "command": "user-stop-hook", "timeout": 100 } ] }
            ]
        }
    });
    // The managed block was already merged; the user hook goes on top.
    let mut settings = serde_json::from_str::<serde_json::Value>(
        &std::fs::read_to_string(&hooks_path).expect("the hook file was written"),
    )
    .expect("valid json");
    settings["hooks"]["Stop"]
        .as_array_mut()
        .expect("the stop event")
        .push(user_hook["hooks"]["Stop"][0].clone());
    std::fs::write(
        &hooks_path,
        serde_json::to_string_pretty(&settings).expect("serialize"),
    )
    .expect("write the user hook");
    let before = std::fs::read(&hooks_path).expect("read before re-run");
    let rereport = install::install(ctx, &request).expect("re-install");
    let after = std::fs::read(&hooks_path).expect("read after re-run");
    assert_eq!(
        before, after,
        "re-running the install changes nothing (merge-only, idempotent)"
    );
    assert!(
        rereport
            .actions
            .iter()
            .all(|action| action.action == install::Action::Unchanged),
        "re-running the install is a no-op: {}",
        rereport.text()
    );
    // The uninstall removes the installer's own wiring only.
    let uninstall = UninstallRequest {
        targets: vec!["claude-code".to_string(), "codex".to_string()],
        yes: true,
        ..UninstallRequest::default()
    };
    let report = install::uninstall(ctx, &uninstall).expect("uninstall");
    assert!(
        report
            .actions
            .iter()
            .all(|action| action.action == install::Action::Removed),
        "the uninstall removed the wiring: {}",
        report.text()
    );
    let settings = serde_json::from_str::<serde_json::Value>(
        &std::fs::read_to_string(&hooks_path).expect("the hook file remains"),
    )
    .expect("valid json");
    let stop = settings["hooks"]["Stop"]
        .as_array()
        .expect("the stop event remains");
    assert_eq!(stop.len(), 1, "the user hook survived the uninstall");
    assert_eq!(stop[0]["hooks"][0]["command"], "user-stop-hook");
    assert!(
        !std::fs::read_to_string(&claude_config)
            .unwrap_or_default()
            .contains("\"ukma\""),
        "the claude-code entry was removed"
    );
    // Re-running the uninstall is a no-op.
    let again = install::uninstall(ctx, &uninstall).expect("re-uninstall");
    assert!(
        again
            .actions
            .iter()
            .all(|action| action.action == install::Action::Unchanged),
        "the re-uninstall is a no-op: {}",
        again.text()
    );
}

/// 4. The native chain: a hook `turn_end` with a supplied proposal, a review
///    that promotes it, a `session_end` that records a durable extraction
///    job, and a search that finds the record.
#[test]
fn the_native_hook_chain_end_to_end() {
    let service = Arc::new(MemoryService::new());
    let runner = HookRunner::new(Arc::clone(&service));
    let ctx = ctx();
    let session = "s-native";
    let turn_end = HookEvent {
        event: HookEventKind::TurnEnd,
        session_id: session.to_string(),
        agent_id: Some("claude-code".to_string()),
        user_message: Some("which database does the build use?".to_string()),
        assistant_message: Some("the build uses sqlite for storage".to_string()),
        error: None,
    };
    let proposal = SuppliedProposal {
        key: "build-db".to_string(),
        kind: "semantic".to_string(),
        confidence: 0.9,
        payload: serde_json::json!({
            "subject": "build uses sqlite",
            "content": "the build uses sqlite for storage"
        })
        .as_object()
        .cloned()
        .expect("a json object"),
    };
    let outcome = runner.run_turn_end_with(&ctx, &turn_end, &[proposal]);
    assert!(
        outcome.ok,
        "the turn_end hook completes: {:?}",
        outcome.reason
    );
    assert_eq!(outcome.appended, 2, "both sides of the turn were recorded");
    assert!(outcome.extraction_requested, "the proposal was recorded");
    let extraction_id = outcome
        .extraction_id
        .clone()
        .expect("the outcome names the extraction it recorded");
    // Review promotes the proposal into memory.
    let diff = service
        .extraction_diff(
            &ctx,
            &ExtractionDiffRequest {
                extraction_id: extraction_id.clone(),
            },
        )
        .expect("the extraction diff");
    assert_eq!(diff.entries.len(), 1, "one undecided proposal");
    let review = ReviewExtraction {
        extraction_id,
        decisions: diff
            .entries
            .iter()
            .map(|entry| ExtractionReviewDecision {
                proposal_id: entry.proposal_id.clone(),
                accept: true,
                reason: None,
            })
            .collect(),
    };
    let review_receipt = service
        .review_extraction(&ctx, &review)
        .expect("the review");
    assert_eq!(review_receipt.accepted, 1, "the proposal was promoted");
    // The session_end records the durable extraction job.
    let session_end = HookEvent {
        event: HookEventKind::SessionEnd,
        session_id: session.to_string(),
        agent_id: Some("claude-code".to_string()),
        user_message: None,
        assistant_message: None,
        error: None,
    };
    let outcome = runner.run(&ctx, &session_end);
    assert!(
        outcome.ok,
        "the session_end hook completes: {:?}",
        outcome.reason
    );
    assert!(outcome.committed, "the session was committed");
    let job_id = outcome
        .job_id
        .expect("the commit recorded a durable extraction job");
    assert!(
        job_id.starts_with("job:extract:"),
        "the job id is a durable extraction request: {job_id}"
    );
    // Search finds the promoted record.
    let page = service
        .search(
            &ctx,
            &SearchMemory {
                query: MemoryQuery {
                    query: "sqlite".to_string(),
                    kinds: vec![],
                    language: None,
                    after: None,
                    before: None,
                    min_trust: None,
                    max_results: 10,
                    detail: DetailLevel::Abstract,
                    max_tokens: 2000,
                    rerank: None,
                    namespaces: vec![],
                    plan: false,
                    tenant_wide: false,
                },
            },
        )
        .expect("search");
    assert!(!page.items.is_empty(), "search finds the promoted record");
}

/// 5. The mcp_fallback chain, four runtimes: capture + wired extractor ->
///    `commit_session` (durable job + stored proposals) -> review promotes ->
///    search finds the record.
#[test]
fn the_mcp_fallback_chain_end_to_end() {
    for runtime in ["copilot-cli", "codex", "gemini-cli", "opencode"] {
        let service = Arc::new(MemoryService::new());
        let provider: Arc<dyn LlmProvider> = Arc::new(ScriptedLlm {
            extraction: extraction_reply(),
        });
        let mut capture = McpFallbackCapture::new(Arc::clone(&service)).with_extractor(Arc::new(
            ExtractionService::new(Arc::clone(&provider), ExtractionConfig::default()),
        ));
        let ctx = ctx();
        let session = format!("s-{runtime}");
        capture.pin(&session).expect("pin");
        capture
            .feed(
                &ctx,
                &TranscriptEvent::user("which database does the build use?"),
            )
            .expect("the user message");
        capture
            .feed(
                &ctx,
                &TranscriptEvent::assistant("the build uses sqlite for storage"),
            )
            .expect("the assistant message");
        let outcome = capture.commit_session(&ctx).expect("the commit");
        assert!(
            outcome.job_id.is_some(),
            "{runtime}: the commit recorded a durable extraction job"
        );
        assert!(
            matches!(
                outcome.extraction,
                ExtractionState::Stored {
                    proposals: 1,
                    model_id: ref model
                } if model == "scripted"
            ),
            "{runtime}: the wired extractor stored one proposal"
        );
        let extraction_id = outcome
            .extraction_id
            .clone()
            .expect("the commit names the extraction it stored");
        // Review promotes the stored proposal.
        let diff = service
            .extraction_diff(
                &ctx,
                &ExtractionDiffRequest {
                    extraction_id: extraction_id.clone(),
                },
            )
            .expect("the extraction diff");
        assert_eq!(diff.entries.len(), 1, "{runtime}: one undecided proposal");
        let review = ReviewExtraction {
            extraction_id,
            decisions: diff
                .entries
                .iter()
                .map(|entry| ExtractionReviewDecision {
                    proposal_id: entry.proposal_id.clone(),
                    accept: true,
                    reason: None,
                })
                .collect(),
        };
        let review_receipt = service
            .review_extraction(&ctx, &review)
            .expect("the review");
        assert_eq!(
            review_receipt.accepted, 1,
            "{runtime}: the proposal was promoted"
        );
        // Search finds the promoted record.
        let page = service
            .search(
                &ctx,
                &SearchMemory {
                    query: MemoryQuery {
                        query: "sqlite".to_string(),
                        kinds: vec![],
                        language: None,
                        after: None,
                        before: None,
                        min_trust: None,
                        max_results: 10,
                        detail: DetailLevel::Abstract,
                        max_tokens: 2000,
                        rerank: None,
                        namespaces: vec![],
                        plan: false,
                        tenant_wide: false,
                    },
                },
            )
            .expect("search");
        assert!(
            !page.items.is_empty(),
            "{runtime}: search finds the promoted record"
        );
    }
}

/// A `commit_session` without a wired extractor records the durable request
/// and says exactly that nothing was extracted — it never invents a success.
#[test]
fn an_unwired_commit_is_honest_not_silent() {
    let service = Arc::new(MemoryService::new());
    let mut capture = McpFallbackCapture::new(Arc::clone(&service));
    let ctx = ctx();
    capture.pin("s-unwired").expect("pin");
    capture
        .feed(&ctx, &TranscriptEvent::user("a question"))
        .expect("feed");
    capture
        .feed(&ctx, &TranscriptEvent::assistant("an answer"))
        .expect("feed");
    let outcome: CommitOutcome = capture.commit_session(&ctx).expect("the commit");
    assert!(outcome.job_id.is_some(), "the durable request was recorded");
    assert_eq!(
        outcome.extraction,
        ExtractionState::Requested,
        "an unwired extractor records the request and stops"
    );
}
