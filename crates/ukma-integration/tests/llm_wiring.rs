//! S11-S01 (ADR-090) — LLM autonomy: default model port wiring.
//!
//! Five classes + e2e:
//! 1. `configured` — wired runtime; extraction service available; capabilities wired.
//! 2. `no_env` — fail-closed: MODEL_UNAVAILABLE names the missing variable,
//!    never its value.
//! 3. `unreachable` — transport error maps to a hard error; no fake success.
//! 4. `timeout` — UKMA_LLM_TIMEOUT_SECS is parsed; a timeout surfaces as a
//!    transport-class error, never a silent fallback.
//! 5. `cross_scope` — the process-wide runtime (OnceLock): a second install
//!    is a no-op and both services share the same provider.
//!
//! e2e: extraction -> review -> consolidation job -> search finds the record.

use std::sync::{Arc, Mutex};

use intelligence_core::llm_provider::{
    ChatMessage, ChatResponse, LlmError, LlmProvider, LlmResult, ToolDefinition,
};
use memory_domain::domain::{
    DetailLevel, ExtractionProposal, ExtractionReviewDecision, MemoryQuery, ReviewExtraction,
    SearchMemory, StoreExtraction,
};
use memory_domain::jobs::JobKind;
use memory_domain::service::MemoryService;
use memory_extraction::{LlmConsolidationPort, TurnInput};
use ukma_composition::llm::{install_llm_runtime, llm_runtime, LlmRuntime};
use ukma_integration::ctx;

/// Process-wide serialisation for tests that mutate process-global state
/// (environment variables and the OnceLock runtime).
static STATE_LOCK: Mutex<()> = Mutex::new(());

fn lock_state() -> std::sync::MutexGuard<'static, ()> {
    STATE_LOCK.lock().expect("llm_wiring state lock poisoned")
}

/// Scripted provider: routes by a substring of the system message.
struct ScriptedLlm {
    table: Vec<(String, String)>,
}

impl ScriptedLlm {
    fn routing(table: Vec<(&str, &str)>) -> Self {
        Self {
            table: table
                .into_iter()
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect(),
        }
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
        let system = messages
            .iter()
            .find(|m| m.role == "system")
            .map(|m| m.content.clone())
            .unwrap_or_default();
        for (needle, reply) in &self.table {
            if system.contains(needle) {
                return Ok(ChatResponse {
                    content: reply.clone(),
                    tool_calls: Vec::new(),
                    prompt_tokens: Some(0),
                    completion_tokens: Some(0),
                });
            }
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

/// A provider whose transport always fails (unreachable / timeout classes).
struct FailingLlm;

impl LlmProvider for FailingLlm {
    fn chat(
        &self,
        _messages: &[ChatMessage],
        _tools: &[ToolDefinition],
        _max_tokens: Option<u32>,
        _temperature: Option<f32>,
    ) -> LlmResult<ChatResponse> {
        Err(LlmError::Transport {
            reason: "connection refused / request timed out".to_string(),
        })
    }
    fn available(&self) -> bool {
        true
    }
    fn id(&self) -> &str {
        "failing"
    }
}

/// Class 1: configured — the runtime is wired, the extraction service is
/// available, and the capabilities block reports `wired`.
#[test]
fn class_configured() {
    let runtime = LlmRuntime::with_provider(Arc::new(ScriptedLlm::routing(vec![(
        "memory extraction engine",
        "[]",
    )])));
    assert!(runtime.is_wired());
    assert!(runtime.extraction_service().is_ok());
    let capabilities = runtime.capabilities();
    assert_eq!(
        capabilities["status"].as_str().unwrap_or("missing"),
        "wired",
        "wired runtime must report status=wired: {capabilities}"
    );
    assert!(
        capabilities["provider"].as_str().is_some(),
        "wired block carries the provider id: {capabilities}"
    );
}

/// Class 2: no environment — fail-closed, naming the missing variable,
/// never its value.
#[test]
fn class_no_env() {
    let _guard = lock_state();
    // Isolate the config-file fallback: point `UKMA_LLM_CONFIG` at a path
    // that does not exist, so `from_env()` cannot resolve a provider from a
    // developer's local `~/.ukma/llm.json` and the test stays hermetic.
    let previous_config = std::env::var("UKMA_LLM_CONFIG");
    std::env::set_var("UKMA_LLM_CONFIG", "C:\\does-not-exist-ukma-test.json");
    for name in [
        "UKMA_LLM_BASE_URL",
        "UKMA_LLM_API_KEY",
        "UKMA_LLM_MODEL",
        "UKMA_LLM_TIMEOUT_SECS",
    ] {
        std::env::remove_var(name);
    }
    let runtime = LlmRuntime::from_env();
    assert!(!runtime.is_wired());
    let missing = runtime.missing_vars();
    assert_eq!(
        missing,
        Some(vec![
            "UKMA_LLM_BASE_URL",
            "UKMA_LLM_API_KEY",
            "UKMA_LLM_MODEL"
        ])
    );
    let error = runtime
        .extraction_service()
        .err()
        .expect("unwired must fail closed");
    let message = error.to_string();
    assert_eq!(
        error.code(),
        "MODEL_UNAVAILABLE",
        "unwired surfaces MODEL_UNAVAILABLE: {message}"
    );
    assert!(
        message.contains("UKMA_LLM_BASE_URL"),
        "names the missing variable: {message}"
    );
    assert!(
        !message.contains("sk-"),
        "never includes credential material: {message}"
    );
    match previous_config {
        Ok(value) => std::env::set_var("UKMA_LLM_CONFIG", value),
        Err(_) => std::env::remove_var("UKMA_LLM_CONFIG"),
    }
}

/// Class 3: unreachable — transport errors map to hard errors; no fake
/// success, no silent fallback.
#[test]
fn class_unreachable() {
    let provider: Arc<dyn LlmProvider> = Arc::new(FailingLlm);
    let service = MemoryService::new()
        .with_consolidation(Arc::new(LlmConsolidationPort::new(Arc::clone(&provider))));
    let ctx = ctx();
    // Two large redundant records so the job has candidates.
    let large = "redundant fact ".repeat(90);
    store_one(&service, &ctx, "fact-alpha", &large);
    store_one(&service, &ctx, "fact-beta", &large);
    let error = match service.run_maintenance(JobKind::Consolidation, 1_700_000_000) {
        Err(error) => error,
        Ok(_) => panic!("transport failure must fail the job, never succeed"),
    };
    assert_eq!(
        error.code(),
        "EXTRACTION_FAILED",
        "transport maps to EXTRACTION_FAILED: {error}"
    );
}

/// Class 4: timeout — the timeout is configurable and a timeout surfaces as
/// a transport-class error.
#[test]
fn class_timeout() {
    let _guard = lock_state();
    std::env::set_var("UKMA_LLM_BASE_URL", "http://127.0.0.1:9/v1");
    std::env::set_var("UKMA_LLM_API_KEY", "sk-test-timeout");
    std::env::set_var("UKMA_LLM_MODEL", "test-model");
    std::env::set_var("UKMA_LLM_TIMEOUT_SECS", "1");
    let runtime = LlmRuntime::from_env();
    assert_eq!(
        runtime.timeout_secs(),
        1,
        "UKMA_LLM_TIMEOUT_SECS=1 must be parsed"
    );
    std::env::remove_var("UKMA_LLM_TIMEOUT_SECS");

    // A provider that times out is a transport-class failure.
    let provider: Arc<dyn LlmProvider> = Arc::new(FailingLlm);
    let service = MemoryService::new()
        .with_consolidation(Arc::new(LlmConsolidationPort::new(Arc::clone(&provider))));
    let ctx = ctx();
    let large = "timed out fact ".repeat(90);
    store_one(&service, &ctx, "timeout-a", &large);
    store_one(&service, &ctx, "timeout-b", &large);
    let error = match service.run_maintenance(JobKind::Consolidation, 1_700_000_000) {
        Err(error) => error,
        Ok(_) => panic!("timeout must fail the job"),
    };
    assert_eq!(
        error.code(),
        "EXTRACTION_FAILED",
        "timeout maps to EXTRACTION_FAILED: {error}"
    );
    for name in [
        "UKMA_LLM_BASE_URL",
        "UKMA_LLM_API_KEY",
        "UKMA_LLM_MODEL",
        "UKMA_LLM_TIMEOUT_SECS",
    ] {
        std::env::remove_var(name);
    }
}

/// Class 5: cross-scope — the process-wide runtime is installed once; a
/// second install is a no-op and both services share the same provider.
#[test]
fn class_cross_scope() {
    let _guard = lock_state();
    let first: Arc<dyn LlmProvider> = Arc::new(ScriptedLlm::routing(vec![(
        "memory extraction engine",
        "[]",
    )]));
    install_llm_runtime(LlmRuntime::with_provider(Arc::clone(&first)));
    // Second install must be a no-op.
    install_llm_runtime(LlmRuntime::with_provider(Arc::new(ScriptedLlm::routing(
        vec![],
    ))));
    let runtime = llm_runtime();
    assert!(
        Arc::ptr_eq(&runtime.provider().expect("runtime wired"), &first),
        "second install is a no-op: the first provider stays installed"
    );
    // Both services built from the runtime share the provider.
    let a = MemoryService::new().with_consolidation(Arc::new(LlmConsolidationPort::new(
        runtime.provider().expect("wired"),
    )));
    let b = MemoryService::new().with_consolidation(Arc::new(LlmConsolidationPort::new(
        runtime.provider().expect("wired"),
    )));
    let _ = (&a, &b); // both share the same Arc (checked above via ptr_eq)
}

/// e2e: extraction -> review -> consolidation -> search finds the record.
///
/// The service is built directly around the shared provider (the same
/// `LlmConsolidationPort` the composition root attaches); the process-wide
/// OnceLock itself is covered by `class_cross_scope`, so this test stays
/// deterministic under parallel test execution.
#[test]
fn e2e_extraction_review_consolidation_search() {
    // The extracted content is large and redundant so the promoted record
    // becomes an entropy candidate alongside the second record.
    let large = "the build uses sqlite for storage ".repeat(45);
    let extraction_reply = format!(
        "[{{\"kind\":\"semantic\",\"confidence\":0.9,\"payload\":\
         {{\"subject\":\"build uses sqlite\",\"content\":\"{large}\"}}}}]"
    );
    let provider: Arc<dyn LlmProvider> = Arc::new(ScriptedLlm {
        table: vec![
            ("memory extraction engine".to_string(), extraction_reply),
            // consolidation: group both candidates
            (
                "consolidate".to_string(),
                r#"{"groups":[[1,2]]}"#.to_string(),
            ),
        ],
    });
    // One runtime serves both the extraction service and the port.
    let runtime = LlmRuntime::with_provider(Arc::clone(&provider));
    let service = MemoryService::new()
        .with_consolidation(Arc::new(LlmConsolidationPort::new(Arc::clone(&provider))));

    let ctx = ctx();

    // 1. Extraction through the wired runtime.
    let outcome = runtime
        .extraction_service()
        .expect("wired runtime has an extraction service")
        .extract(&[TurnInput {
            index: 0,
            user_message: "which database does the build use?".to_string(),
            assistant_message: "the build uses sqlite for storage".to_string(),
        }])
        .expect("scripted extraction succeeds");
    assert_eq!(outcome.proposals.len(), 1, "one proposal extracted");

    // 2. Store + review (promote) the proposal into memory.
    let proposal = &outcome.proposals[0];
    let store = StoreExtraction {
        source: "session".to_string(),
        session_id: Some("session-s".to_string()),
        proposals: vec![ExtractionProposal {
            kind: proposal.kind.as_str().to_string(),
            key: proposal.key.clone(),
            payload: proposal.payload.as_object().cloned().unwrap_or_else(|| {
                let mut map = serde_json::Map::new();
                map.insert("content".to_string(), proposal.payload.clone());
                map
            }),
            confidence: proposal.confidence,
            translation: None,
        }],
    };
    let receipt = service
        .store_extraction(&ctx, &store)
        .expect("store_extraction");
    let review = ReviewExtraction {
        extraction_id: receipt.extraction_id.clone(),
        decisions: receipt
            .proposal_ids
            .iter()
            .map(|id| ExtractionReviewDecision {
                proposal_id: id.clone(),
                accept: true,
                reason: None,
            })
            .collect(),
    };
    let review_receipt = service
        .review_extraction(&ctx, &review)
        .expect("review_extraction");
    assert_eq!(review_receipt.accepted, 1, "proposal promoted");

    // 3. A second, large redundant record (different key, same fact) so the
    //    consolidation job has two candidates to pass to the port.
    let large = "the build uses sqlite for storage ".repeat(45);
    store_one(&service, &ctx, "build sqlite usage note", &large);

    // 4. Consolidation job through the wired port.
    let report = service
        .run_maintenance(JobKind::Consolidation, 1_700_000_000)
        .expect("consolidation job succeeds");
    assert!(
        report.touched >= 1,
        "scripted port grouped the candidates: {}",
        report.summary
    );
    // 5. Search finds the stored record.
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
        "search finds the stored record: {}",
        serde_json::to_string(&page).unwrap_or_default()
    );
}

/// Store one promoted record directly (store + review in one helper).
fn store_one(
    service: &MemoryService,
    ctx: &ukma_contracts::RequestContext,
    key: &str,
    content: &str,
) {
    let store = StoreExtraction {
        source: "manual".to_string(),
        session_id: None,
        proposals: vec![ExtractionProposal {
            kind: "semantic".to_string(),
            key: key.to_string(),
            payload: serde_json::json!({
                "subject": key,
                "content": content,
            })
            .as_object()
            .cloned()
            .expect("json object"),
            confidence: 0.9,
            translation: None,
        }],
    };
    let receipt = service
        .store_extraction(ctx, &store)
        .expect("store_extraction");
    let review = ReviewExtraction {
        extraction_id: receipt.extraction_id.clone(),
        decisions: receipt
            .proposal_ids
            .iter()
            .map(|id| ExtractionReviewDecision {
                proposal_id: id.clone(),
                accept: true,
                reason: None,
            })
            .collect(),
    };
    service
        .review_extraction(ctx, &review)
        .expect("review_extraction");
}
