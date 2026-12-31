//! A chat agent that binds recall, model, and capture into one turn
//! (`ov chat` / VikingBot equivalent).
//!
//! A [`ChatAgent`] is the conversational surface over the memory system:
//! each turn
//!
//! 1. **recalls** relevant memories for the user message (server-side,
//!    through [`UkmaAgentHook`]);
//! 2. **describes** any attached images with a vision-language model when
//!    one is wired (honest "unavailable" note otherwise);
//! 3. runs a **bounded model loop** — the model may call the
//!    `search_memory` tool; the result is fed back as a text message, and
//!    the loop is capped so a misbehaving model cannot run unbounded;
//! 4. **captures** the user + assistant turn into the session
//!    (durable via the commit/extract path downstream).
//!
//! The agent keeps an in-process conversation buffer (the last N messages)
//! so multi-turn context works even though session turn bodies are
//! redacted by default (ADR-069). The durable record lives in the session.
//!
//! Fail-closed throughout: an unavailable model is an honest error; an
//! unavailable VLM is an honest note, never silent.

use std::sync::Arc;

use intelligence_core::agent_hook::AgentHook;
use intelligence_core::llm_provider::{
    ChatMessage, ChatResponse, LlmError, LlmProvider, ToolCall, ToolDefinition,
};
use intelligence_core::vlm_provider::{VlmImage, VlmProvider};
use memory_domain::domain::{DetailLevel, MemoryError, MemoryQuery, SearchMemory};
use memory_domain::service::MemoryService;
use ukma_contracts::RequestContext;

use crate::agent_hook::UkmaAgentHook;

/// The default cap on the in-process conversation buffer (messages).
const DEFAULT_MAX_HISTORY: usize = 20;
/// The default cap on model tool-call rounds per turn.
const DEFAULT_MAX_TOOL_ROUNDS: usize = 4;
/// Cap on the recalled context block injected into the user message.
const MAX_CONTEXT_CHARS: usize = 4_000;

/// The default system prompt for the chat agent.
const DEFAULT_SYSTEM_PROMPT: &str = "You are an assistant with long-term memory. Use the \
provided memory context and the search_memory tool to ground answers. Be concise and \
cite recalled memories where they shape the answer.";

/// An error from the chat agent turn.
#[derive(Debug)]
pub enum ChatAgentError {
    /// The model could not be reached or produced nothing.
    Llm(LlmError),
    /// The model is not available (unwired runtime).
    ModelUnavailable,
    /// A tool call referenced an unknown tool.
    UnknownTool(String),
    /// The session could not be read/written.
    Session(MemoryError),
}

impl std::fmt::Display for ChatAgentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Llm(e) => write!(f, "llm error: {e}"),
            Self::ModelUnavailable => write!(f, "model unavailable"),
            Self::UnknownTool(t) => write!(f, "unknown tool `{t}`"),
            Self::Session(e) => write!(f, "session error: {e}"),
        }
    }
}

impl std::error::Error for ChatAgentError {}

impl From<MemoryError> for ChatAgentError {
    fn from(error: MemoryError) -> Self {
        Self::Session(error)
    }
}

/// The outcome of one agent turn.
#[derive(Debug, Clone, Default)]
pub struct ChatTurnResult {
    /// The final assistant text.
    pub response: String,
    /// The number of tool calls the model made across the loop.
    pub tool_calls: usize,
    /// The number of memories injected into the prompt for this turn.
    pub injected_memories: usize,
    /// Honest, non-fatal notes (e.g. "VLM unavailable; image not described").
    pub warnings: Vec<String>,
}

/// A conversation turn bound to a session.
pub struct ChatAgent {
    service: Arc<MemoryService>,
    search_context: RequestContext,
    hook: UkmaAgentHook,
    llm: Arc<dyn LlmProvider>,
    vlm: Option<Arc<dyn VlmProvider>>,
    system_prompt: String,
    max_tool_rounds: usize,
    max_history: usize,
    history: Vec<ChatMessage>,
}

impl ChatAgent {
    /// Bind the agent to a service, a search context, a model, and an
    /// optional VLM. The agent derives its own hook from the service and
    /// context, and pre-binds the session id from the context.
    pub fn new(
        service: Arc<MemoryService>,
        search_context: RequestContext,
        llm: Arc<dyn LlmProvider>,
        vlm: Option<Arc<dyn VlmProvider>>,
    ) -> Self {
        let session_id = search_context.scope.session_id.clone().unwrap_or_default();
        let hook = UkmaAgentHook::new(service.clone(), search_context.clone())
            .with_session(session_id.clone());
        let mut search_context = search_context;
        search_context.scope.session_id = Some(session_id);
        Self {
            service,
            search_context,
            hook,
            llm,
            vlm,
            system_prompt: DEFAULT_SYSTEM_PROMPT.to_string(),
            max_tool_rounds: DEFAULT_MAX_TOOL_ROUNDS,
            max_history: DEFAULT_MAX_HISTORY,
            history: Vec::new(),
        }
    }

    /// OP-D3 (2026-12-31): no caller in this workspace (`scripts/audit/dead_public.py`).
    /// Kept as public surface — a `ChatAgent` builder setter; removing it is an API-change
    /// decision, recorded in `docs/UKMA_L0-L5_Optimization_Plan.md`.
    /// Override the system prompt.
    pub fn with_system_prompt(mut self, prompt: impl Into<String>) -> Self {
        self.system_prompt = prompt.into();
        self
    }

    /// OP-D3 (2026-12-31): no caller in this workspace (`scripts/audit/dead_public.py`).
    /// Kept as public surface — a `ChatAgent` builder setter; removing it is an API-change
    /// decision, recorded in `docs/UKMA_L0-L5_Optimization_Plan.md`.
    /// Cap the model tool-call rounds per turn.
    pub fn with_max_tool_rounds(mut self, rounds: usize) -> Self {
        self.max_tool_rounds = rounds.max(1);
        self
    }

    /// Cap the in-process conversation buffer size.
    pub fn with_max_history(mut self, messages: usize) -> Self {
        self.max_history = messages.max(2);
        self
    }

    /// Run one turn.
    ///
    /// Returns the final assistant text plus honest stats. The turn always
    /// appends exactly the user message and the produced (or degraded)
    /// assistant text to the session.
    pub fn turn(
        &mut self,
        user_message: &str,
        images: &[VlmImage],
    ) -> Result<ChatTurnResult, ChatAgentError> {
        if !self.llm.available() {
            return Err(ChatAgentError::ModelUnavailable);
        }
        let mut warnings: Vec<String> = Vec::new();

        // 1. Recall (server-side) through the hook.
        let recall = self.hook.on_turn_start(user_message);
        let memories = recall
            .as_ref()
            .map(|c| c.memories.clone())
            .unwrap_or_default();
        let injected = memories.len();

        // 2. Multimodal: describe images with the VLM when wired.
        let mut image_block = String::new();
        if !images.is_empty() {
            match &self.vlm {
                Some(vlm) if vlm.available() => {
                    for (i, image) in images.iter().enumerate() {
                        match vlm
                            .describe(image, "Describe this image concisely for an AI assistant.")
                        {
                            Ok(desc) if !desc.is_empty() => {
                                image_block.push_str(&format!("[image {i}: {desc}]\n"))
                            }
                            Ok(_) => {}
                            Err(e) => warnings.push(format!("image {i} describe failed: {e}")),
                        }
                    }
                }
                _ => {
                    warnings.push("VLM unavailable; attached images were not described".to_string())
                }
            }
        }

        // 3. Build the message list: system + history + user (context + message).
        let mut user_content = String::new();
        let context = self.render_context(&memories);
        if !context.is_empty() {
            user_content.push_str("Relevant memory context:\n");
            user_content.push_str(&context);
            user_content.push('\n');
        }
        if !image_block.is_empty() {
            user_content.push_str(&image_block);
            user_content.push('\n');
        }
        user_content.push_str(user_message);

        let mut messages: Vec<ChatMessage> = Vec::new();
        messages.push(ChatMessage::system(&self.system_prompt));
        messages.extend(self.history.iter().cloned());
        messages.push(ChatMessage::user(&user_content));

        let tools = self.search_tool();

        // 4. Bounded model loop.
        let mut tool_total = 0usize;
        let mut final_text = String::new();
        let mut reached_final = false;
        for _ in 0..self.max_tool_rounds {
            let resp: ChatResponse = self
                .llm
                .chat(&messages, &tools, Some(2_048), Some(0.4))
                .map_err(ChatAgentError::Llm)?;
            if resp.tool_calls.is_empty() {
                final_text = resp.content;
                reached_final = true;
                break;
            }
            tool_total += resp.tool_calls.len();
            let mut tool_notes = String::new();
            for tc in &resp.tool_calls {
                match self.execute_tool(tc) {
                    Ok(out) => tool_notes.push_str(&format!("Tool {} returned: {out}\n", tc.name)),
                    Err(e) => tool_notes.push_str(&format!("Tool {} failed: {e}\n", tc.name)),
                }
            }
            if !tool_notes.is_empty() {
                messages.push(ChatMessage::system(&tool_notes));
            }
        }
        if !reached_final {
            warnings.push(format!(
                "tool loop hit the {}-round cap; using a degraded note",
                self.max_tool_rounds
            ));
            final_text =
                "I reached the tool-call limit before finishing; please retry.".to_string();
        }

        // 5. Capture (user + assistant) and grow the in-process history.
        self.hook.on_turn_end(user_message, &final_text);
        self.history.push(ChatMessage::user(&user_content));
        self.history.push(ChatMessage::assistant(&final_text));
        while self.history.len() > self.max_history {
            self.history.remove(0);
        }

        Ok(ChatTurnResult {
            response: final_text,
            tool_calls: tool_total,
            injected_memories: injected,
            warnings,
        })
    }

    fn render_context(&self, memories: &[String]) -> String {
        let mut out = String::new();
        for m in memories {
            if out.len() >= MAX_CONTEXT_CHARS {
                break;
            }
            out.push_str("- ");
            out.push_str(m);
            out.push('\n');
        }
        out.truncate(MAX_CONTEXT_CHARS);
        out
    }

    fn search_tool(&self) -> Vec<ToolDefinition> {
        vec![ToolDefinition {
            name: "search_memory".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "description": "Search long-term memory. Argument `query` (string) is the search text.",
                "properties": {
                    "query": { "type": "string", "description": "The search text." }
                },
                "required": ["query"]
            }),
        }]
    }

    fn execute_tool(&self, tc: &ToolCall) -> Result<String, ChatAgentError> {
        match tc.name.as_str() {
            "search_memory" => {
                let query = tc
                    .arguments
                    .get("query")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let request = SearchMemory {
                    query: MemoryQuery {
                        query,
                        kinds: Vec::new(),
                        language: None,
                        after: None,
                        before: None,
                        min_trust: None,
                        max_results: 5,
                        detail: DetailLevel::Summary,
                        max_tokens: 2_000,
                        rerank: None,
                        namespaces: Vec::new(),
                        plan: true,
                        tenant_wide: false,
                    },
                };
                let page = self.service.search(&self.search_context, &request)?;
                let lines: Vec<String> = page
                    .items
                    .iter()
                    .map(|view| {
                        format!(
                            "- [{}] {}",
                            view.kind.as_str(),
                            view.summary.as_deref().unwrap_or("…")
                        )
                    })
                    .collect();
                if lines.is_empty() {
                    Ok("(no memories matched)".to_string())
                } else {
                    Ok(lines.join("\n"))
                }
            }
            other => Err(ChatAgentError::UnknownTool(other.to_string())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_hook::hook_context;
    use memory_domain::domain::{
        EpisodeInput, EpisodeOutcome, EpisodeType, GetSession, StoreEpisode,
    };

    const TENANT: &str = "tenant-chat";
    const PROJECT: &str = "project-chat";
    const AGENT: &str = "agent-chat";
    const SESSION: &str = "session-chat";

    fn service() -> Arc<MemoryService> {
        Arc::new(MemoryService::new())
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

    /// An LLM that reports `available() == false` (an unwired runtime).
    struct UnavailableLlm;

    impl LlmProvider for UnavailableLlm {
        fn chat(
            &self,
            _messages: &[ChatMessage],
            _tools: &[ToolDefinition],
            _max_tokens: Option<u32>,
            _temperature: Option<f32>,
        ) -> Result<ChatResponse, LlmError> {
            Err(LlmError::Unavailable {
                reason: "not wired".into(),
            })
        }
        fn available(&self) -> bool {
            false
        }
        fn id(&self) -> &str {
            "unavailable-llm"
        }
    }

    /// A scripted LLM: returns a `search_memory` tool call on the first
    /// invocation, then a final answer on the second.
    struct TwoStepLlm {
        calls: std::sync::Mutex<usize>,
    }

    impl TwoStepLlm {
        fn new() -> Self {
            Self {
                calls: std::sync::Mutex::new(0),
            }
        }
    }

    impl LlmProvider for TwoStepLlm {
        fn chat(
            &self,
            _messages: &[ChatMessage],
            _tools: &[ToolDefinition],
            _max_tokens: Option<u32>,
            _temperature: Option<f32>,
        ) -> Result<ChatResponse, LlmError> {
            let mut calls = self.calls.lock().unwrap();
            *calls += 1;
            if *calls == 1 {
                Ok(ChatResponse {
                    content: String::new(),
                    tool_calls: vec![ToolCall {
                        name: "search_memory".to_string(),
                        arguments: serde_json::json!({ "query": "migration" }),
                    }],
                    prompt_tokens: Some(0),
                    completion_tokens: Some(0),
                })
            } else {
                Ok(ChatResponse {
                    content: "Done using memory.".to_string(),
                    tool_calls: Vec::new(),
                    prompt_tokens: Some(0),
                    completion_tokens: Some(0),
                })
            }
        }
        fn available(&self) -> bool {
            true
        }
        fn id(&self) -> &str {
            "two-step-llm"
        }
    }

    #[test]
    fn turn_recalls_and_captures() {
        let service = service();
        seed(
            &service,
            "idem-recall",
            "The database migration uses Flyway.",
        );
        let context = hook_context(TENANT, PROJECT, AGENT, SESSION);
        let mut agent = ChatAgent::new(
            service.clone(),
            context.clone(),
            Arc::new(intelligence_core::llm_provider::NullLlm::new("ok")),
            None,
        );
        let res = agent.turn("What migration tool do we use?", &[]).unwrap();
        assert_eq!(res.injected_memories, 1, "recalled the seeded episode");
        assert_eq!(res.response, "ok", "NullLlm content");
        let view = service
            .session_get(
                &context,
                &GetSession {
                    session_id: SESSION.into(),
                    include_turns: true,
                },
            )
            .unwrap();
        assert_eq!(view.turn_count, 2, "both turns captured");
        assert!(view.turns.iter().any(|t| t.role == "user"));
        assert!(view.turns.iter().any(|t| t.role == "assistant"));
    }

    #[test]
    fn turn_runs_the_tool_loop() {
        let service = service();
        seed(&service, "idem-tool", "The migration tool is Flyway.");
        let context = hook_context(TENANT, PROJECT, AGENT, SESSION);
        let mut agent = ChatAgent::new(service.clone(), context, Arc::new(TwoStepLlm::new()), None);
        let res = agent.turn("search the migration", &[]).unwrap();
        assert_eq!(res.tool_calls, 1, "one tool call made");
        assert_eq!(
            res.response, "Done using memory.",
            "second call produced the final"
        );
    }

    #[test]
    fn turn_unwired_model_is_an_honest_error() {
        let service = service();
        let context = hook_context(TENANT, PROJECT, AGENT, SESSION);
        let mut agent = ChatAgent::new(service, context, Arc::new(UnavailableLlm), None);
        assert!(matches!(
            agent.turn("hello", &[]),
            Err(ChatAgentError::ModelUnavailable)
        ));
    }

    #[test]
    fn turn_notes_when_vlm_missing() {
        let service = service();
        let context = hook_context(TENANT, PROJECT, AGENT, SESSION);
        let mut agent = ChatAgent::new(
            service,
            context,
            Arc::new(intelligence_core::llm_provider::NullLlm::new("ok")),
            None,
        );
        let image = VlmImage::url("iVBORw0KGgo");
        let res = agent
            .turn("describe", std::slice::from_ref(&image))
            .unwrap();
        assert!(
            res.warnings.iter().any(|w| w.contains("VLM unavailable")),
            "honest VLM-unavailable note, got {:?}",
            res.warnings
        );
    }

    #[test]
    fn history_bounded() {
        let service = service();
        let context = hook_context(TENANT, PROJECT, AGENT, SESSION);
        let mut agent = ChatAgent::new(
            service,
            context,
            Arc::new(intelligence_core::llm_provider::NullLlm::new("ok")),
            None,
        )
        .with_max_history(4);
        for i in 0..6 {
            agent.turn(&format!("turn {i}"), &[]).unwrap();
        }
        assert!(agent.history.len() <= 4, "buffer bounded to max_history");
    }
}
