//! Phase 10 S10-S06 / G-106: the chat harness (ADR-082, ADR-076, INV-13).
//!
//! The bot is a client of the published envelope: it dispatches
//! `api_version` / `operation` / `context` / `input` through the same
//! gateway the CLI, the MCP server and the REST server use, and it
//! composes only existing memory/code operations. One turn is exactly one
//! context assembly plus one LLM call (INV-13); offline, the reply
//! degrades to retrieval-only with an explicit marker — never a silent
//! degrade; the disclosure block is mandatory on every reply.

use std::sync::Arc;

use code_intelligence::parsers::engine::UnifiedParser;
use code_intelligence::pro::ProService;
use code_intelligence::service::{CodeIntelligenceService, InMemorySources};
use document_intelligence::parsers::DocumentParsers;
use document_intelligence::service::{DocumentService, InMemoryDocuments};
use intelligence_core::llm_provider::{
    ChatMessage, ChatResponse, LlmError, LlmProvider, LlmResult, ToolDefinition,
};
use memory_domain::service::MemoryService;
use serde_json::{json, Value};
use traceability_engine::service::TraceabilityService;
use ukma_bot::{Bot, ChatOptions};
use ukma_contracts::{Consistency, RequestContext, ScopeRef};
use ukma_mcp::gateway::StaticScopes;
use ukma_mcp::{build, JobIndex};

const TENANT: &str = "tenant-bot";
const PROJECT: &str = "project-bot";
const PRINCIPAL: &str = "principal-bot";
/// The scopes the bot composes: the chat harness' channels plus the
/// evolution loop's (S06's `evolution_chain.rs` cell drives them).
const ALL_SCOPES: &[&str] = &[
    "memory:read",
    "memory:write",
    "memory:procedure_write",
    "memory:procedure_review",
    "memory:manage",
    "code:read",
];

/// The caller's context, bound to the session's sandbox: episodic memory
/// stays inside the sandbox that created it (§26.4, §34.3), so the context
/// names the session and the agent that owns it.
fn context(tenant: &str, scopes: &[&str], session: &str) -> RequestContext {
    RequestContext {
        request_id: "req-bot".into(),
        trace_id: "trace-bot".into(),
        scope: ScopeRef {
            tenant_id: tenant.into(),
            project_id: PROJECT.into(),
            repo_id: None,
            workspace_id: None,
            agent_id: Some(PRINCIPAL.into()),
            session_id: Some(session.into()),
        },
        principal_id: PRINCIPAL.into(),
        scopes: scopes.iter().map(|scope| scope.to_string()).collect(),
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    }
}

fn build_rig(scopes: &[&str], session: &str) -> Rig {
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
    let gateway = build(&services).expect("the gateway builds");
    let gateway =
        gateway.with_scope_resolver(Arc::new(StaticScopes::new().grant(PRINCIPAL, scopes)));
    Rig {
        gateway,
        session: session.to_string(),
    }
}

/// Coerce the concrete test LLM to the port the bot consumes.
fn as_dyn(llm: Arc<ScriptedLlm>) -> Arc<dyn LlmProvider> {
    llm as Arc<dyn LlmProvider>
}

struct Rig {
    gateway: ukma_mcp::Gateway,
    /// The session the bot's context is bound to.
    session: String,
}

impl Rig {
    fn full_ctx(&self) -> RequestContext {
        context(TENANT, ALL_SCOPES, &self.session)
    }
}

fn rig(session: &str, scopes: &[&str]) -> Rig {
    build_rig(scopes, session)
}

/// A context with the derived idempotency key and the placeholder etag
/// filled (the same helpers' contract as `EnvelopeClient`).
static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn keyed_context(rig: &Rig, operation: &str) -> RequestContext {
    let mut ctx = rig.full_ctx();
    let sequence = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    ctx.idempotency_key = Some(format!("test:{operation}:{sequence}"));
    ctx.expected_etag = Some("\"auto-etag\"".to_string());
    ctx
}

/// The gateway's `memory.session_get` (the harness reads the record back).
fn session_get(rig: &Rig, session_id: &str) -> Value {
    let response = rig.gateway.dispatch(ukma_contracts::RequestEnvelope {
        api_version: "1".into(),
        operation: "memory.session_get".into(),
        context: keyed_context(rig, "memory.session_get"),
        input: json!({ "session_id": session_id, "include_turns": true }),
    });
    serde_json::to_value(response).expect("envelope serialises")
}

fn store_episode(rig: &Rig, summary: &str) -> Value {
    let response = rig.gateway.dispatch(ukma_contracts::RequestEnvelope {
        api_version: "1".into(),
        operation: "memory.store_episode".into(),
        context: keyed_context(rig, "memory.store_episode"),
        input: json!({
            "input": {
                "session_id": rig.session,
                "agent_id": PRINCIPAL,
                "agent_depth": 0,
                "episode_type": "conversation_turn",
                "summary": summary,
                "full_text_ref": Value::Null,
                "key_facts": [],
                "outcome": "success",
                "source_refs": [format!("session:{}", rig.session)],
                "importance_score": 0.7,
                "language": "en",
                "evidence": [
                    {
                        "evidence_id": "session-turn",
                        "source_ref": format!("session:{}", rig.session),
                        "confidence": 0.8,
                        "source_group": "session"
                    }
                ]
            }
        }),
    });
    let envelope = serde_json::to_value(response).expect("envelope serialises");
    assert_eq!(
        envelope["status"], "ok",
        "memory.store_episode should succeed, got {envelope}"
    );
    envelope["data"].clone()
}

/// A fixed-reply LLM: its content is the reply, `available()` is the
/// provider's declared state.
struct ScriptedLlm {
    available: bool,
    reply: String,
    calls: std::sync::atomic::AtomicU32,
    /// When true, the reply echoes the last user message (the context-
    /// assembly arm: it proves what the prompt carried).
    echo: bool,
}

impl ScriptedLlm {
    fn new(available: bool, reply: &str, echo: bool) -> Self {
        Self {
            available,
            reply: reply.to_string(),
            calls: std::sync::atomic::AtomicU32::new(0),
            echo,
        }
    }

    fn calls(&self) -> u32 {
        self.calls.load(std::sync::atomic::Ordering::Relaxed)
    }
}

impl LlmProvider for ScriptedLlm {
    fn chat(
        &self,
        messages: &[ChatMessage],
        _tools: &[ToolDefinition],
        _max_tokens: Option<u32>,
        _temperature: Option<f32>,
    ) -> LlmResult<ChatResponse> {
        if !self.available {
            return Err(LlmError::Unavailable {
                reason: "the scripted provider is offline".to_string(),
            });
        }
        self.calls
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let content = if self.echo {
            messages
                .iter()
                .rev()
                .find(|message| message.role.as_str() == "user")
                .map(|message| format!("ECHO[{}]", message.content))
                .unwrap_or_else(|| self.reply.clone())
        } else {
            self.reply.clone()
        };
        Ok(ChatResponse {
            content,
            tool_calls: Vec::new(),
            prompt_tokens: Some(3),
            completion_tokens: Some(1),
        })
    }

    fn available(&self) -> bool {
        self.available
    }

    fn id(&self) -> &str {
        "scripted-bot"
    }
}

// ---------------------------------------------------------------------------
// The cells
// ---------------------------------------------------------------------------

/// INV-13, positive arm: one turn is one context assembly plus one LLM call,
/// and the reply comes back through the LLM port.
#[test]
fn a_chat_reply_comes_from_the_llm_port() {
    let rig = rig("session-harness", ALL_SCOPES);
    let llm = Arc::new(ScriptedLlm::new(true, "the harness answered", false));
    let bot = Bot::new(&rig.gateway, rig.full_ctx(), as_dyn(Arc::clone(&llm)));
    let reply = bot
        .chat(&ChatOptions {
            session_id: "session-harness".into(),
            query: "what is the retry policy?".into(),
            code: None,
        })
        .expect("the chat turn succeeds");

    assert_eq!(reply.reply, "the harness answered");
    assert!(
        matches!(reply.via, ukma_bot::Via::Llm { .. }),
        "the reply should be via the LLM port, got {:?}",
        reply.via
    );

    // The session record is durable: the user and the assistant turns are
    // both there (the bodies are redacted by ADR-064's default retention;
    // the counts are what the harness asserts).
    let envelope = session_get(&rig, "session-harness");
    assert_eq!(envelope["status"], "ok");
    assert_eq!(envelope["data"]["turn_count"], 2);
    assert_eq!(llm.calls(), 1, "one turn is exactly one LLM call (INV-13)");
}

/// Offline: the reply degrades to retrieval-only with an explicit marker
/// (ADR-082 — never a silent degrade).
#[test]
fn an_offline_llm_degrades_to_a_named_retrieval_only_reply() {
    let rig = rig("session-offline", ALL_SCOPES);
    let llm = Arc::new(ScriptedLlm::new(false, "never served", false));
    let bot = Bot::new(&rig.gateway, rig.full_ctx(), as_dyn(Arc::clone(&llm)));
    let reply = bot
        .chat(&ChatOptions {
            session_id: "session-offline".into(),
            query: "anything".into(),
            code: None,
        })
        .expect("the chat turn succeeds even when the LLM is offline");

    assert!(
        reply.reply.starts_with("[retrieval-only:"),
        "the reply should carry the explicit marker, got {:?}",
        reply.reply
    );
    assert!(
        matches!(reply.via, ukma_bot::Via::RetrievalOnly { .. }),
        "the via should be retrieval-only, got {:?}",
        reply.via
    );
    assert_eq!(
        reply.disclosure["reader"].as_str(),
        Some("none (retrieval-only)"),
        "the disclosure should name the absence, got {:?}",
        reply.disclosure
    );
    assert_eq!(
        reply.disclosure["llm"]["id"].as_str(),
        Some("scripted-bot"),
        "the disclosure should still name the provider"
    );
    // The offline turn is still recorded (the session is the durable
    // digest record).
    let envelope = session_get(&rig, "session-offline");
    assert_eq!(envelope["status"], "ok");
    assert_eq!(envelope["data"]["turn_count"], 2);
}

/// The memory channel: a seeded memory is found by the context assembly and
/// actually reaches the LLM prompt (the echo proves the rendering).
#[test]
fn memory_search_feeds_the_context() {
    let rig = rig("session-seed", ALL_SCOPES);
    store_episode(&rig, "the retry policy is three attempts before giving up");
    let llm = Arc::new(ScriptedLlm::new(true, "never served", true));
    let bot = Bot::new(&rig.gateway, rig.full_ctx(), as_dyn(Arc::clone(&llm)));
    let reply = bot
        .chat(&ChatOptions {
            session_id: "session-seed".into(),
            query: "what is the retry policy?".into(),
            code: None,
        })
        .expect("the chat turn succeeds");

    assert!(
        reply.memory_hits >= 1,
        "the context assembly should find the seeded memory, got {:?}",
        reply.disclosure
    );
    assert!(
        reply
            .reply
            .contains("the retry policy is three attempts before giving up"),
        "the memory channel should reach the LLM prompt, got {:?}",
        reply.reply
    );
}

/// The disclosure block is mandatory on every reply and names the reader
/// model — its id or its absence — and what is and is not measured.
#[test]
fn the_disclosure_block_is_mandatory_and_names_the_reader() {
    let rig = rig("session-disclosure", ALL_SCOPES);
    for (available, expected_reader) in [(true, "scripted-bot"), (false, "none (retrieval-only)")] {
        let llm = Arc::new(ScriptedLlm::new(available, "ok", false));
        let bot = Bot::new(&rig.gateway, rig.full_ctx(), as_dyn(Arc::clone(&llm)));
        let reply = bot
            .chat(&ChatOptions {
                session_id: "session-disclosure".into(),
                query: "anything".into(),
                code: None,
            })
            .expect("the chat turn succeeds");
        let disclosure = &reply.disclosure;
        assert_eq!(
            disclosure["reader"].as_str(),
            Some(expected_reader),
            "the disclosure should name the reader ({available})"
        );
        assert_eq!(
            disclosure["llm"]["id"].as_str(),
            Some("scripted-bot"),
            "the disclosure should name the provider"
        );
        assert!(
            disclosure["measures"].is_array(),
            "the disclosure should list what is measured"
        );
        assert!(
            disclosure["does_not_measure"].is_array(),
            "the disclosure should list what is not measured"
        );
        let not_measured = disclosure["does_not_measure"]
            .as_array()
            .unwrap()
            .iter()
            .map(Value::as_str)
            .collect::<Vec<_>>();
        assert!(
            not_measured.contains(&Some("autonomous multi-step agency")),
            "the disclosure should refuse the autonomous multi-step claim"
        );
    }
}

/// INV-13: two turns, exactly two LLM calls — no autonomous multi-step
/// agency, no extra model rounds.
#[test]
fn one_turn_is_one_context_assembly_and_one_llm_call() {
    let rig = rig("session-inv13", ALL_SCOPES);
    let llm = Arc::new(ScriptedLlm::new(true, "ok", false));
    let bot = Bot::new(&rig.gateway, rig.full_ctx(), as_dyn(Arc::clone(&llm)));
    for turn in 0..2 {
        bot.chat(&ChatOptions {
            session_id: "session-inv13".into(),
            query: format!("turn {turn}"),
            code: None,
        })
        .expect("the chat turn succeeds");
    }
    assert_eq!(
        llm.calls(),
        2,
        "two turns is exactly two LLM calls (INV-13)"
    );
    let envelope = session_get(&rig, "session-inv13");
    assert_eq!(envelope["data"]["turn_count"], 4);
}

/// Authorization honesty: a principal granted `memory:read` only cannot run
/// the chat (the session append needs `memory:write`); the refusal is named.
#[test]
fn a_read_only_principal_is_refused() {
    let rig = rig("session-forbidden", &["memory:read"]);
    let llm = Arc::new(ScriptedLlm::new(true, "never served", false));
    let bot = Bot::new(&rig.gateway, rig.full_ctx(), llm);
    let error = bot
        .chat(&ChatOptions {
            session_id: "session-forbidden".into(),
            query: "anything".into(),
            code: None,
        })
        .expect_err("a read-only principal cannot run the chat");
    assert_eq!(error.code, "FORBIDDEN");
}
