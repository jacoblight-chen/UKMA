//! A reader-model adapter for memory evaluation (M9-S16-T7).
//!
//! The evaluation harness measures retrieval only. When a deployment wants a
//! *reader* score it needs a model that reads the retrieved records and decides
//! which one answers the question; this module is that adapter, kept behind a
//! port so the harness itself stays model-free and reproducible.
//!
//! The prompt asks for strict JSON and the parser refuses anything else: a
//! model that answers in prose is `MalformedResponse`, never a silent zero.

use std::sync::Arc;

use intelligence_core::llm_provider::{ChatMessage, LlmProvider};
use serde::{Deserialize, Serialize};

use crate::extraction_service::{ExtractionFailure, ExtractorConfig};

/// A record handed to the reader model.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReaderInput {
    /// Record id.
    pub memory_id: String,
    /// Summary text.
    pub summary: String,
    /// Body text (may be truncated).
    pub content: String,
}

/// The score a reader model assigns to one record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReaderScore {
    /// The record that was scored.
    pub memory_id: String,
    /// Relevance score in `[0.0, 1.0]`.
    pub score: f64,
}

/// Why a reader-model call failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReaderModelError {
    /// The model is not deployed or not reachable.
    Unavailable,
    /// The model returned a malformed or unverifiable response.
    MalformedResponse(String),
}

impl std::fmt::Display for ReaderModelError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unavailable => write!(f, "reader model unavailable"),
            Self::MalformedResponse(message) => write!(f, "malformed reader response: {message}"),
        }
    }
}

impl std::error::Error for ReaderModelError {}

/// A model that scores records against a query.
pub trait ReaderModelPort: Send + Sync {
    /// Model identifier recorded in the report's disclosure.
    fn model_id(&self) -> &str;

    /// Whether the model is available right now.
    fn available(&self) -> bool;

    /// Score each record against `query`.
    fn score(
        &self,
        query: &str,
        records: &[ReaderInput],
    ) -> Result<Vec<ReaderScore>, ReaderModelError>;
}

/// A reader model backed by the shared [`LlmProvider`] port.
pub struct LlmReaderModel {
    llm: Arc<dyn LlmProvider>,
}

impl LlmReaderModel {
    /// Build over an already-configured provider.
    pub fn new(llm: Arc<dyn LlmProvider>) -> Self {
        Self { llm }
    }

    /// Build from the environment, failing closed when unconfigured.
    pub fn from_env(
        provider: impl FnOnce(&ExtractorConfig) -> Arc<dyn LlmProvider>,
    ) -> Result<Self, ExtractionFailure> {
        let config = ExtractorConfig::from_env()?;
        Ok(Self::new(provider(&config)))
    }
}

impl ReaderModelPort for LlmReaderModel {
    fn model_id(&self) -> &str {
        self.llm.id()
    }

    fn available(&self) -> bool {
        self.llm.available()
    }

    fn score(
        &self,
        query: &str,
        records: &[ReaderInput],
    ) -> Result<Vec<ReaderScore>, ReaderModelError> {
        if records.is_empty() {
            return Ok(Vec::new());
        }
        if !self.llm.available() {
            return Err(ReaderModelError::Unavailable);
        }
        let catalog: Vec<serde_json::Value> = records
            .iter()
            .map(|record| {
                serde_json::json!({
                    "memory_id": record.memory_id,
                    "summary": record.summary,
                    "content": record.content,
                })
            })
            .collect();
        let system = ChatMessage::system(
            "You score memory records for relevance to a question. Reply with JSON only: \
             {\"scores\":[{\"memory_id\":\"<id>\",\"score\":<0..1>}]}. Score every record exactly once.",
        );
        let user = ChatMessage::user(format!(
            "Question: {query}\nRecords: {}",
            serde_json::Value::Array(catalog)
        ));
        let response = self
            .llm
            .chat(&[system, user], &[], Some(512), Some(0.0))
            .map_err(|error| ReaderModelError::MalformedResponse(error.to_string()))?;
        parse_scores(&response.content, records)
    }
}

/// Parse the strict JSON a reader model is asked for.
fn parse_scores(
    content: &str,
    records: &[ReaderInput],
) -> Result<Vec<ReaderScore>, ReaderModelError> {
    let value: serde_json::Value = serde_json::from_str(content.trim())
        .map_err(|error| ReaderModelError::MalformedResponse(format!("not JSON: {error}")))?;
    let rows = value
        .get("scores")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| ReaderModelError::MalformedResponse("missing `scores` array".to_string()))?;
    let known: std::collections::BTreeSet<&str> = records
        .iter()
        .map(|record| record.memory_id.as_str())
        .collect();
    let mut scores = Vec::with_capacity(rows.len());
    for row in rows {
        let memory_id = row
            .get("memory_id")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| {
                ReaderModelError::MalformedResponse("missing `memory_id`".to_string())
            })?;
        if !known.contains(memory_id) {
            return Err(ReaderModelError::MalformedResponse(format!(
                "unknown memory id `{memory_id}`"
            )));
        }
        let score = row
            .get("score")
            .and_then(serde_json::Value::as_f64)
            .ok_or_else(|| ReaderModelError::MalformedResponse("missing `score`".to_string()))?;
        if !(0.0..=1.0).contains(&score) {
            return Err(ReaderModelError::MalformedResponse(format!(
                "score {score} is outside [0,1]"
            )));
        }
        scores.push(ReaderScore {
            memory_id: memory_id.to_string(),
            score,
        });
    }
    Ok(scores)
}

#[cfg(test)]
mod tests {
    use super::*;
    use intelligence_core::llm_provider::{ChatResponse, LlmError, LlmResult, ToolDefinition};
    use std::sync::Mutex;

    struct StubLlm {
        reply: Mutex<String>,
        available: bool,
    }

    impl LlmProvider for StubLlm {
        fn chat(
            &self,
            _messages: &[ChatMessage],
            _tools: &[ToolDefinition],
            _max_tokens: Option<u32>,
            _temperature: Option<f32>,
        ) -> LlmResult<ChatResponse> {
            if !self.available {
                return Err(LlmError::Unavailable {
                    reason: "not deployed".into(),
                });
            }
            Ok(ChatResponse {
                content: self.reply.lock().unwrap().clone(),
                tool_calls: Vec::new(),
                prompt_tokens: Some(10),
                completion_tokens: Some(5),
            })
        }

        fn available(&self) -> bool {
            self.available
        }

        fn id(&self) -> &str {
            "stub-reader/1"
        }
    }

    fn records() -> Vec<ReaderInput> {
        vec![
            ReaderInput {
                memory_id: "m1".into(),
                summary: "Lisbon".into(),
                content: "we moved to Lisbon".into(),
            },
            ReaderInput {
                memory_id: "m2".into(),
                summary: "Porto".into(),
                content: "a trip to Porto".into(),
            },
        ]
    }

    #[test]
    fn mc_eval_t7_a_reader_model_scores_every_record() {
        let llm = Arc::new(StubLlm {
            reply: Mutex::new(
                r#"{"scores":[{"memory_id":"m1","score":0.9},{"memory_id":"m2","score":0.1}]}"#
                    .to_string(),
            ),
            available: true,
        });
        let model = LlmReaderModel::new(llm);
        assert_eq!(model.model_id(), "stub-reader/1");
        let scores = model
            .score("where did they move?", &records())
            .expect("scored");
        assert_eq!(scores.len(), 2);
        assert_eq!(scores[0].memory_id, "m1");
    }

    #[test]
    fn mc_eval_t7_an_unavailable_model_fails_closed() {
        let llm = Arc::new(StubLlm {
            reply: Mutex::new(String::new()),
            available: false,
        });
        let model = LlmReaderModel::new(llm);
        assert_eq!(
            model.score("q", &records()).expect_err("unavailable"),
            ReaderModelError::Unavailable
        );
    }

    #[test]
    fn mc_eval_t7_a_malformed_or_invented_answer_is_refused() {
        let llm = Arc::new(StubLlm {
            reply: Mutex::new("the answer is m1".to_string()),
            available: true,
        });
        let model = LlmReaderModel::new(llm);
        assert!(matches!(
            model.score("q", &records()),
            Err(ReaderModelError::MalformedResponse(_))
        ));

        let invented = Arc::new(StubLlm {
            reply: Mutex::new(r#"{"scores":[{"memory_id":"m9","score":0.5}]}"#.to_string()),
            available: true,
        });
        assert!(matches!(
            LlmReaderModel::new(invented).score("q", &records()),
            Err(ReaderModelError::MalformedResponse(_))
        ));
    }
}
