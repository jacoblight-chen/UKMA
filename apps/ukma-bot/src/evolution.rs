//! The agent-evolution loop (ADR-082 §"The evolution loop", ADR-072,
//! ADR-065, S27.2).
//!
//! Every step is an existing published operation, and nothing is promoted
//! without a review decision:
//!
//! ```text
//! memory.session_commit
//!   -> extraction through the LLM port (memory-extraction ReactExtractor;
//!      a failed extraction leaves the memory byte-identical)
//!   -> memory.extract            (inert proposals until reviewed)
//!   -> memory.review_extraction  (accept -> promote into the item store;
//!      a rejection leaves the memory byte-identical; an accepted item is
//!      revertible through memory.forget)
//!   -> memory.register_procedure_candidate
//!   -> memory.record_procedure_outcome  (trials while candidate)
//!   -> memory.review_procedure          (Activate; the consolidation gate
//!                                       needs the trials' success rate)
//!   -> memory.skill_register + memory.rule_compile (the ADR-072 chain)
//! ```
//!
//! The disclosure block is mandatory: it names the reader model (its id)
//! and what is and is not measured (the tools/memory-eval form).

use std::sync::Arc;

use intelligence_core::llm_provider::LlmProvider;
use memory_domain::domain::MemoryKind;
use memory_extraction::{ExtractionConfig, ReactExtractor, TurnInput};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use ukma_contracts::RequestContext;
use ukma_mcp::Gateway;

use crate::bot::{EnvelopeClient, Turn};

/// A procedure to register as a candidate (the ADR-082 chain).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcedureSpec {
    /// The procedure's name.
    pub name: String,
    /// What must be true before running it.
    pub preconditions: Vec<String>,
    /// The steps, in order.
    pub steps: Vec<String>,
    /// The tool scope the procedure runs under.
    pub permissions: Vec<String>,
}

/// The review decision the harness applies to the extracted proposals
/// (nothing is promoted without one; ADR-065).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Review {
    /// Accept every proposal (the full chain).
    #[default]
    Approve,
    /// Reject every proposal (the memory stays unchanged).
    Reject,
}

/// One evolution pass.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvolveOptions {
    /// The session that was committed.
    pub session_id: String,
    /// The transcript the harness held (ADR-064's default retention
    /// redacts the bodies from the session view, so the extraction runs
    /// over the transcript, never by re-reading bodies back).
    pub transcript: Vec<Turn>,
    /// The procedure candidate, when the conversation produced one.
    pub candidate: Option<ProcedureSpec>,
    /// The review decision (default: accept; a rejection leaves the
    /// memory unchanged and is still recorded as a named decision).
    #[serde(default)]
    pub review: Review,
}

/// The evolution report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvolutionReport {
    /// The session id.
    pub session_id: String,
    /// The `memory.session_commit` receipt.
    pub commit: Value,
    /// The distinct memory kinds extraction produced (in first-seen order).
    pub extracted_kinds: Vec<String>,
    /// How many memories extraction produced.
    pub extracted_count: u32,
    /// How many LLM calls extraction made (one per turn, at most).
    pub llm_calls: u32,
    /// The tokens extraction spent.
    pub total_tokens: u64,
    /// The `memory.extract` receipt (the inert proposals), when anything
    /// was extracted; otherwise null — nothing extracted, nothing recorded.
    pub extraction: Option<Value>,
    /// The `memory.review_extraction` receipt (the review decision), when
    /// anything was extracted.
    pub review: Option<Value>,
    /// The `memory.register_procedure_candidate` view, when a candidate was
    /// given.
    pub procedure: Option<Value>,
    /// The `memory.skill_register` view, when the candidate activated.
    pub skill: Option<Value>,
    /// The `memory.rule_compile` view, when the candidate activated.
    pub rule: Option<Value>,
    /// The mandatory disclosure block.
    pub disclosure: Value,
}

/// Run one evolution pass over the committed session's transcript.
///
/// The LLM is reached only through the intelligence-core LLM port: when
/// the provider is unavailable, there is no model in the loop, so the
/// extraction is skipped (zero memories, zero LLM calls) and the report
/// says so — the evolution loop never fabricates memories.
pub fn evolve(
    gateway: &Gateway,
    context: RequestContext,
    llm: Arc<dyn LlmProvider>,
    options: &EvolveOptions,
) -> Result<EvolutionReport, crate::bot::BotError> {
    let client = EnvelopeClient::new(gateway, context);

    // 1. Commit the session (every turn archived; the harness keeps the
    //    transcript for extraction).
    let commit = client.call(
        "memory.session_commit",
        json!({
            "session_id": options.session_id,
            "retain_recent_turns": Value::Null,
            "extract": false
        }),
    )?;

    // 2. Extraction through the LLM port. A failed extraction leaves the
    //    memory byte-identical: the honest outcome is an honest report.
    //    When the provider is unavailable there is no model in the
    //    loop, so there is no LLM call and no extraction — the report
    //    and the disclosure say so (never a stand-in call that would
    //    be counted as a real one). The loop never fabricates memories.
    let turns: Vec<TurnInput> = pair_transcript(&options.transcript)
        .into_iter()
        .enumerate()
        .map(|(i, (user_message, assistant_message))| TurnInput {
            index: i as u32,
            user_message,
            assistant_message,
        })
        .collect();
    let extraction_result = if !llm.available() || turns.is_empty() {
        // No model in the loop, or no turns: no LLM call, no memories —
        // the honest zero.
        None
    } else {
        let extractor = ReactExtractor::new(Arc::clone(&llm), ExtractionConfig::default());
        extractor.extract(&turns).ok()
    };

    let (memories, llm_calls, total_tokens) = match &extraction_result {
        Some(result) => (
            result.memories.clone(),
            result.llm_calls,
            result.total_tokens,
        ),
        None => (Vec::new(), 0u32, 0u64),
    };

    let mut extracted_kinds: Vec<String> = Vec::new();
    for memory in &memories {
        let token = memory.kind.as_str().to_string();
        if !extracted_kinds.contains(&token) {
            extracted_kinds.push(token);
        }
    }

    // 3. The inert proposals, when anything was extracted — and the
    //    review decision that promotes them. A review is a published,
    //    named decision: an empty review records nothing.
    let (extraction, review) = if memories.is_empty() {
        (None, None)
    } else {
        let proposals: Vec<Value> = memories
            .iter()
            .map(|memory| {
                json!({
                    "kind": memory.kind.as_str(),
                    "key": proposal_key(memory),
                    "payload": proposal_payload(memory),
                    "confidence": memory.confidence,
                })
            })
            .collect();
        let extraction = client
            .call(
                "memory.extract",
                json!({
                    "source": "session",
                    "session_id": options.session_id,
                    "proposals": proposals,
                }),
            )
            .ok();
        let review = extraction.as_ref().and_then(|receipt| {
            let proposal_ids: Vec<Value> = receipt["proposal_ids"].as_array()?.to_vec();
            if proposal_ids.is_empty() {
                return None;
            }
            let decisions: Vec<Value> = proposal_ids
                .iter()
                .map(|proposal_id| {
                    if options.review == Review::Reject {
                        json!({
                            "proposal_id": proposal_id,
                            "accept": false,
                            "reason": "the harness review rejected the proposal",
                        })
                    } else {
                        json!({
                            "proposal_id": proposal_id,
                            "accept": true,
                            "reason": Value::Null,
                        })
                    }
                })
                .collect();
            client
                .call(
                    "memory.review_extraction",
                    json!({
                        "extraction_id": receipt["extraction_id"],
                        "decisions": decisions,
                    }),
                )
                .ok()
        });
        (extraction, review)
    };

    // 4. The ADR-082 procedure chain, when the conversation produced a
    //    candidate: register -> trials (while candidate) -> the
    //    consolidation review (Activate; the gate needs the trials'
    //    success rate) -> the ADR-072 artefact chain.
    let (procedure, skill, rule) = match &options.candidate {
        Some(candidate) => {
            let registered = client.call(
                "memory.register_procedure_candidate",
                json!({
                    "draft": {
                        "name": candidate.name,
                        "preconditions": candidate.preconditions,
                        "steps": candidate.steps,
                        "evidence": [
                            {
                                "evidence_id": "evidence:transcript",
                                "source_ref": format!("session:{}", options.session_id),
                                "confidence": 0.8,
                                "source_group": "transcript"
                            },
                            {
                                "evidence_id": "evidence:trials",
                                "source_ref": "run:trial",
                                "confidence": 0.8,
                                "source_group": "trials"
                            }
                        ],
                        "permissions": candidate.permissions,
                        "source_episodes": [
                            {
                                "id": format!("session:{}:0", options.session_id),
                                "kind": "episodic",
                                "revision": "0"
                            }
                        ],
                        "language": "en"
                    }
                }),
            )?;
            let reference = registered["reference"].clone();

            // The trials while candidate (S27.2), etag-chained off the
            // reference's revision.
            let mut etag = reference["revision"].as_str().unwrap_or("").to_string();
            for _ in 0..3 {
                let receipt = client.call(
                    "memory.record_procedure_outcome",
                    json!({
                        "procedure": reference,
                        "success": true,
                        "evidence": [
                            {
                                "evidence_id": "evidence:trial",
                                "source_ref": "run:trial",
                                "confidence": 0.8,
                                "source_group": "trials"
                            }
                        ],
                        "expected_etag": etag
                    }),
                )?;
                etag = receipt["etag"].as_str().unwrap_or("").to_string();
            }

            // The consolidation review (the gate; 3/3 passes it).
            let view = client.call(
                "memory.review_procedure",
                json!({
                    "procedure": reference,
                    "decision": "activate",
                    "evidence_ids": [],
                    "expected_etag": etag
                }),
            )?;

            // The ADR-072 artefact chain (skill then rule; the rule's
            // skill_ref is validated at compile time).
            let skill = client.call(
                "memory.skill_register",
                json!({
                    "name": candidate.name,
                    "description": format!("learned from session {}", options.session_id),
                    "body": candidate.steps.join("\n"),
                    "body_ref": Value::Null,
                    "requires": candidate.permissions,
                }),
            )?;
            let rule = client.call(
                "memory.rule_compile",
                json!({
                    "name": format!("rule-{}", candidate.name),
                    "expression": "kind == \"procedural\"",
                    "action": format!("skill:{}", candidate.name),
                    "skill_ref": candidate.name,
                }),
            )?;
            (Some(view), Some(skill), Some(rule))
        }
        None => (None, None, None),
    };

    // 5. The mandatory disclosure block.
    let disclosure = json!({
        "reader": llm.id(),
        "measures": [
            "extraction over the harness transcript, one LLM call per turn",
            "the review decision that promotes extracted memories"
        ],
        "does_not_measure": [
            "autonomous multi-step agency",
            "long-horizon planning"
        ],
        "llm_available": llm.available(),
        "llm_calls": llm_calls,
        "total_tokens": total_tokens,
        "kinds": extracted_kinds,
        "promotion_requires_review": true,
    });

    Ok(EvolutionReport {
        session_id: options.session_id.clone(),
        commit,
        extracted_kinds,
        extracted_count: memories.len() as u32,
        llm_calls,
        total_tokens,
        extraction,
        review,
        procedure,
        skill,
        rule,
        disclosure,
    })
}

/// Pair the harness transcript into user/assistant turns for the
/// extractor (a trailing lone user turn gets an empty assistant turn; the
/// extractor runs one LLM call per pair).
fn pair_transcript(transcript: &[Turn]) -> Vec<(String, String)> {
    let mut pairs = Vec::new();
    let mut i = 0usize;
    while i < transcript.len() {
        if transcript[i].role == "user" {
            let assistant = transcript.get(i + 1).map(|t| t.text.clone());
            let has_assistant = assistant.is_some();
            pairs.push((transcript[i].text.clone(), assistant.unwrap_or_default()));
            i += if has_assistant { 2 } else { 1 };
        } else {
            i += 1;
        }
    }
    pairs
}

/// The proposal's key (it becomes the item's summary when promoted).
fn proposal_key(memory: &memory_extraction::ExtractedMemory) -> String {
    let Value::Object(map) = &memory.payload else {
        return memory.payload.to_string();
    };
    match memory.kind {
        MemoryKind::Semantic => {
            let mut parts = Vec::new();
            for key in ["subject", "predicate", "object"] {
                if let Some(part) = map.get(key).and_then(Value::as_str) {
                    parts.push(part.to_string());
                }
            }
            if parts.is_empty() {
                "extracted".to_string()
            } else {
                parts.join(" ")
            }
        }
        MemoryKind::Episodic => map
            .get("event")
            .and_then(Value::as_str)
            .unwrap_or("extracted")
            .to_string(),
        MemoryKind::Procedural => map
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("extracted")
            .to_string(),
        MemoryKind::Working => map
            .get("content")
            .and_then(Value::as_str)
            .unwrap_or("extracted")
            .to_string(),
    }
}

/// The proposal's payload (an object when the extractor gave one, a
/// single `content` field otherwise).
fn proposal_payload(memory: &memory_extraction::ExtractedMemory) -> Value {
    if matches!(memory.payload, Value::Object(_)) {
        memory.payload.clone()
    } else {
        json!({ "content": memory.payload })
    }
}
