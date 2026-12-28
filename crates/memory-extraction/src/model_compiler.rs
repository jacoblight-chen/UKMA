//! Model-authored context compilation, behind an explicit flag (M9-S16-T5).
//!
//! The domain's compiler is deterministic on purpose: the same store and
//! request produce the same bytes, so a compilation is diffable. A deployment
//! may still want a model to write a more readable narrative. That is allowed
//! only when `UKMA_COMPILE_MODEL` is set, and the result is verified here before
//! it can leave this crate: every cited memory id must be a source the
//! deterministic compilation already had, and at least one citation is
//! required. A model that invents a source is refused, not published.

use std::sync::Arc;

use intelligence_core::llm_provider::{ChatMessage, LlmProvider};

use crate::extraction_service::{ExtractionFailure, ExtractorConfig};

/// Environment flag that enables model-authored compilation (the canonical
/// name; `[extraction] compile_model` in the unified config resolves it,
/// ADR-105).
pub const ENV_COMPILE_MODEL: &str = "UKMA_COMPILE_MODEL";

/// Whether the flag is set (environment > file, ADR-105).
pub fn enabled_from_env() -> bool {
    ukma_config::load()
        .extraction
        .compile_model
        .value
        .as_deref()
        .is_some_and(|value| matches!(value.trim(), "1" | "true" | "yes"))
}

/// A compilation author backed by the shared LLM port.
pub struct ModelCompiler {
    llm: Arc<dyn LlmProvider>,
}

impl ModelCompiler {
    /// Build over an already-configured provider.
    pub fn new(llm: Arc<dyn LlmProvider>) -> Self {
        Self { llm }
    }

    /// Build from the environment, returning `None` unless the flag is set.
    pub fn from_env(
        provider: impl FnOnce(&ExtractorConfig) -> Arc<dyn LlmProvider>,
    ) -> Result<Option<Self>, ExtractionFailure> {
        if !enabled_from_env() {
            return Ok(None);
        }
        let config = ExtractorConfig::from_env()?;
        Ok(Some(Self::new(provider(&config))))
    }

    /// Rewrite a deterministic compilation into a model-authored narrative.
    ///
    /// `sources` is `(memory_id, kind)` for every record the deterministic
    /// compilation cited. The returned markdown must cite only those ids.
    pub fn author(
        &self,
        base_markdown: &str,
        sources: &[(String, String)],
    ) -> Result<String, ExtractionFailure> {
        if sources.is_empty() {
            return Err(ExtractionFailure::Empty);
        }
        if !self.llm.available() {
            return Err(ExtractionFailure::ModelUnavailable {
                detail: "the compilation model is not available".to_string(),
            });
        }
        let allowed: Vec<&str> = sources.iter().map(|(id, _)| id.as_str()).collect();
        let system = ChatMessage::system(
            "You rewrite a structured memory compilation into a clear narrative. \
             Keep every factual claim traceable: end each paragraph with citations in the form \
             [[mem:<memory_id>]]. You may only cite ids from the allowed list. Do not add facts.",
        );
        let user = ChatMessage::user(format!(
            "Allowed memory ids: {}\n\nCompilation:\n{base_markdown}",
            allowed.join(", ")
        ));
        let response = self
            .llm
            .chat(&[system, user], &[], Some(2048), Some(0.2))
            .map_err(|error| ExtractionFailure::Llm {
                detail: error.to_string(),
            })?;
        verify_authored(&response.content, &allowed)
    }
}

/// Verify a model-authored compilation names only known sources.
fn verify_authored(markdown: &str, allowed: &[&str]) -> Result<String, ExtractionFailure> {
    let trimmed = markdown.trim();
    if trimmed.is_empty() {
        return Err(ExtractionFailure::Empty);
    }
    let allowed: std::collections::BTreeSet<&str> = allowed.iter().copied().collect();
    let mut citations = 0usize;
    let mut rest = trimmed;
    while let Some(start) = rest.find("[[mem:") {
        let after = &rest[start + "[[mem:".len()..];
        let Some(end) = after.find("]]") else {
            return Err(ExtractionFailure::Llm {
                detail: "an unterminated citation".to_string(),
            });
        };
        let id = &after[..end];
        if !allowed.contains(id) {
            return Err(ExtractionFailure::Llm {
                detail: format!("the model cited an unknown memory `{id}`"),
            });
        }
        citations += 1;
        rest = &after[end + 2..];
    }
    if citations == 0 {
        return Err(ExtractionFailure::Llm {
            detail: "the model produced no citation".to_string(),
        });
    }
    Ok(trimmed.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use intelligence_core::llm_provider::{ChatResponse, LlmError, LlmResult, ToolDefinition};
    use std::sync::Mutex;

    struct StubLlm {
        reply: Mutex<String>,
    }

    impl LlmProvider for StubLlm {
        fn chat(
            &self,
            _messages: &[ChatMessage],
            _tools: &[ToolDefinition],
            _max_tokens: Option<u32>,
            _temperature: Option<f32>,
        ) -> LlmResult<ChatResponse> {
            if self.reply.lock().unwrap().is_empty() {
                return Err(LlmError::Unavailable {
                    reason: "not deployed".into(),
                });
            }
            Ok(ChatResponse {
                content: self.reply.lock().unwrap().clone(),
                tool_calls: Vec::new(),
                prompt_tokens: None,
                completion_tokens: None,
            })
        }

        fn available(&self) -> bool {
            !self.reply.lock().unwrap().is_empty()
        }

        fn id(&self) -> &str {
            "stub-compiler/1"
        }
    }

    fn compiler(reply: &str) -> ModelCompiler {
        ModelCompiler::new(Arc::new(StubLlm {
            reply: Mutex::new(reply.to_string()),
        }))
    }

    fn sources() -> Vec<(String, String)> {
        vec![
            ("m1".to_string(), "semantic".to_string()),
            ("m2".to_string(), "episodic".to_string()),
        ]
    }

    #[test]
    fn mc_compile_t5_a_verified_narrative_is_returned() {
        let authored = compiler("The team moved to Lisbon. [[mem:m1]]")
            .author("# Weekly\n\n- moved to Lisbon", &sources());
        assert_eq!(
            authored.expect("authored"),
            "The team moved to Lisbon. [[mem:m1]]"
        );
    }

    #[test]
    fn mc_compile_t5_an_invented_source_is_refused() {
        let error = compiler("A fact appeared. [[mem:m9]]")
            .author("# Weekly", &sources())
            .expect_err("refused");
        assert!(matches!(error, ExtractionFailure::Llm { .. }));
    }

    #[test]
    fn mc_compile_t5_an_uncited_narrative_is_refused() {
        let error = compiler("A pleasant but unsourced summary.")
            .author("# Weekly", &sources())
            .expect_err("refused");
        assert!(matches!(error, ExtractionFailure::Llm { .. }));
    }

    #[test]
    fn mc_compile_t5_the_flag_is_off_by_default() {
        std::env::remove_var(ENV_COMPILE_MODEL);
        assert!(!enabled_from_env());
    }
}
