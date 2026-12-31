//! LLM provider abstraction (P3-T1, §7.5).
//!
//! Defines the `LlmProvider` trait and three implementations:
//! - `OpenAiLlm`: any OpenAI-compatible chat completions endpoint.
//! - `LocalLlm`: placeholder for local inference (candle/llama.cpp).
//! - `NullLlm`: test double that returns a fixed response.

#[cfg(feature = "openai")]
use std::io::BufRead as _;

use serde::{Deserialize, Serialize};

/// A single message in a conversation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    /// Role: "system", "user", or "assistant".
    pub role: String,
    /// Message content.
    pub content: String,
}

impl ChatMessage {
    /// Create a system message.
    pub fn system(content: impl Into<String>) -> Self {
        Self {
            role: "system".into(),
            content: content.into(),
        }
    }
    /// Create a user message.
    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: "user".into(),
            content: content.into(),
        }
    }
    /// Create an assistant message.
    pub fn assistant(content: impl Into<String>) -> Self {
        Self {
            role: "assistant".into(),
            content: content.into(),
        }
    }
}

/// A tool/function definition for function-calling.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolDefinition {
    /// Function name.
    pub name: String,
    /// JSON Schema of the parameters.
    pub parameters: serde_json::Value,
}

/// A tool call requested by the model.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolCall {
    /// The tool name to invoke.
    pub name: String,
    /// Arguments as a JSON object.
    pub arguments: serde_json::Value,
}

/// The result of a chat completion.
#[derive(Debug, Clone)]
pub struct ChatResponse {
    /// The assistant's text response.
    pub content: String,
    /// Any tool calls the model requested.
    pub tool_calls: Vec<ToolCall>,
    /// Token usage (if reported by the provider).
    pub prompt_tokens: Option<u64>,
    pub completion_tokens: Option<u64>,
}

/// Error type for LLM operations.
#[derive(Debug, Clone)]
pub enum LlmError {
    /// The model/provider is not available.
    Unavailable { reason: String },
    /// The request was malformed.
    InvalidRequest { field: String, reason: String },
    /// A transport or API error.
    Transport { reason: String },
    /// The response could not be parsed.
    ParseFailure { reason: String },
}

impl std::fmt::Display for LlmError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unavailable { reason } => write!(f, "LLM unavailable: {reason}"),
            Self::InvalidRequest { field, reason } => {
                write!(f, "invalid request ({field}): {reason}")
            }
            Self::Transport { reason } => write!(f, "transport error: {reason}"),
            Self::ParseFailure { reason } => write!(f, "parse failure: {reason}"),
        }
    }
}

impl std::error::Error for LlmError {}

/// Result alias.
pub type LlmResult<T> = Result<T, LlmError>;

/// The LLM provider trait (§7.5).
pub trait LlmProvider: Send + Sync {
    /// Generate a chat completion.
    fn chat(
        &self,
        messages: &[ChatMessage],
        tools: &[ToolDefinition],
        max_tokens: Option<u32>,
        temperature: Option<f32>,
    ) -> LlmResult<ChatResponse>;

    /// Whether the provider is currently available.
    fn available(&self) -> bool;

    /// The provider's stable identifier.
    fn id(&self) -> &str;

    /// Stream a chat completion as incremental content chunks.
    ///
    /// The default is an honest fallback: providers that cannot stream produce
    /// a single chunk carrying the whole completion (from [`LlmProvider::chat`]),
    /// and an error surfaces as a single `Err` item. The caller learns the
    /// stream is finished when the iterator is exhausted (no sentinel chunk).
    fn chat_stream(
        &self,
        messages: &[ChatMessage],
        tools: &[ToolDefinition],
        max_tokens: Option<u32>,
        temperature: Option<f32>,
    ) -> LlmResult<Box<dyn Iterator<Item = LlmResult<String>> + Send>> {
        match self.chat(messages, tools, max_tokens, temperature) {
            Ok(response) => Ok(Box::new(std::iter::once(Ok(response.content)))),
            Err(error) => Ok(Box::new(std::iter::once(Err(error)))),
        }
    }
}

/// Test double: always returns a fixed response.
#[derive(Debug, Clone)]
pub struct NullLlm {
    response: String,
}

impl NullLlm {
    /// Create with a fixed response string.
    pub fn new(response: impl Into<String>) -> Self {
        Self {
            response: response.into(),
        }
    }
}

impl Default for NullLlm {
    fn default() -> Self {
        Self::new("ok")
    }
}

impl LlmProvider for NullLlm {
    fn chat(
        &self,
        _messages: &[ChatMessage],
        _tools: &[ToolDefinition],
        _max_tokens: Option<u32>,
        _temperature: Option<f32>,
    ) -> LlmResult<ChatResponse> {
        Ok(ChatResponse {
            content: self.response.clone(),
            tool_calls: Vec::new(),
            prompt_tokens: Some(0),
            completion_tokens: Some(0),
        })
    }

    fn available(&self) -> bool {
        true
    }

    fn id(&self) -> &str {
        "null-llm"
    }
}

/// OpenAI-compatible chat completions provider.
/// Requires the `openai` feature for HTTP transport.
#[cfg(feature = "openai")]
#[derive(Clone)]
pub struct OpenAiLlm {
    base_url: String,
    api_key: String,
    model: String,
    timeout: Option<std::time::Duration>,
}

// `Debug` is implemented without printing the API key (S11-S01: the key never
// appears in any report, note, or error message).
#[cfg(feature = "openai")]
impl std::fmt::Debug for OpenAiLlm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OpenAiLlm")
            .field("base_url", &self.base_url)
            .field("api_key", &"<redacted>")
            .field("model", &self.model)
            .field("timeout", &self.timeout)
            .finish()
    }
}

#[cfg(feature = "openai")]
impl OpenAiLlm {
    /// Create a new provider (the per-call timeout stays the 120 s default).
    pub fn new(base_url: &str, api_key: &str, model: &str) -> Self {
        Self {
            base_url: base_url.trim_end_matches('/').to_string(),
            api_key: api_key.to_string(),
            model: model.to_string(),
            timeout: None,
        }
    }

    /// Create with an explicit per-call timeout (S11-S01 wiring:
    /// `UKMA_LLM_TIMEOUT_SECS`).
    pub fn with_timeout(
        base_url: &str,
        api_key: &str,
        model: &str,
        timeout: std::time::Duration,
    ) -> Self {
        Self {
            base_url: base_url.trim_end_matches('/').to_string(),
            api_key: api_key.to_string(),
            model: model.to_string(),
            timeout: Some(timeout),
        }
    }

    /// Build from the unified configuration's `llm` section (ADR-105; the
    /// `UKMA_LLM_*` environment variables win per field, the API key named
    /// — never written — via `api_key_env`).
    pub fn from_env() -> LlmResult<Self> {
        let config = ukma_config::load();
        let base_url = config
            .llm
            .base_url
            .value
            .clone()
            .ok_or(LlmError::Unavailable {
                reason: "UKMA_LLM_BASE_URL is not set (nor an [llm] base_url)".into(),
            })?;
        let api_key = config.llm.resolve_api_key().unwrap_or_default();
        let model = config
            .llm
            .model
            .value
            .clone()
            .unwrap_or_else(|| "gpt-4o-mini".to_string());
        Ok(Self::new(&base_url, &api_key, &model))
    }
}

/// Serialize tools into the OpenAI-compatible request shape:
/// `[{"type": "function", "function": {"name": …, "parameters": …}}]`.
/// Every standard OpenAI-compatible server (OpenAI, vLLM, SGLang)
/// requires the `type` field — a bare `{"name", "parameters"}` entry
/// is rejected with `tools entries must contain a string type`
/// (`param: tools[0].type`), which a chat turn would surface as
/// `MODEL_UNAVAILABLE`.
#[cfg(any(test, feature = "openai"))]
fn tools_for_request(tools: &[ToolDefinition]) -> Vec<serde_json::Value> {
    tools
        .iter()
        .map(|tool| {
            serde_json::json!({
                "type": "function",
                "function": {
                    "name": tool.name,
                    "parameters": tool.parameters,
                },
            })
        })
        .collect()
}

#[cfg(feature = "openai")]
impl LlmProvider for OpenAiLlm {
    fn chat(
        &self,
        messages: &[ChatMessage],
        tools: &[ToolDefinition],
        max_tokens: Option<u32>,
        temperature: Option<f32>,
    ) -> LlmResult<ChatResponse> {
        let mut body = serde_json::json!({
            "model": self.model,
            "messages": messages,
        });
        if !tools.is_empty() {
            body["tools"] = serde_json::json!(tools_for_request(tools));
        }
        if let Some(t) = max_tokens {
            body["max_tokens"] = serde_json::json!(t);
        }
        if let Some(temp) = temperature {
            body["temperature"] = serde_json::json!(temp);
        }

        let url = format!("{}/chat/completions", self.base_url);
        let mut request = ureq::post(&url)
            .set("Authorization", &format!("Bearer {}", self.api_key))
            .set("Content-Type", "application/json");
        request = match self.timeout {
            Some(timeout) => request.timeout(timeout),
            None => request.timeout(std::time::Duration::from_secs(120)),
        };
        let response = request
            .send_string(&body.to_string())
            .map_err(|e| LlmError::Transport {
                reason: e.to_string(),
            })?;

        let raw: String = response.into_string().map_err(|e| LlmError::Transport {
            reason: format!("read response: {e}"),
        })?;
        let json: serde_json::Value =
            serde_json::from_str(&raw).map_err(|e| LlmError::ParseFailure {
                reason: format!("non-JSON: {e}"),
            })?;

        // An error envelope or an empty choice list is a failure, never an
        // empty completion: returning `""` with `Ok(...)` would look like a
        // successful model call to every caller.
        if let Some(error) = json.get("error") {
            let mut detail = error.to_string();
            detail.truncate(200);
            return Err(LlmError::ParseFailure {
                reason: format!("provider error: {detail}"),
            });
        }
        let choice = json["choices"]
            .as_array()
            .and_then(|choices| choices.first())
            .ok_or_else(|| LlmError::ParseFailure {
                reason: "response carried no choices".to_string(),
            })?;

        let content = choice["message"]["content"]
            .as_str()
            .unwrap_or("")
            .to_string();

        let tool_calls: Vec<ToolCall> = choice["message"]["tool_calls"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|tc| {
                        let name = tc["function"]["name"].as_str()?.to_string();
                        let args_raw = tc["function"]["arguments"].as_str()?;
                        let arguments = serde_json::from_str(args_raw)
                            .unwrap_or(serde_json::Value::Object(Default::default()));
                        Some(ToolCall { name, arguments })
                    })
                    .collect()
            })
            .unwrap_or_default();

        let prompt_tokens = json["usage"]["prompt_tokens"].as_u64();
        let completion_tokens = json["usage"]["completion_tokens"].as_u64();

        Ok(ChatResponse {
            content,
            tool_calls,
            prompt_tokens,
            completion_tokens,
        })
    }

    fn chat_stream(
        &self,
        messages: &[ChatMessage],
        tools: &[ToolDefinition],
        max_tokens: Option<u32>,
        temperature: Option<f32>,
    ) -> LlmResult<Box<dyn Iterator<Item = LlmResult<String>> + Send>> {
        let mut body = serde_json::json!({
            "model": self.model,
            "messages": messages,
            "stream": true,
        });
        if !tools.is_empty() {
            body["tools"] = serde_json::json!(tools_for_request(tools));
        }
        if let Some(t) = max_tokens {
            body["max_tokens"] = serde_json::json!(t);
        }
        if let Some(temp) = temperature {
            body["temperature"] = serde_json::json!(temp);
        }

        let url = format!("{}/chat/completions", self.base_url);
        let mut request = ureq::post(&url)
            .set("Authorization", &format!("Bearer {}", self.api_key))
            .set("Content-Type", "application/json")
            .set("Accept", "text/event-stream");
        request = match self.timeout {
            Some(timeout) => request.timeout(timeout),
            None => request.timeout(std::time::Duration::from_secs(120)),
        };
        let response = request
            .send_string(&body.to_string())
            .map_err(|e| LlmError::Transport {
                reason: e.to_string(),
            })?;
        Ok(Box::new(SseStream::new(response)))
    }

    fn available(&self) -> bool {
        !self.base_url.is_empty()
    }

    fn id(&self) -> &str {
        &self.model
    }
}

/// An OpenAI-compatible `text/event-stream` reader: yields each non-empty
/// `delta.content` from the `data:` payloads and stops at `data: [DONE]`.
/// A malformed delta is skipped (the stream continues); a transport error is
/// surfaced as a single `Err` item.
#[cfg(feature = "openai")]
struct SseStream {
    reader: std::io::BufReader<Box<dyn std::io::Read + Send>>,
}

#[cfg(feature = "openai")]
impl SseStream {
    fn new(response: ureq::Response) -> Self {
        let body: Box<dyn std::io::Read + Send> = Box::new(response.into_reader());
        Self {
            reader: std::io::BufReader::new(body),
        }
    }
}

#[cfg(feature = "openai")]
impl Iterator for SseStream {
    type Item = LlmResult<String>;
    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let mut line = String::new();
            match self.reader.read_line(&mut line) {
                Ok(0) => return None, // EOF
                Ok(_) => {
                    let line = line.trim_end();
                    let Some(payload) = line.strip_prefix("data:") else {
                        continue;
                    };
                    let payload = payload.trim();
                    if payload == "[DONE]" {
                        return None;
                    }
                    let Ok(json) = serde_json::from_str::<serde_json::Value>(payload) else {
                        continue;
                    };
                    if let Some(error) = json.get("error") {
                        let mut detail = error.to_string();
                        detail.truncate(200);
                        return Some(Err(LlmError::ParseFailure {
                            reason: format!("provider error in stream: {detail}"),
                        }));
                    }
                    let Some(delta) = json["choices"][0]["delta"]["content"].as_str() else {
                        continue;
                    };
                    if delta.is_empty() {
                        continue;
                    }
                    return Some(Ok(delta.to_string()));
                }
                Err(e) => {
                    return Some(Err(LlmError::Transport {
                        reason: e.to_string(),
                    }))
                }
            }
        }
    }
}

/// Placeholder for local inference (candle / llama.cpp).
/// Returns `Unavailable` until a runtime is wired.
#[derive(Debug, Clone, Default)]
pub struct LocalLlm;

impl LlmProvider for LocalLlm {
    fn chat(
        &self,
        _messages: &[ChatMessage],
        _tools: &[ToolDefinition],
        _max_tokens: Option<u32>,
        _temperature: Option<f32>,
    ) -> LlmResult<ChatResponse> {
        Err(LlmError::Unavailable {
            reason: "local inference runtime not provisioned".into(),
        })
    }

    fn available(&self) -> bool {
        false
    }

    fn id(&self) -> &str {
        "local-llm"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn null_llm_returns_fixed_response() {
        let llm = NullLlm::new("hello world");
        let response = llm
            .chat(&[ChatMessage::user("hi")], &[], None, None)
            .unwrap();
        assert_eq!(response.content, "hello world");
        assert!(llm.available());
        assert_eq!(llm.id(), "null-llm");
    }

    #[test]
    fn local_llm_reports_unavailable() {
        let llm = LocalLlm;
        assert!(!llm.available());
        assert!(llm.chat(&[], &[], None, None).is_err());
    }

    #[cfg(feature = "openai")]
    #[test]
    fn openai_llm_from_env_fails_when_unset() {
        std::env::remove_var("UKMA_LLM_BASE_URL");
        assert!(OpenAiLlm::from_env().is_err());
    }

    #[test]
    fn chat_message_constructors_work() {
        let msg = ChatMessage::system("You are helpful.");
        assert_eq!(msg.role, "system");
        assert_eq!(msg.content, "You are helpful.");
    }

    #[test]
    fn the_stream_fallback_yields_one_chunk() {
        let llm = NullLlm::new("streamed body");
        let stream = llm
            .chat_stream(&[ChatMessage::user("hi")], &[], None, None)
            .unwrap();
        let chunks: Vec<String> = stream.map(|chunk| chunk.unwrap()).collect();
        assert_eq!(chunks, vec!["streamed body".to_string()]);
    }

    #[test]
    fn an_unavailable_provider_streams_a_single_error() {
        let llm = LocalLlm;
        let stream = llm.chat_stream(&[], &[], None, None).unwrap();
        let items: Vec<_> = stream.collect::<Vec<_>>();
        assert_eq!(items.len(), 1);
        assert!(items[0].is_err());
    }

    // The OpenAI-compatible tool wire shape (the conformance guard: a
    // server-side 400 "tools entries must contain a string type" is the
    // failure this pins against).
    fn search_tool() -> ToolDefinition {
        ToolDefinition {
            name: "search_memory".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": { "query": { "type": "string" } },
                "required": ["query"],
            }),
        }
    }

    #[test]
    fn tools_serialize_to_the_openai_compatible_shape() {
        let body_tools = tools_for_request(&[search_tool()]);
        assert_eq!(body_tools.len(), 1);
        let entry = &body_tools[0];
        // The field the server rejects when missing.
        assert_eq!(
            entry.get("type").and_then(serde_json::Value::as_str),
            Some("function")
        );
        let function = entry.get("function").expect("the function wrapper");
        assert_eq!(
            function.get("name").and_then(serde_json::Value::as_str),
            Some("search_memory")
        );
        // The parameter schema passes through verbatim.
        assert_eq!(
            function.get("parameters"),
            Some(&serde_json::json!({
                "type": "object",
                "properties": { "query": { "type": "string" } },
                "required": ["query"],
            }))
        );
        // No stray top-level `name`/`parameters` (the legacy bare shape).
        assert!(entry.get("name").is_none());
        assert!(entry.get("parameters").is_none());
    }

    #[test]
    fn multiple_tools_keep_order_and_shape() {
        let second = ToolDefinition {
            name: "second_tool".to_string(),
            parameters: serde_json::json!({ "type": "object" }),
        };
        let body_tools = tools_for_request(&[search_tool(), second]);
        assert_eq!(
            body_tools[0]
                .get("function")
                .and_then(|f| f.get("name"))
                .and_then(serde_json::Value::as_str),
            Some("search_memory")
        );
        assert_eq!(
            body_tools[1]
                .get("function")
                .and_then(|f| f.get("name"))
                .and_then(serde_json::Value::as_str),
            Some("second_tool")
        );
        assert_eq!(
            body_tools[1]
                .get("type")
                .and_then(serde_json::Value::as_str),
            Some("function")
        );
    }

    #[test]
    fn the_empty_tool_set_serializes_to_an_empty_array() {
        assert!(tools_for_request(&[]).is_empty());
    }
}
