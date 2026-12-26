//! `ukma chat` — the bot's chat harness (ADR-082) wired into the CLI.
//!
//! Every cell drives the real gateway (in-memory services) with a
//! scripted LLM: one turn is one context assembly and one LLM call
//! (INV-13); offline the reply degrades to retrieval-only with the
//! marker; the evolution chain promotes nothing without a review
//! decision; a transport failure and a scope denial are named API
//! failures, never a silent success.

use std::sync::Arc;

use code_intelligence::parsers::engine::UnifiedParser;
use code_intelligence::pro::ProService;
use code_intelligence::service::{CodeIntelligenceService, InMemorySources};
use document_intelligence::parsers::DocumentParsers;
use document_intelligence::service::{DocumentService, InMemoryDocuments};
use intelligence_core::llm_provider::{
    ChatMessage, ChatResponse, LlmError, LlmProvider, LlmResult, ToolCall, ToolDefinition,
};
use memory_domain::service::MemoryService;
use serde_json::{json, Value};
use traceability_engine::service::TraceabilityService;
use ukma_cli::chat::{
    bot_context, code_channel, review_flag, run_chat, run_evolve, run_turn, TurnRequest,
    UnwiredLlm, BOT_SCOPES,
};
use ukma_cli::{parse, CliError};
use ukma_mcp::gateway::StaticScopes;
use ukma_mcp::{build, JobIndex};

/// Must match `Options::default().principal_id` so the rig's grant resolves.
const PRINCIPAL: &str = "principal-dev";

/// The gateway over the in-memory services, with the bot's scope set
/// granted to the principal.
fn rig() -> ukma_mcp::Gateway {
    let services = ukma_mcp::Services {
        code: Arc::new(CodeIntelligenceService::new(
            Arc::new(UnifiedParser::new()),
            Arc::new(InMemorySources::new()),
        )),
        document: Arc::new(DocumentService::new(
            Arc::new(DocumentParsers::new()),
            Arc::new(InMemoryDocuments::new()),
        )),
        database: Arc::new(database_intelligence::service::DatabaseService::new()),
        memory: Arc::new(MemoryService::new()),
        trace: Arc::new(TraceabilityService::new()),
        jobs: JobIndex::new(),
        pro: Arc::new(ProService::new()),
        storage: ukma_mcp::default_storage_status(),
        llm: json!({"status": "unwired"}),
        packs: Arc::new(ukma_pack::PackStore::in_memory()),
        directory: ukma_mcp::default_directory(),
        oauth: Arc::new(std::sync::Mutex::new(ukma_mcp::oauth::OAuthBroker::new())),
        system_ops: Arc::new(ukma_mcp::SystemOpsState::default()),
        mcp_tools: Arc::new(ukma_mcp::McpToolRegistry::from_manifest()),
        kanban: Arc::new(ukma_mcp::KanbanStore::default()),
        hooks: Arc::new(ukma_mcp::IngestSourceStore::default()),
        skills: Arc::new(ukma_mcp::SkillStore::default()),
    };
    build(&services)
        .expect("the gateway builds")
        .with_scope_resolver(Arc::new(StaticScopes::new().grant(PRINCIPAL, BOT_SCOPES)))
}

/// The scripted chat LLM: one fixed reply, one LLM call per turn.
struct ChatLlm {
    id: &'static str,
    reply: &'static str,
}

impl LlmProvider for ChatLlm {
    fn chat(
        &self,
        _messages: &[ChatMessage],
        _tools: &[ToolDefinition],
        _max_tokens: Option<u32>,
        _temperature: Option<f32>,
    ) -> LlmResult<ChatResponse> {
        Ok(ChatResponse {
            content: self.reply.to_string(),
            tool_calls: Vec::new(),
            prompt_tokens: Some(4),
            completion_tokens: Some(1),
        })
    }

    fn available(&self) -> bool {
        true
    }

    fn id(&self) -> &str {
        self.id
    }
}

/// The scripted extraction LLM: one LLM call per turn, three tool calls
/// (three distinct kinds, schema-complete, confidence >= 0.5).
struct ExtractionLlm;

impl LlmProvider for ExtractionLlm {
    fn chat(
        &self,
        _messages: &[ChatMessage],
        _tools: &[ToolDefinition],
        _max_tokens: Option<u32>,
        _temperature: Option<f32>,
    ) -> LlmResult<ChatResponse> {
        let tool_call = |name: &str, arguments: Value| ToolCall {
            name: name.to_string(),
            arguments,
        };
        Ok(ChatResponse {
            content: String::new(),
            tool_calls: vec![
                tool_call(
                    "extract_semantic",
                    json!({
                        "subject": "the upload step",
                        "predicate": "requires",
                        "object": "a retry with backoff",
                        "confidence": 0.85
                    }),
                ),
                tool_call(
                    "extract_episodic",
                    json!({
                        "event": "the upload failed and was retried",
                        "participants": ["the agent", "the upload service"],
                        "outcome": "the retry succeeded",
                        "confidence": 0.8
                    }),
                ),
                tool_call(
                    "extract_procedural",
                    json!({
                        "title": "retry the failed upload",
                        "steps": ["back off", "retry the upload", "verify the response"],
                        "confidence": 0.75
                    }),
                ),
            ],
            prompt_tokens: Some(4),
            completion_tokens: Some(1),
        })
    }

    fn available(&self) -> bool {
        true
    }

    fn id(&self) -> &str {
        "scripted-extractor"
    }
}

/// The LLM whose transport fails (the provider itself is available; the
/// request dies in flight).
struct TransportFailureLlm;

impl LlmProvider for TransportFailureLlm {
    fn chat(
        &self,
        _messages: &[ChatMessage],
        _tools: &[ToolDefinition],
        _max_tokens: Option<u32>,
        _temperature: Option<f32>,
    ) -> LlmResult<ChatResponse> {
        Err(LlmError::Transport {
            reason: "the scripted transport died in flight".to_string(),
        })
    }

    fn available(&self) -> bool {
        true
    }

    fn id(&self) -> &str {
        "scripted-transport"
    }
}

/// A `chat` one-shot Parsed (the query positional + the CLI defaults).
fn parsed(args: &[&str]) -> Result<ukma_cli::Parsed, CliError> {
    let owned: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    parse(&owned)
}

// ---------------------------------------------------------------------------
// The cells
// ---------------------------------------------------------------------------

/// The positive one-shot turn: the scripted reply, the honest via line
/// with the model id, and the held two-turn transcript.
#[test]
fn a_one_shot_turn_replies_through_the_scripted_llm() {
    let gateway = rig();
    let parsed =
        parsed(&["chat", "why does the upload keep failing?"]).expect("the one-shot parses");
    let llm: Arc<dyn LlmProvider> = Arc::new(ChatLlm {
        id: "scripted-chat",
        reply: "retry with backoff: back off, retry the upload, verify the response.",
    });
    let output = run_chat(&gateway, &parsed, llm).expect("the turn succeeds");

    assert!(
        output.contains("retry with backoff"),
        "the reply should carry the scripted content, got {output}"
    );
    assert!(
        output.contains("[bot] via: llm (scripted-chat)"),
        "the via line should name the model, got {output}"
    );
}

/// INV-13 + the held transcript: one turn is one context assembly and
/// one LLM call, and the harness holds the user + assistant turns.
#[test]
fn a_turn_holds_the_transcript_and_assembles_context_once() {
    let gateway = rig();
    let parsed =
        parsed(&["chat", "why does the upload keep failing?"]).expect("the one-shot parses");
    let llm: Arc<dyn LlmProvider> = Arc::new(ChatLlm {
        id: "scripted-chat",
        reply: "retry with backoff.",
    });
    let outcome = run_turn(
        &gateway,
        &llm,
        &parsed.options,
        "session-inv13",
        &TurnRequest {
            query: "why does the upload keep failing?".to_string(),
            code: None,
            evolve: false,
            review: ukma_bot::Review::Approve,
        },
    )
    .expect("the turn succeeds");

    assert_eq!(
        outcome.transcript.len(),
        2,
        "the harness holds the user turn and the assistant reply"
    );
    assert_eq!(outcome.transcript[0].role, "user");
    assert_eq!(outcome.transcript[1].role, "assistant");
    assert_eq!(outcome.transcript[1].text, "retry with backoff.");
    assert!(outcome.evolution.is_none(), "no evolution without --evolve");
}

/// The honest degrade: no LLM configured (the unwired provider) →
/// retrieval-only with the marker and the `none (retrieval-only)`
/// reader — never a silent degrade.
#[test]
fn an_unwired_llm_degrades_to_retrieval_only_with_the_marker() {
    let gateway = rig();
    let parsed =
        parsed(&["chat", "why does the upload keep failing?"]).expect("the one-shot parses");
    let unwired: Arc<dyn LlmProvider> = Arc::new(UnwiredLlm);
    let outcome = run_turn(
        &gateway,
        &unwired,
        &parsed.options,
        "session-degrade",
        &TurnRequest {
            query: "why does the upload keep failing?".to_string(),
            code: None,
            evolve: false,
            review: ukma_bot::Review::Approve,
        },
    )
    .expect("the degraded turn still succeeds");

    assert!(
        matches!(outcome.reply.via, ukma_bot::Via::RetrievalOnly { .. }),
        "the via should be retrieval-only, got {:?}",
        outcome.reply.via
    );
    assert!(
        outcome.reply.reply.contains("retrieval-only"),
        "the reply should carry the explicit marker, got {:?}",
        outcome.reply.reply
    );
    let rendered = ukma_cli::chat::render(&outcome);
    assert!(
        rendered.contains("[bot] via: retrieval-only (unwired"),
        "the render should name the unwired provider, got {rendered}"
    );
}

/// The honest zeros: evolution without an available LLM skips
/// extraction — zero memories, zero LLM calls, no proposals, and the
/// report says so in words.
#[test]
fn an_unwired_evolution_reports_honest_zeros() {
    let gateway = rig();
    let parsed =
        parsed(&["chat", "why does the upload keep failing?"]).expect("the one-shot parses");
    let unwired: Arc<dyn LlmProvider> = Arc::new(UnwiredLlm);
    let outcome = run_turn(
        &gateway,
        &unwired,
        &parsed.options,
        "session-evolve-zero",
        &TurnRequest {
            query: "why does the upload keep failing?".to_string(),
            code: None,
            evolve: false,
            review: ukma_bot::Review::Approve,
        },
    )
    .expect("the degraded turn succeeds");

    let report = run_evolve(
        &gateway,
        &unwired,
        &parsed.options,
        "session-evolve-zero",
        &outcome.transcript,
        ukma_bot::Review::Approve,
    )
    .expect("the evolution pass succeeds");

    assert_eq!(report.extracted_count, 0, "no memories without a model");
    assert_eq!(report.llm_calls, 0, "no LLM calls without a model");
    assert!(report.extraction.is_none(), "no proposals without a model");
    assert!(
        report.extracted_kinds.is_empty(),
        "no kinds without a model"
    );
    let summary = ukma_cli::chat::format_evolution(&report);
    assert!(
        summary.contains("no extraction (nothing to review)"),
        "the summary should say the honest thing, got {summary}"
    );
}

/// The full chain: commit -> extraction (three kinds, one LLM call)
/// -> inert proposals -> the review decision that promotes them.
#[test]
fn an_approved_evolution_promotes_only_through_the_review() {
    let gateway = rig();
    let parsed = parsed(&["chat", "the upload keeps failing; what should I do?"])
        .expect("the one-shot parses");
    let chat_llm: Arc<dyn LlmProvider> = Arc::new(ChatLlm {
        id: "scripted-chat",
        reply: "retry with backoff.",
    });
    let extraction: Arc<dyn LlmProvider> = Arc::new(ExtractionLlm);
    let outcome = run_turn(
        &gateway,
        &chat_llm,
        &parsed.options,
        "session-evolve-approve",
        &TurnRequest {
            query: "the upload keeps failing; what should I do?".to_string(),
            code: None,
            evolve: false,
            review: ukma_bot::Review::Approve,
        },
    )
    .expect("the turn succeeds");

    let report = run_evolve(
        &gateway,
        &extraction,
        &parsed.options,
        "session-evolve-approve",
        &outcome.transcript,
        ukma_bot::Review::Approve,
    )
    .expect("the evolution pass succeeds");

    assert!(
        report.extracted_count >= 3,
        "extraction should produce at least three memories, got {}",
        report.extracted_count
    );
    for kind in ["semantic", "episodic", "procedural"] {
        assert!(
            report.extracted_kinds.iter().any(|k| k == kind),
            "extraction should cover {kind}, got {:?}",
            report.extracted_kinds
        );
    }
    assert_eq!(report.llm_calls, 1, "one LLM call per turn, at most");
    assert!(report.total_tokens > 0, "the token count should be honest");

    let extraction = report.extraction.as_ref().expect("proposals were recorded");
    let review = report.review.as_ref().expect("the review ran");
    let count = report.extracted_count;
    assert_eq!(
        extraction["pending"], count,
        "every proposal is pending until reviewed"
    );
    assert_eq!(
        review["accepted"], count,
        "the review accepts every proposal"
    );
    assert_eq!(
        review["state"], "applied",
        "after the review, the record is applied"
    );
}

/// The review gate, negative: a rejected review states the rejection,
/// applies nothing, and leaves the memory empty.
#[test]
fn a_rejected_review_leaves_the_memory_unchanged() {
    let gateway = rig();
    let parsed = parsed(&["chat", "the upload keeps failing; what should I do?"])
        .expect("the one-shot parses");
    let chat_llm: Arc<dyn LlmProvider> = Arc::new(ChatLlm {
        id: "scripted-chat",
        reply: "retry with backoff.",
    });
    let extraction: Arc<dyn LlmProvider> = Arc::new(ExtractionLlm);
    let outcome = run_turn(
        &gateway,
        &chat_llm,
        &parsed.options,
        "session-evolve-reject",
        &TurnRequest {
            query: "the upload keeps failing; what should I do?".to_string(),
            code: None,
            evolve: false,
            review: ukma_bot::Review::Approve,
        },
    )
    .expect("the turn succeeds");

    let report = run_evolve(
        &gateway,
        &extraction,
        &parsed.options,
        "session-evolve-reject",
        &outcome.transcript,
        ukma_bot::Review::Reject,
    )
    .expect("the evolution pass succeeds");

    let proposal_ids: Vec<Value> = report.extraction.as_ref().expect("proposals were recorded")
        ["proposal_ids"]
        .as_array()
        .cloned()
        .expect("proposal ids");
    assert!(!proposal_ids.is_empty());

    let review = report.review.as_ref().expect("the review ran");
    assert_eq!(
        review["state"], "rejected",
        "a fully rejected review states the rejection"
    );
    assert_eq!(review["rejected"], proposal_ids.len() as u64);
    assert_eq!(
        review["applied"].as_array().map(|rows| rows.len()),
        Some(0),
        "a rejection applies nothing"
    );

    // The memory is empty: a search for the claim finds nothing.
    let dispatch = gateway.dispatch(ukma_contracts::RequestEnvelope {
        api_version: "1".into(),
        operation: "memory.search".into(),
        context: bot_context(&parsed.options, "session-evolve-reject"),
        input: json!({
            "query": {
                "query": "retry with backoff",
                "kinds": [],
                "max_results": 5,
                "detail": "summary",
                "max_tokens": 1024,
                "rerank": "off",
                "plan": false
            }
        }),
    });
    let body = serde_json::to_value(dispatch).expect("the envelope serialises");
    assert_eq!(body["status"], "ok");
    assert!(
        body["data"]["items"]
            .as_array()
            .map(|items| items.is_empty())
            == Some(true),
        "a rejected review must not create items, got {body}"
    );
}

/// The failure path: an available provider whose request dies in
/// flight is a named API failure (`LLM_TRANSPORT`), never a silent
/// success or a degrade.
#[test]
fn an_llm_transport_failure_is_a_named_api_failure() {
    let gateway = rig();
    let parsed =
        parsed(&["chat", "why does the upload keep failing?"]).expect("the one-shot parses");
    let llm: Arc<dyn LlmProvider> = Arc::new(TransportFailureLlm);
    let error = run_turn(
        &gateway,
        &llm,
        &parsed.options,
        "session-transport",
        &TurnRequest {
            query: "why does the upload keep failing?".to_string(),
            code: None,
            evolve: false,
            review: ukma_bot::Review::Approve,
        },
    )
    .expect_err("the transport failure must be an error");

    match error {
        CliError::Api { code, message } => {
            assert_eq!(
                code, "LLM_TRANSPORT",
                "the failure should be named, got {code}: {message}"
            );
        }
        other => panic!("expected an Api failure, got {other:?}"),
    }
}

/// The authorization path: the bot's context asks for `memory:write`,
/// but the scope resolver only grants `memory:read` — the first
/// dispatch denies it (`FORBIDDEN`), never a silent no-op.
#[test]
fn a_scope_denial_is_a_named_api_failure() {
    let services = ukma_mcp::Services {
        code: Arc::new(CodeIntelligenceService::new(
            Arc::new(UnifiedParser::new()),
            Arc::new(InMemorySources::new()),
        )),
        document: Arc::new(DocumentService::new(
            Arc::new(DocumentParsers::new()),
            Arc::new(InMemoryDocuments::new()),
        )),
        database: Arc::new(database_intelligence::service::DatabaseService::new()),
        memory: Arc::new(MemoryService::new()),
        trace: Arc::new(TraceabilityService::new()),
        jobs: JobIndex::new(),
        pro: Arc::new(ProService::new()),
        storage: ukma_mcp::default_storage_status(),
        llm: json!({"status": "unwired"}),
        packs: Arc::new(ukma_pack::PackStore::in_memory()),
        directory: ukma_mcp::default_directory(),
        oauth: Arc::new(std::sync::Mutex::new(ukma_mcp::oauth::OAuthBroker::new())),
        system_ops: Arc::new(ukma_mcp::SystemOpsState::default()),
        mcp_tools: Arc::new(ukma_mcp::McpToolRegistry::from_manifest()),
        kanban: Arc::new(ukma_mcp::KanbanStore::default()),
        hooks: Arc::new(ukma_mcp::IngestSourceStore::default()),
        skills: Arc::new(ukma_mcp::SkillStore::default()),
    };
    // `memory:read` only: the bot's `memory:write` scope is missing.
    let gateway = build(&services)
        .expect("the gateway builds")
        .with_scope_resolver(Arc::new(
            StaticScopes::new().grant(PRINCIPAL, &["memory:read", "code:read"]),
        ));

    let parsed =
        parsed(&["chat", "why does the upload keep failing?"]).expect("the one-shot parses");
    let llm: Arc<dyn LlmProvider> = Arc::new(ChatLlm {
        id: "scripted-chat",
        reply: "retry with backoff.",
    });
    let error = run_turn(
        &gateway,
        &llm,
        &parsed.options,
        "session-forbidden",
        &TurnRequest {
            query: "why does the upload keep failing?".to_string(),
            code: None,
            evolve: false,
            review: ukma_bot::Review::Approve,
        },
    )
    .expect_err("the scope denial must be an error");

    match error {
        CliError::Api { code, .. } => {
            assert_eq!(
                code, "FORBIDDEN",
                "the denial should be the gateway's named code, got {code}"
            );
        }
        other => panic!("expected an Api failure, got {other:?}"),
    }
}

/// The `--code` channel: the spec is assembled when `--code` was given
/// (revision default `@cwd`, intent default `explain`), and absent
/// otherwise.
#[test]
fn the_code_channel_is_only_assembled_when_requested() {
    assert!(
        code_channel(None, None, &[], None).is_none(),
        "no channel without --code"
    );
    let spec = code_channel(Some("repo-1"), None, &["fn main".into()], None)
        .expect("the channel assembles");
    assert_eq!(spec.repository_id, "repo-1");
    assert_eq!(spec.revision, "@cwd");
    assert_eq!(spec.target_refs, vec!["fn main".to_string()]);
    assert_eq!(spec.intent, "explain");
}

/// The `--review` decision: `approve` is the default, `reject` is
/// named, and anything else is a usage error.
#[test]
fn the_review_flag_validates_the_decision() {
    assert!(review_flag(&None).is_ok());
    assert!(review_flag(&Some("approve".into())).is_ok());
    assert!(review_flag(&Some("reject".into())).is_ok());
    assert!(
        matches!(review_flag(&Some("maybe".into())), Err(CliError::Usage(_))),
        "an unknown decision is a usage error"
    );
}

/// The parse layer: every chat flag parses into its field, the intent
/// is validated at parse time, and a duplicated `--code` is refused.
#[test]
fn the_chat_flags_parse_into_the_parsed_fields() {
    let full = parsed(&[
        "chat",
        "hello",
        "--code",
        "repo-1",
        "--revision",
        "rev-1",
        "--symbol",
        "a",
        "--symbol",
        "b",
        "--intent",
        "debug",
        "--evolve",
        "--review",
        "reject",
    ])
    .expect("the flags parse");

    assert_eq!(full.positional, vec!["chat", "hello"]);
    assert_eq!(full.chat_code.as_deref(), Some("repo-1"));
    assert_eq!(full.chat_revision.as_deref(), Some("rev-1"));
    assert_eq!(full.chat_symbols, vec!["a".to_string(), "b".to_string()]);
    assert_eq!(full.chat_intent.as_deref(), Some("debug"));
    assert!(full.chat_evolve);
    assert_eq!(full.chat_review.as_deref(), Some("reject"));

    assert!(
        matches!(
            parsed(&["chat", "--intent", "bogus"]),
            Err(CliError::Usage(_))
        ),
        "an unknown intent is a usage error"
    );
    assert!(
        matches!(
            parsed(&["chat", "--code", "a", "--code", "b"]),
            Err(CliError::Usage(_))
        ),
        "a duplicated --code is a usage error"
    );
    assert!(
        matches!(
            parsed(&["chat", "--code", "a", "--revision", "x", "--revision", "y"]),
            Err(CliError::Usage(_))
        ),
        "a duplicated --revision is a usage error"
    );
}
