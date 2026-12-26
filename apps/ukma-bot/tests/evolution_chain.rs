//! Phase 10 S10-S06 / G-106: the agent-evolution loop (ADR-082, ADR-072,
//! ADR-065, S27.2).
//!
//! The full chain, every step an existing published operation through the
//! same gateway: commit -> extraction (LLM port) -> `memory.extract`
//! (inert) -> `memory.review_extraction` (accept promotes; a rejection
//! leaves the memory byte-identical; an accepted item is revertible
//! through `memory.forget`) -> `memory.register_procedure_candidate` ->
//! trials while candidate -> `memory.review_procedure` (Activate; the
//! consolidation gate) -> `memory.skill_register` + `memory.rule_compile`.
//! Nothing is promoted without a review decision.

use std::sync::{
    atomic::{AtomicU32, Ordering},
    Arc,
};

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
use ukma_bot::{evolve, Turn};
use ukma_contracts::{Consistency, RequestContext, RequestEnvelope, ScopeRef};
use ukma_mcp::gateway::StaticScopes;
use ukma_mcp::{build, JobIndex};

const TENANT: &str = "tenant-bot";
const PROJECT: &str = "project-bot";
const PRINCIPAL: &str = "principal-bot";
/// The scopes the evolution loop composes (ADR-082: no new public ops).
const ALL_SCOPES: &[&str] = &[
    "memory:read",
    "memory:write",
    "memory:forget",
    "memory:procedure_write",
    "memory:procedure_review",
    "memory:manage",
    "code:read",
];

fn context() -> RequestContext {
    RequestContext {
        request_id: "req-evolve".into(),
        trace_id: "trace-evolve".into(),
        scope: ScopeRef {
            tenant_id: TENANT.into(),
            project_id: PROJECT.into(),
            repo_id: None,
            workspace_id: None,
            agent_id: None,
            session_id: None,
        },
        principal_id: PRINCIPAL.into(),
        scopes: ALL_SCOPES.iter().map(|scope| scope.to_string()).collect(),
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    }
}

static SEQ: AtomicU32 = AtomicU32::new(1);

/// Dispatch one operation (the same helpers' contract as `EnvelopeClient`).
fn call(gateway: &ukma_mcp::Gateway, operation: &str, input: Value) -> Value {
    let mut ctx = context();
    let sequence = SEQ.fetch_add(1, Ordering::Relaxed);
    ctx.idempotency_key = Some(format!("test:{operation}:{sequence}"));
    ctx.expected_etag = Some("\"auto-etag\"".to_string());
    let response = gateway.dispatch(RequestEnvelope {
        api_version: "1".into(),
        operation: operation.into(),
        context: ctx,
        input,
    });
    serde_json::to_value(response).expect("envelope serialises")
}

fn ok(gateway: &ukma_mcp::Gateway, operation: &str, input: Value) -> Value {
    let response = call(gateway, operation, input);
    assert_eq!(
        response["status"], "ok",
        "{operation} should succeed, got {response}"
    );
    response["data"].clone()
}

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
        .with_scope_resolver(Arc::new(StaticScopes::new().grant(PRINCIPAL, ALL_SCOPES)))
}

/// The scripted extraction LLM: one LLM call per turn, three tool calls
/// (three distinct kinds, schema-complete, confidence >= 0.5).
struct ExtractionLlm {
    id: &'static str,
    available: bool,
}

impl ExtractionLlm {
    fn new(id: &'static str) -> Self {
        Self {
            id,
            available: true,
        }
    }

    fn offline() -> Self {
        Self {
            id: "scripted-offline",
            available: false,
        }
    }
}

impl LlmProvider for ExtractionLlm {
    fn chat(
        &self,
        _messages: &[ChatMessage],
        _tools: &[ToolDefinition],
        _max_tokens: Option<u32>,
        _temperature: Option<f32>,
    ) -> LlmResult<ChatResponse> {
        if !self.available {
            return Err(LlmError::Unavailable {
                reason: "the scripted provider is offline".to_string(),
            });
        }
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
        self.available
    }

    fn id(&self) -> &str {
        self.id
    }
}

/// The chat harness that precedes the evolution pass: the transcript's
/// turns are appended to the session (which auto-creates it), exactly as
/// `Bot::chat` would have done.
fn seed(gateway: &ukma_mcp::Gateway, session_id: &str, turns: &[Turn]) {
    for (index, turn) in turns.iter().enumerate() {
        ok(
            gateway,
            "memory.session_append",
            json!({
                "session_id": session_id,
                "role": turn.role,
                "text": turn.text,
                "index": index as u32
            }),
        );
    }
}

/// The transcript of one chat exchange (the harness holds it; ADR-064's
/// default retention redacts the bodies from the session view).
fn transcript() -> Vec<Turn> {
    vec![
        Turn {
            role: "user".into(),
            text: "the upload keeps failing; what should I do?".into(),
        },
        Turn {
            role: "assistant".into(),
            text: "retry with backoff: back off, retry the upload, verify the response.".into(),
        },
    ]
}

/// The candidate the conversation produced.
fn candidate() -> ukma_bot::ProcedureSpec {
    ukma_bot::ProcedureSpec {
        name: "retry-the-upload".into(),
        preconditions: vec!["the upload has failed".into()],
        steps: vec![
            "back off".into(),
            "retry the upload".into(),
            "verify the response".into(),
        ],
        permissions: vec!["net:outbound".into()],
    }
}

// ---------------------------------------------------------------------------
// The cells
// ---------------------------------------------------------------------------

/// The full ADR-082 chain, end to end: commit -> extraction (>= 3 kinds)
/// -> inert proposals -> the review decision that promotes them -> the
/// procedure chain (register -> trials -> the consolidation review) ->
/// the ADR-072 artefact chain.
#[test]
fn the_full_evolution_chain_promotes_only_through_the_review() {
    let gateway = rig();
    seed(&gateway, "session-chain", &transcript());
    let llm: Arc<dyn LlmProvider> = Arc::new(ExtractionLlm::new("scripted-extractor"));
    let report = evolve(
        &gateway,
        context(),
        Arc::clone(&llm),
        &ukma_bot::EvolveOptions {
            session_id: "session-chain".into(),
            transcript: transcript(),
            candidate: Some(candidate()),
            review: ukma_bot::Review::Approve,
        },
    )
    .expect("the evolution pass succeeds");

    // 1. The session is committed (every turn archived).
    assert_eq!(
        report.commit["session_id"], "session-chain",
        "the commit receipt should name the session"
    );

    // 2. Extraction: at least three distinct kinds, one LLM call per turn.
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

    // 3. The proposals are inert until the review decision.
    let extraction = report.extraction.as_ref().expect("proposals were recorded");
    let review = report.review.as_ref().expect("the review ran");
    let count = report.extracted_count;
    assert_eq!(
        extraction["pending"], count,
        "every proposal is pending until reviewed"
    );
    assert_eq!(
        extraction["state"], "pending",
        "the record is inert before review"
    );
    assert_eq!(
        review["accepted"], count,
        "the review accepts every proposal"
    );
    assert_eq!(
        review["state"], "applied",
        "after the review, the record is applied"
    );
    let applied = review["applied"].as_array().expect("applied list");
    assert_eq!(applied.len(), count as usize);
    for row in applied {
        assert_eq!(
            row["change"], "created",
            "each accepted proposal creates an item"
        );
    }

    // 4. The procedure chain: candidate -> 3 trials -> Activate (the gate).
    let procedure = report
        .procedure
        .as_ref()
        .expect("the procedure was registered");
    assert_eq!(procedure["state"], "active", "the review activated it");
    assert_eq!(procedure["run_count"], 3, "three trials were recorded");

    // 5. The ADR-072 artefact chain: the skill, then the rule that
    //    references it (validated at compile time).
    let skill = report.skill.as_ref().expect("the skill was registered");
    let rule = report.rule.as_ref().expect("the rule was compiled");
    assert_eq!(skill["name"], "retry-the-upload");
    assert_eq!(skill["created"], true, "the skill was created");
    assert_eq!(rule["skill_ref"], "retry-the-upload");
    assert_eq!(rule["action"], "skill:retry-the-upload");
    assert_eq!(rule["name"], "rule-retry-the-upload");

    // 6. The disclosure block is mandatory and names the reader.
    let disclosure = &report.disclosure;
    assert_eq!(disclosure["reader"].as_str(), Some("scripted-extractor"));
    assert_eq!(disclosure["llm_available"], true);
    assert!(disclosure["measures"].is_array());
    assert!(disclosure["does_not_measure"].is_array());
    assert_eq!(
        disclosure["promotion_requires_review"], true,
        "the disclosure must state that promotion requires a review"
    );
}

/// The reviewable half: a rejected review (the harness's named decision)
/// leaves the memory byte-identical (no items created), and the record
/// states the rejection.
#[test]
fn a_rejected_review_leaves_memory_unchanged() {
    let gateway = rig();
    seed(&gateway, "session-reject", &transcript());
    let llm: Arc<dyn LlmProvider> = Arc::new(ExtractionLlm::new("scripted-extractor"));
    let report = evolve(
        &gateway,
        context(),
        Arc::clone(&llm),
        &ukma_bot::EvolveOptions {
            session_id: "session-reject".into(),
            transcript: transcript(),
            candidate: None,
            review: ukma_bot::Review::Reject,
        },
    )
    .expect("the evolution pass succeeds");

    let extraction = report.extraction.as_ref().expect("proposals were recorded");
    let proposal_ids: Vec<Value> = extraction["proposal_ids"]
        .as_array()
        .cloned()
        .expect("proposal ids");
    assert!(!proposal_ids.is_empty());

    // The rejection is a named, recorded decision.
    let review = report.review.as_ref().expect("the review ran");
    assert_eq!(
        review["state"], "rejected",
        "a fully rejected review states the rejection"
    );
    assert_eq!(review["rejected"], proposal_ids.len() as u64);
    assert_eq!(review["applied"].as_array().map(|rows| rows.len()), Some(0));

    // The memory is byte-identical: a search for the claim finds nothing.
    let search = ok(
        &gateway,
        "memory.search",
        json!({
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
    );
    assert!(
        search["items"].as_array().map(|items| items.is_empty()) == Some(true),
        "a rejected review must not create items, got {search}"
    );
}

/// The revertible half: an accepted item can be forgotten (tombstoned), and
/// a forgotten item is not returned by a search.
#[test]
fn an_accepted_proposal_is_revertible_via_forget() {
    let gateway = rig();
    seed(&gateway, "session-revert", &transcript());
    let llm: Arc<dyn LlmProvider> = Arc::new(ExtractionLlm::new("scripted-extractor"));
    let report = evolve(
        &gateway,
        context(),
        Arc::clone(&llm),
        &ukma_bot::EvolveOptions {
            session_id: "session-revert".into(),
            transcript: transcript(),
            candidate: None,
            review: ukma_bot::Review::Approve,
        },
    )
    .expect("the evolution pass succeeds");
    let applied = report.review.as_ref().expect("the review ran")["applied"]
        .as_array()
        .expect("applied list")
        .clone();
    assert!(!applied.is_empty());
    let row = &applied[0];
    let item_id = row["item_id"].as_str().expect("item id");
    let etag = row["etag"].as_str().expect("item etag");

    // Forget it (a named, evidence-bearing deletion).
    // The first proposal of the scripted LLM is semantic.
    ok(
        &gateway,
        "memory.forget",
        json!({
            "memory": {
                "id": item_id,
                "kind": "semantic",
                "revision": etag
            },
            "reason": "the review reverted the accepted proposal",
            "expected_etag": etag
        }),
    );

    // A search for the claim finds nothing: the item is tombstoned.
    let search = ok(
        &gateway,
        "memory.search",
        json!({
            "query": {
                "query": "the upload step requires a retry with backoff",
                "kinds": [],
                "max_results": 5,
                "detail": "summary",
                "max_tokens": 1024,
                "rerank": "off",
                "plan": false
            }
        }),
    );
    let items = search["items"].as_array().cloned().unwrap_or_default();
    assert!(
        items
            .iter()
            .all(|item| item["reference"]["id"].as_str() != Some(item_id)),
        "a forgotten item must not be returned, got {search}"
    );
}

/// The honest zero: with an unavailable LLM there is no model in the
/// loop, so the extraction is skipped (zero memories, zero LLM calls) — the
/// report says so, and the procedure chain still runs when a candidate
/// was given.
#[test]
fn an_unavailable_llm_reports_honest_zero_memories() {
    let gateway = rig();
    seed(&gateway, "session-honest", &transcript());
    let llm: Arc<dyn LlmProvider> = Arc::new(ExtractionLlm::offline());
    let report = evolve(
        &gateway,
        context(),
        Arc::clone(&llm),
        &ukma_bot::EvolveOptions {
            session_id: "session-honest".into(),
            transcript: transcript(),
            candidate: Some(candidate()),
            review: ukma_bot::Review::Approve,
        },
    )
    .expect("the evolution pass succeeds even when the LLM is offline");

    assert_eq!(report.extracted_count, 0, "no memories, no fabrication");
    assert_eq!(
        report.llm_calls, 0,
        "no LLM calls when the provider is offline"
    );
    assert!(
        report.extraction.is_none(),
        "nothing extracted, nothing recorded (the honest zero)"
    );
    assert!(report.review.is_none());
    assert_eq!(
        report.disclosure["llm_available"], false,
        "the disclosure must name the absence"
    );
    // The procedure chain is independent of the extraction: it still ran.
    assert!(report.procedure.is_some());
    assert_eq!(report.procedure.as_ref().unwrap()["state"], "active");
}

/// The disclosure block refuses the autonomous multi-step claim, whatever the
/// provider (the ADR-082 boundary, pinned).
#[test]
fn the_disclosure_refuses_the_autonomous_multi_step_claim() {
    let gateway = rig();
    seed(&gateway, "session-boundary", &transcript());
    let llm: Arc<dyn LlmProvider> = Arc::new(ExtractionLlm::new("scripted-extractor"));
    let report = evolve(
        &gateway,
        context(),
        llm,
        &ukma_bot::EvolveOptions {
            session_id: "session-boundary".into(),
            transcript: transcript(),
            candidate: None,
            review: ukma_bot::Review::Approve,
        },
    )
    .expect("the evolution pass succeeds");
    let not_measured = report.disclosure["does_not_measure"]
        .as_array()
        .unwrap()
        .iter()
        .map(Value::as_str)
        .collect::<Vec<_>>();
    assert!(
        not_measured.contains(&Some("autonomous multi-step agency")),
        "the disclosure must refuse the autonomous multi-step claim, got {:?}",
        report.disclosure
    );
}
