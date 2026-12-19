//! `ukma chat` ??the bot's chat harness (ADR-082) wired into the CLI.
//!
//! One turn is exactly one context assembly and one LLM call (INV-13).
//! Offline (no LLM configured), the reply degrades to retrieval-only
//! with an explicit marker ??never a silent degrade, and the honest
//! `none (retrieval-only)` reader. `--evolve` runs the ADR-082
//! evolution chain over the transcript the harness held (ADR-064: the
//! session view redacts bodies, so extraction never re-reads them).

use std::io::{self, BufRead, Write};
use std::sync::Arc;

use intelligence_core::llm_provider::{
    ChatMessage, ChatResponse, LlmError, LlmProvider, LlmResult, ToolDefinition,
};
use serde_json::Value;
use ukma_bot::{
    evolve, Bot, BotError, BotReply, ChatOptions, CodeContextSpec, EvolutionReport, EvolveOptions,
    Review, Turn,
};
use ukma_contracts::{Consistency, RequestContext, ScopeRef};
use ukma_mcp::Gateway;

use crate::{CliError, Options, Parsed};

/// The scopes the chat harness + evolution loop compose (all existing
/// published operations; no new public operations ??ADR-082).
pub const BOT_SCOPES: &[&str] = &[
    "memory:read",
    "memory:write",
    "memory:manage",
    "memory:forget",
    "memory:procedure_write",
    "memory:procedure_review",
    "code:read",
];

/// The honest "no LLM wired" provider: `available()` is false and
/// `chat` fails closed with `Unavailable`, so the bot degrades to
/// retrieval-only with the marker instead of silently calling nothing.
#[derive(Debug, Clone, Copy, Default)]
pub struct UnwiredLlm;

impl LlmProvider for UnwiredLlm {
    fn chat(
        &self,
        _messages: &[ChatMessage],
        _tools: &[ToolDefinition],
        _max_tokens: Option<u32>,
        _temperature: Option<f32>,
    ) -> LlmResult<ChatResponse> {
        Err(LlmError::Unavailable {
            reason: "no LLM configured (run `ukma llm-setup` or set \
                     UKMA_LLM_BASE_URL / UKMA_LLM_API_KEY / UKMA_LLM_MODEL)"
                .to_string(),
        })
    }

    fn available(&self) -> bool {
        false
    }

    fn id(&self) -> &str {
        "unwired"
    }
}

/// Resolves the LLM provider: the environment (`UKMA_LLM_*`) or the
/// `llm-setup` config file (via `LlmRuntime::from_env`), or ??when
/// neither is configured ??the honest unwired provider.
pub fn resolve_llm() -> Arc<dyn LlmProvider> {
    match ukma_composition::llm::LlmRuntime::from_env().provider() {
        Some(provider) => provider,
        None => Arc::new(UnwiredLlm),
    }
}

/// The bot's request context: the caller's tenant/project/principal,
/// the bot's scope set, and the session the conversation is pinned to.
pub fn bot_context(options: &Options, session_id: &str) -> RequestContext {
    RequestContext {
        request_id: format!("cli-chat-{session_id}"),
        trace_id: "trace-cli-chat".into(),
        scope: ScopeRef {
            tenant_id: options.tenant_id.clone(),
            project_id: options.project_id.clone(),
            repo_id: None,
            workspace_id: None,
            agent_id: Some(options.principal_id.clone()),
            session_id: Some(session_id.to_string()),
        },
        principal_id: options.principal_id.clone(),
        scopes: BOT_SCOPES.iter().map(|scope| scope.to_string()).collect(),
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    }
}

/// The code channel, when `--code` was given (`None` otherwise).
pub fn code_channel(
    repo: Option<&str>,
    revision: Option<&str>,
    symbols: &[String],
    intent: Option<&str>,
) -> Option<CodeContextSpec> {
    repo.map(|repo| CodeContextSpec {
        repository_id: repo.to_string(),
        revision: revision
            .map(str::to_string)
            .unwrap_or_else(|| "@cwd".to_string()),
        target_refs: symbols.to_vec(),
        intent: intent.unwrap_or("explain").to_string(),
    })
}

/// The `--review` decision (`approve` by default; `reject` is a named
/// rejection that leaves the memory unchanged).
pub fn review_flag(raw: &Option<String>) -> Result<Review, CliError> {
    match raw.as_deref() {
        None | Some("approve") => Ok(Review::Approve),
        Some("reject") => Ok(Review::Reject),
        Some(other) => Err(CliError::Usage(format!(
            "--review must be `approve` or `reject` (got `{other}`)"
        ))),
    }
}

/// Runs one ADR-082 evolution pass over the held transcript:
/// `memory.session_commit` + extraction + the review decision (plus the
/// procedure/skill/rule chain when a candidate was given).
pub fn run_evolve(
    gateway: &Gateway,
    llm: &Arc<dyn LlmProvider>,
    options: &Options,
    session_id: &str,
    transcript: &[Turn],
    review: Review,
) -> Result<EvolutionReport, CliError> {
    evolve(
        gateway,
        bot_context(options, session_id),
        Arc::clone(llm),
        &EvolveOptions {
            session_id: session_id.to_string(),
            transcript: transcript.to_vec(),
            candidate: None,
            review,
        },
    )
    .map_err(bot_error)
}

/// One turn's settings: the query, the optional code channel, the
/// evolution flag, and the review decision.
#[derive(Debug, Clone)]
pub struct TurnRequest {
    pub query: String,
    pub code: Option<CodeContextSpec>,
    pub evolve: bool,
    pub review: Review,
}

/// One turn's outcome: the bot's reply, the held transcript (ADR-064),
/// and the evolution report when `--evolve` ran.
#[derive(Debug, Clone)]
pub struct TurnOutcome {
    /// The bot's reply (with the mandatory disclosure).
    pub reply: BotReply,
    /// The transcript the harness held (user turn + assistant reply).
    pub transcript: Vec<Turn>,
    /// The evolution report when `--evolve` ran.
    pub evolution: Option<EvolutionReport>,
}

/// One bot turn: exactly one context assembly and one LLM call
/// (INV-13), the mandatory disclosure, and ??when `evolve` was given ??/// the ADR-082 evolution chain over the held transcript.
pub fn run_turn(
    gateway: &Gateway,
    llm: &Arc<dyn LlmProvider>,
    options: &Options,
    session_id: &str,
    request: &TurnRequest,
) -> Result<TurnOutcome, CliError> {
    let bot = Bot::new(gateway, bot_context(options, session_id), Arc::clone(llm));
    let reply = bot
        .chat(&ChatOptions {
            session_id: session_id.to_string(),
            query: request.query.clone(),
            code: request.code.clone(),
        })
        .map_err(bot_error)?;

    // ADR-064: the session view redacts the bodies; the evolution runs
    // over the transcript the harness held, never by re-reading them.
    let transcript = vec![
        Turn {
            role: "user".to_string(),
            text: request.query.clone(),
        },
        Turn {
            role: "assistant".to_string(),
            text: reply.reply.clone(),
        },
    ];

    let evolution = if request.evolve {
        Some(run_evolve(
            gateway,
            llm,
            options,
            session_id,
            &transcript,
            request.review,
        )?)
    } else {
        None
    };

    Ok(TurnOutcome {
        reply,
        transcript,
        evolution,
    })
}

/// Renders one turn's outcome: the reply, the honest via line, the
/// mandatory disclosure, and ??when `--evolve` ran ??the evolution
/// summary.
pub fn render(outcome: &TurnOutcome) -> String {
    let mut out = String::new();
    out.push_str(&outcome.reply.reply);
    if !out.ends_with('\n') {
        out.push('\n');
    }
    match &outcome.reply.via {
        ukma_bot::Via::Llm { model_id } => out.push_str(&format!("[bot] via: llm ({model_id})\n")),
        ukma_bot::Via::RetrievalOnly { provider, reason } => out.push_str(&format!(
            "[bot] via: retrieval-only ({provider}: {reason})\n"
        )),
    }
    if let Some(reader) = outcome
        .reply
        .disclosure
        .get("reader")
        .and_then(Value::as_str)
    {
        out.push_str(&format!("[bot] reader: {reader}\n"));
    }
    if let Some(hits) = outcome
        .reply
        .disclosure
        .get("memory_hits")
        .and_then(Value::as_u64)
    {
        out.push_str(&format!("[bot] memory hits: {hits}\n"));
    }
    match &outcome.reply.code {
        ukma_bot::CodeStatus::Assembled { token_total } => {
            out.push_str(&format!("[bot] code: assembled ({token_total} tokens)\n"))
        }
        ukma_bot::CodeStatus::Unavailable { error_code } => {
            out.push_str(&format!("[bot] code: unavailable ({error_code})\n"))
        }
        ukma_bot::CodeStatus::NotRequested => {}
    }
    if let Some(evolution) = &outcome.evolution {
        out.push_str(&format_evolution(evolution));
    }
    out
}

/// The evolution summary line (used by `--evolve` and the REPL's
/// `/evolve`).
pub fn format_evolution(evolution: &EvolutionReport) -> String {
    let kinds = evolution.extracted_kinds.join(", ");
    let review = match (&evolution.review, evolution.extracted_count) {
        (Some(_), _) => "review recorded".to_string(),
        (None, 0) => "no extraction (nothing to review)".to_string(),
        (None, _) => "review not recorded".to_string(),
    };
    format!(
        "[evolve] extracted {count} memories ({kinds}) in {calls} LLM call(s), \
         {tokens} tokens; review: {review}\n",
        count = evolution.extracted_count,
        calls = evolution.llm_calls,
        tokens = evolution.total_tokens,
    )
}

/// Runs `ukma chat`: a one-shot turn when a query was given, otherwise
/// a REPL (one turn per line; `/evolve` runs the evolution chain over
/// the last turn's held transcript; `/exit` or EOF ends the session).
pub fn run_chat(
    gateway: &Gateway,
    parsed: &Parsed,
    llm: Arc<dyn LlmProvider>,
) -> Result<String, CliError> {
    let options = &parsed.options;
    let code = code_channel(
        parsed.chat_code.as_deref(),
        parsed.chat_revision.as_deref(),
        &parsed.chat_symbols,
        parsed.chat_intent.as_deref(),
    );
    let review = review_flag(&parsed.chat_review)?;
    let session_id = options.session_id.clone().unwrap_or_else(|| {
        let seconds = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or(0);
        format!("cli-chat-{seconds}")
    });

    match parsed.positional.get(1).cloned() {
        Some(query) => {
            let outcome = run_turn(
                gateway,
                &llm,
                options,
                &session_id,
                &TurnRequest {
                    query,
                    code,
                    evolve: parsed.chat_evolve,
                    review,
                },
            )?;
            Ok(render(&outcome))
        }
        None => {
            eprintln!(
                "ukma chat: REPL ??one turn per line; /evolve evolves the \
                 last turn; /exit or Ctrl-D to end"
            );
            let mut output = String::new();
            let mut last_transcript: Option<Vec<Turn>> = None;
            let stdin = io::stdin();
            let mut lines = stdin.lock();
            loop {
                eprint!("ukma> ");
                let _ = io::stderr().flush();
                let mut line = String::new();
                match lines.read_line(&mut line) {
                    Ok(0) => break,
                    Ok(_) => {}
                    Err(error) => {
                        return Err(CliError::Unhandled(format!("stdin: {error}")));
                    }
                }
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                match line {
                    "/exit" | "/quit" => break,
                    "/evolve" => {
                        let transcript = last_transcript.as_ref().ok_or_else(|| {
                            CliError::Usage("/evolve needs a chat turn first".to_string())
                        })?;
                        let report =
                            run_evolve(gateway, &llm, options, &session_id, transcript, review)?;
                        output.push_str(&format_evolution(&report));
                    }
                    _ => {
                        let outcome = run_turn(
                            gateway,
                            &llm,
                            options,
                            &session_id,
                            &TurnRequest {
                                query: line.to_string(),
                                code: code.clone(),
                                evolve: false,
                                review,
                            },
                        )?;
                        output.push_str(&render(&outcome));
                        last_transcript = Some(outcome.transcript);
                    }
                }
            }
            Ok(output)
        }
    }
}

/// A gateway/bot failure is a named API failure (exit code 1).
fn bot_error(error: BotError) -> CliError {
    let message = error.to_string();
    CliError::Api {
        code: error.code,
        message,
    }
}
