//! LLM-backed implementation of the memory domain's `CompileAuthorPort`
//! (Phase 11, ADR-065 / ADR-090).
//!
//! `memory.compile_context` is a read operation whose deterministic
//! rendering is always available. When this port is wired, the model
//! *authors the narrative* of the artifact over the cited sources; the
//! structured sections, sources and budget math stay deterministic, and
//! the digest always covers the markdown actually served.
//!
//! Fail-closed (INV-06): a provider that is unavailable or a model answer
//! that comes back empty surfaces as an error; the domain then serves
//! the deterministic rendering and records the warning (a quality
//! regression, never a silent degradation).

use std::sync::Arc;

use intelligence_core::llm_provider::{ChatMessage, LlmError, LlmProvider};
use memory_domain::domain::{MemoryError, Result};
use memory_domain::service::CompileAuthorPort;

/// Per-source text cap in the prompt (chars). The head of each record
/// carries the signal (body lead + summary + key facts are concatenated
/// by the domain).
const MAX_SOURCE_CHARS: usize = 2000;
/// A narrative shorter than this is treated as "the model produced
/// nothing usable" (fail-closed: a two-word answer is not a document).
const MIN_NARRATIVE_CHARS: usize = 40;

/// The authoring system prompt.
const AUTHOR_PROMPT: &str = "You write a knowledge document distilled from an agent's \
long-term memory. You are given numbered memory records (id, kind, text). \
Write ONE coherent markdown document that distills the records into a narrative. \
Preserve every specific fact, number and identifier exactly as stated. \
Cite the record id in parentheses at the end of each distilled passage, e.g. \
(m1). Do not invent facts that are not in the records. Return ONLY the markdown.";

/// The LLM-backed compile author (ADR-065: the domain never calls a model;
/// this bridge is the only place the model touches compile authoring).
pub struct LlmCompileAuthor {
    llm: Arc<dyn LlmProvider>,
}

impl LlmCompileAuthor {
    /// Wrap a shared provider (the same instance the extraction,
    /// consolidation and reader-model ports use, so one configuration
    /// bounds every call).
    #[must_use]
    pub fn new(llm: Arc<dyn LlmProvider>) -> Self {
        Self { llm }
    }
}

impl CompileAuthorPort for LlmCompileAuthor {
    fn author(&self, sources: &[(String, String, String)]) -> Result<String> {
        if sources.is_empty() {
            return Err(MemoryError::ExtractionFailed {
                stage: "llm".to_string(),
                reason: "no cited sources to author a narrative from".to_string(),
            });
        }
        if !self.llm.available() {
            return Err(MemoryError::ModelUnavailable {
                profile: "compile_author".to_string(),
            });
        }
        let numbered: Vec<String> = sources
            .iter()
            .enumerate()
            .map(|(index, (id, kind, text))| {
                let text = truncate_chars(text, MAX_SOURCE_CHARS);
                format!(
                    "{index_plus_one}. [{kind}] ({id}) {text}",
                    index_plus_one = index + 1
                )
            })
            .collect();
        self.llm
            .chat(
                &[
                    ChatMessage::system(AUTHOR_PROMPT),
                    ChatMessage::user(numbered.join("\n")),
                ],
                &[],
                None,
                Some(0.2),
            )
            .map(|response| response.content.trim().to_string())
            .map_err(|error| match error {
                LlmError::Unavailable { .. } => MemoryError::ModelUnavailable {
                    profile: "compile_author".to_string(),
                },
                other => MemoryError::ExtractionFailed {
                    stage: "llm".to_string(),
                    reason: other.to_string(),
                },
            })
            .and_then(|narrative| {
                if narrative.chars().count() < MIN_NARRATIVE_CHARS {
                    Err(MemoryError::ExtractionFailed {
                        stage: "llm".to_string(),
                        reason: "the model produced no usable narrative".to_string(),
                    })
                } else {
                    Ok(narrative)
                }
            })
    }
}

/// Trim a string to `max` chars on a char boundary.
fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    text.chars().take(max).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use intelligence_core::llm_provider::{ChatResponse, ToolDefinition};

    struct ScriptedLlm {
        response: String,
    }

    impl LlmProvider for ScriptedLlm {
        fn chat(
            &self,
            _messages: &[ChatMessage],
            _tools: &[ToolDefinition],
            _max_tokens: Option<u32>,
            _temperature: Option<f32>,
        ) -> intelligence_core::llm_provider::LlmResult<ChatResponse> {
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
            "scripted"
        }
    }

    #[test]
    fn a_narrative_is_returned() {
        let port = LlmCompileAuthor::new(Arc::new(ScriptedLlm {
            response: "## Build\n\nThe build system uses a sqlite database for state (m1)."
                .to_string(),
        }));
        let narrative = port
            .author(&[(
                "m1".into(),
                "episodic".into(),
                "the build uses sqlite".into(),
            )])
            .unwrap();
        assert!(narrative.contains("sqlite database for state (m1)"));
    }

    #[test]
    fn an_empty_source_list_fails_closed() {
        let port = LlmCompileAuthor::new(Arc::new(ScriptedLlm {
            response: "something".to_string(),
        }));
        let error = port.author(&[]).unwrap_err();
        assert_eq!(error.code(), "EXTRACTION_FAILED");
    }

    #[test]
    fn a_too_short_answer_fails_closed() {
        let port = LlmCompileAuthor::new(Arc::new(ScriptedLlm {
            response: "ok".to_string(),
        }));
        let error = port
            .author(&[("m1".into(), "episodic".into(), "a fact".into())])
            .unwrap_err();
        assert_eq!(error.code(), "EXTRACTION_FAILED");
    }

    #[test]
    fn an_unavailable_provider_fails_closed() {
        struct Unavailable;
        impl LlmProvider for Unavailable {
            fn chat(
                &self,
                _messages: &[ChatMessage],
                _tools: &[ToolDefinition],
                _max_tokens: Option<u32>,
                _temperature: Option<f32>,
            ) -> intelligence_core::llm_provider::LlmResult<ChatResponse> {
                unreachable!()
            }
            fn available(&self) -> bool {
                false
            }
            fn id(&self) -> &str {
                "unavailable"
            }
        }
        let port = LlmCompileAuthor::new(Arc::new(Unavailable));
        let error = port
            .author(&[("m1".into(), "episodic".into(), "a fact".into())])
            .unwrap_err();
        assert_eq!(error.code(), "MODEL_UNAVAILABLE");
    }

    #[test]
    fn a_transport_error_fails_closed() {
        struct Broken;
        impl LlmProvider for Broken {
            fn chat(
                &self,
                _messages: &[ChatMessage],
                _tools: &[ToolDefinition],
                _max_tokens: Option<u32>,
                _temperature: Option<f32>,
            ) -> intelligence_core::llm_provider::LlmResult<ChatResponse> {
                Err(LlmError::Transport {
                    reason: "connection refused".to_string(),
                })
            }
            fn available(&self) -> bool {
                true
            }
            fn id(&self) -> &str {
                "broken"
            }
        }
        let port = LlmCompileAuthor::new(Arc::new(Broken));
        let error = port
            .author(&[("m1".into(), "episodic".into(), "a fact".into())])
            .unwrap_err();
        assert_eq!(error.code(), "EXTRACTION_FAILED");
    }
}
