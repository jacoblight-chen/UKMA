//! The chat harness (ADR-082 §"The bot", ADR-076, INV-13).
//!
//! One turn is exactly one context assembly plus one LLM call through the
//! intelligence-core LLM port. Context assembly is `memory.search`
//! (always) plus `code.get_ai_context` (when the caller names a target,
//! best-effort: a failure is named in the report, never fatal). Offline,
//! the reply degrades to retrieval-only with an explicit marker — never a
//! silent degrade. The disclosure block is mandatory on every reply.

use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};

use intelligence_core::llm_provider::{ChatMessage, LlmProvider};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use ukma_contracts::{RequestContext, RequestEnvelope, ResponseEnvelope, ResponseStatus};
use ukma_mcp::Gateway;

/// One turn of the conversation as the harness holds it. The session
/// record keeps digests; ADR-064's default retention redacts the bodies
/// from the view, so the evolution loop runs over the transcript the bot
/// itself holds, never by re-reading bodies back from the session.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Turn {
    /// `user` or `assistant`.
    pub role: String,
    /// The turn body.
    pub text: String,
}

/// The optional code-context channel of one turn.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CodeContextSpec {
    /// The repository the request is bound to.
    pub repository_id: String,
    /// A commit SHA or a registered alias such as `@cwd`.
    pub revision: String,
    /// The symbols to build the context around.
    pub target_refs: Vec<String>,
    /// `explain` | `modify` | `debug` | `test` (the ContextIntent token).
    pub intent: String,
}

/// One chat turn (INV-13: one context assembly + one LLM call, nothing else).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatOptions {
    /// The session the turn is appended to (auto-created on first append).
    pub session_id: String,
    /// The user query.
    pub query: String,
    /// The code context, when the caller names a target.
    pub code: Option<CodeContextSpec>,
}

/// How the reply was produced — the disclosure's `reader` field.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "via")]
pub enum Via {
    /// One context assembly plus one LLM call, through the LLM port.
    Llm {
        /// The provider's stable identifier.
        model_id: String,
    },
    /// The provider was unavailable: a retrieval-only reply with an
    /// explicit marker (ADR-082 — never a silent degrade).
    RetrievalOnly {
        /// The unavailable provider's identifier.
        provider: String,
        /// Why it was unavailable, as the provider stated it.
        reason: String,
    },
}

/// The state of the code-context channel for one turn.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "code")]
pub enum CodeStatus {
    /// `code.get_ai_context` was not requested.
    NotRequested,
    /// Assembled within the token budget.
    Assembled {
        /// Estimated tokens across the sections.
        token_total: u32,
    },
    /// Requested but failed — the gateway's code, named.
    Unavailable {
        /// The error code the gateway returned.
        error_code: String,
    },
}

/// A failed operation, named (the operation, the gateway's code, the detail).
#[derive(Debug, Clone)]
pub struct BotError {
    /// The operation that failed.
    pub operation: String,
    /// The gateway's error code.
    pub code: String,
    /// The safe message.
    pub detail: String,
}

impl std::fmt::Display for BotError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {} ({})", self.operation, self.code, self.detail)
    }
}

impl std::error::Error for BotError {}

impl BotError {
    /// Build from a gateway error.
    pub fn from_gateway(operation: &str, code: String, detail: String) -> Self {
        Self {
            operation: operation.to_string(),
            code,
            detail,
        }
    }
}

/// A client of the published envelope (ADR-076): the same request shape the
/// CLI, the MCP server and the REST server build, dispatched through the
/// same gateway.
pub struct EnvelopeClient<'a> {
    gateway: &'a Gateway,
    context: RequestContext,
    seq: AtomicU64,
}

impl<'a> EnvelopeClient<'a> {
    /// Bind the client to a gateway and the caller's context.
    pub fn new(gateway: &'a Gateway, context: RequestContext) -> Self {
        Self {
            gateway,
            context,
            seq: AtomicU64::new(1),
        }
    }

    /// The caller's context (its identity and the granted scopes).
    pub fn context(&self) -> &RequestContext {
        &self.context
    }

    /// Dispatch one operation. A derived idempotency key is filled when the
    /// context has none (so unrelated calls never collide); a placeholder
    /// `expected_etag` satisfies the gateway's concurrency precondition
    /// where the domain payload carries no etag of its own (the procedure
    /// ops carry the real etag in their payload, and the placeholder is
    /// honest beside it).
    pub fn call(&self, operation: &str, input: Value) -> Result<Value, BotError> {
        let mut context = self.context.clone();
        if context.idempotency_key.is_none() {
            let sequence = self.seq.fetch_add(1, Ordering::Relaxed);
            context.idempotency_key = Some(format!("bot:{operation}:{sequence}"));
        }
        if context.expected_etag.is_none() {
            context.expected_etag = Some("\"auto-etag\"".to_string());
        }
        let response: ResponseEnvelope<Value> = self.gateway.dispatch(RequestEnvelope {
            api_version: "1".into(),
            operation: operation.into(),
            context,
            input,
        });
        match response.status {
            ResponseStatus::Ok | ResponseStatus::Partial => {
                Ok(response.data.unwrap_or(Value::Null))
            }
            ResponseStatus::Error => {
                let error = response.error.as_ref().ok_or_else(|| {
                    BotError::from_gateway(
                        operation,
                        "INTERNAL".to_string(),
                        "an error with no detail".to_string(),
                    )
                })?;
                Err(BotError::from_gateway(
                    operation,
                    error.code.clone(),
                    error.safe_message.clone(),
                ))
            }
        }
    }
}

/// The bot: a chat harness over the published envelope, with the LLM
/// reached only through the intelligence-core LLM port.
pub struct Bot<'a> {
    client: EnvelopeClient<'a>,
    llm: Arc<dyn LlmProvider>,
}

impl<'a> Bot<'a> {
    /// Bind the bot to a gateway, the caller's context and the LLM.
    pub fn new(gateway: &'a Gateway, context: RequestContext, llm: Arc<dyn LlmProvider>) -> Self {
        Self {
            client: EnvelopeClient::new(gateway, context),
            llm,
        }
    }

    /// The envelope client (the evolution loop uses it directly).
    pub fn client(&self) -> &EnvelopeClient<'a> {
        &self.client
    }

    /// The LLM port.
    pub fn llm(&self) -> &Arc<dyn LlmProvider> {
        &self.llm
    }

    /// One turn (INV-13): session append -> context assembly
    /// (`memory.search`, plus `code.get_ai_context` when named) -> one LLM
    /// call through the LLM port -> reply. Offline, the reply degrades to
    /// retrieval-only with an explicit marker.
    pub fn chat(&self, options: &ChatOptions) -> Result<BotReply, BotError> {
        // 1. The user turn (the session is auto-created on first append).
        let user_receipt = self.client.call(
            "memory.session_append",
            json!({
                "session_id": options.session_id,
                "role": "user",
                "text": options.query,
            }),
        )?;
        let user_turn_index = user_receipt["index"].as_u64().unwrap_or(0) as u32;

        // 2. Context assembly: the memory channel (always) and the code
        //    channel (best-effort, when named).
        let search = self.client.call(
            "memory.search",
            json!({
                "query": {
                    "query": options.query,
                    "kinds": [],
                    "max_results": 5,
                    "detail": "summary",
                    "max_tokens": 1024,
                    "rerank": "off",
                    "plan": false
                }
            }),
        )?;
        let hits: Vec<Value> = search["items"].as_array().cloned().unwrap_or_default();

        let code = match &options.code {
            Some(spec) => match self.client.call(
                "code.get_ai_context",
                json!({
                    "intent": spec.intent,
                    "repository_id": spec.repository_id,
                    "revision": spec.revision,
                    "target_refs": spec.target_refs,
                    "max_tokens": 1024
                }),
            ) {
                Ok(result) => CodeStatus::Assembled {
                    token_total: result["token_total"].as_u64().unwrap_or(0) as u32,
                },
                Err(error) => CodeStatus::Unavailable {
                    error_code: error.code,
                },
            },
            None => CodeStatus::NotRequested,
        };

        // 3. The reply: one LLM call — or the explicit retrieval-only
        //    degrade when the provider is unavailable (never silent).
        let (reply, via) = if self.llm.available() {
            let context_text = render_context(&hits, &code);
            let messages = vec![
                ChatMessage::system(
                    "You are the UKMA assistant. Answer from the provided context; \
                     when the context is empty, say so.",
                ),
                ChatMessage::user(format!("{}\n\nQuery: {}", context_text, options.query)),
            ];
            let response = self
                .llm
                .chat(messages.as_slice(), &[], None, None)
                .map_err(|error| {
                    BotError::from_gateway(
                        "llm.chat",
                        "LLM_TRANSPORT".to_string(),
                        error.to_string(),
                    )
                })?;
            (
                response.content,
                Via::Llm {
                    model_id: self.llm.id().to_string(),
                },
            )
        } else {
            let marker = format!(
                "[retrieval-only: the LLM provider `{}` is unavailable — no model in the loop] ",
                self.llm.id()
            );
            let body = if hits.is_empty() {
                "no memory matched the query".to_string()
            } else {
                hits.iter()
                    .map(|hit| {
                        hit["summary"]
                            .as_str()
                            .unwrap_or(hit["reference"]["id"].as_str().unwrap_or(""))
                    })
                    .collect::<Vec<_>>()
                    .join("; ")
            };
            (
                format!("{marker}{body}"),
                Via::RetrievalOnly {
                    provider: self.llm.id().to_string(),
                    reason: "the provider reported itself unavailable".to_string(),
                },
            )
        };

        // 4. The assistant turn (the session record is durable).
        self.client.call(
            "memory.session_append",
            json!({
                "session_id": options.session_id,
                "role": "assistant",
                "text": reply,
            }),
        )?;

        // 5. The mandatory disclosure block (ADR-082): it names the reader
        //    model — its id or its absence — and what is and is not
        //    measured (the tools/memory-eval form).
        let disclosure = json!({
            "reader": match &via {
                Via::Llm { model_id } => model_id.clone(),
                Via::RetrievalOnly { .. } => "none (retrieval-only)".to_string(),
            },
            "llm": {
                "id": self.llm.id(),
                "available": self.llm.available(),
            },
            "measures": ["one context assembly + one LLM call per turn"],
            "does_not_measure": [
                "autonomous multi-step agency",
                "long-horizon planning"
            ],
            "memory_hits": hits.len(),
            "code_context": code_token(&code),
        });

        Ok(BotReply {
            reply,
            via,
            disclosure,
            user_turn_index,
            memory_hits: hits.len(),
            code,
        })
    }

    /// `memory.session_commit` — archive the session (every turn; the
    /// harness keeps the transcript for extraction).
    pub fn commit(&self, session_id: &str) -> Result<Value, BotError> {
        self.client.call(
            "memory.session_commit",
            json!({
                "session_id": session_id,
                "retain_recent_turns": Value::Null,
                "extract": false
            }),
        )
    }
}

/// A chat turn's result.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotReply {
    /// The reply text.
    pub reply: String,
    /// How it was produced (the disclosure's reader field).
    pub via: Via,
    /// The mandatory disclosure block.
    pub disclosure: Value,
    /// The index the user turn occupies.
    pub user_turn_index: u32,
    /// How many memories the context assembly found.
    pub memory_hits: usize,
    /// The code channel's state.
    pub code: CodeStatus,
}

/// Render the context for the LLM prompt (honest: an empty channel says so).
fn render_context(hits: &[Value], code: &CodeStatus) -> String {
    let mut parts = Vec::new();
    if hits.is_empty() {
        parts.push("Memory context: (no memory matched)".to_string());
    } else {
        let mut lines = Vec::new();
        for hit in hits {
            lines.push(format!(
                "- {}: {}",
                hit["reference"]["id"].as_str().unwrap_or(""),
                hit["summary"].as_str().unwrap_or("")
            ));
        }
        parts.push(format!("Memory context:\n{}", lines.join("\n")));
    }
    match code {
        CodeStatus::NotRequested => {
            parts.push("Code context: (not requested)".to_string());
        }
        CodeStatus::Unavailable { error_code } => {
            parts.push(format!(
                "Code context: (unavailable: {error_code}) — the code channel failed and the memory channel is authoritative"
            ));
        }
        CodeStatus::Assembled { token_total } => {
            parts.push(format!("Code context: assembled ({token_total} tokens)"));
        }
    }
    parts.join("\n\n")
}

/// The code channel's disclosure token.
fn code_token(code: &CodeStatus) -> String {
    match code {
        CodeStatus::NotRequested => "not requested".to_string(),
        CodeStatus::Assembled { token_total } => format!("assembled ({token_total} tokens)"),
        CodeStatus::Unavailable { error_code } => format!("unavailable ({error_code})"),
    }
}
