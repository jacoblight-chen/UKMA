//! The judge arm (S11-S07, ADR-087 / INV-14).
//!
//! An optional, opt-in arm that scores the retrieved context against the
//! gold answer with an LLM judge, reached *only* through the
//! composition-layer runtime (S11-S01 wiring, ADR-090 / INV-16):
//! `JudgeArm::from_env()` builds the process-wide `LlmRuntime` from the
//! environment, and `JudgeArm::new(runtime)` wraps an already-configured
//! runtime (tests, embedders).
//!
//! Fail-closed: an unwired runtime is a *named* refusal that lists the
//! missing variable names (never the values, never the API key). No
//! fallback model is substituted and no score is invented.

use intelligence_core::llm_provider::ChatMessage;
use ukma_composition::llm::LlmRuntime;

/// One sample's judge outcome, as the report shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct JudgeVerdict {
    /// `scored` (a 0..=1 score was produced), `unparseable` (the judge
    /// answered but not with a 0..=1 number) or `error` (the call failed).
    pub status: &'static str,
    /// The raw judge text (`scored` / `unparseable`) or the error reason
    /// (`error`). Never contains credentials.
    pub detail: String,
    /// The judge's score in 0..=1, for `scored` verdicts only.
    pub score: Option<f64>,
}

impl JudgeVerdict {
    fn scored(raw: String, score: f64) -> Self {
        Self {
            status: "scored",
            detail: raw,
            score: Some(score),
        }
    }

    fn unparseable(raw: String) -> Self {
        Self {
            status: "unparseable",
            detail: raw,
            score: None,
        }
    }

    fn error(reason: String) -> Self {
        Self {
            status: "error",
            detail: reason,
            score: None,
        }
    }
}

/// The optional LLM-judge arm over a configured `LlmRuntime`.
pub struct JudgeArm {
    runtime: LlmRuntime,
}

// `Debug` prints only the wiring state, never the provider (which would
// risk credential material in a report or error message).
impl std::fmt::Debug for JudgeArm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JudgeArm")
            .field("wired", &self.runtime.is_wired())
            .finish()
    }
}

impl JudgeArm {
    /// S11-S01 wiring: the process-wide runtime built from the environment
    /// (`UKMA_LLM_BASE_URL` / `UKMA_LLM_API_KEY` / `UKMA_LLM_MODEL`).
    pub fn from_env() -> Result<Self, String> {
        Self::new(LlmRuntime::from_env())
    }

    /// Build around an already-configured runtime (tests, embedders).
    /// Refuses — naming what is missing — when the runtime is unwired.
    pub fn new(runtime: LlmRuntime) -> Result<Self, String> {
        if !runtime.is_wired() {
            return Err(match runtime.missing_vars() {
                Some(missing) => format!(
                    "the judge arm requires a configured LLM runtime; missing {} (no fallback model is substituted)",
                    missing.join(", ")
                ),
                None => "the judge arm requires a configured LLM runtime; the runtime is unwired (check the openai feature and the UKMA_LLM_* configuration) and no fallback model is substituted".to_string(),
            });
        }
        Ok(Self { runtime })
    }

    /// The judge model: the provider's stable id (a versioned model name —
    /// the provider trait exposes no separate version accessor, so the
    /// report's `version` field repeats the id).
    pub fn model(&self) -> String {
        self.runtime
            .provider()
            .expect("wired at construction")
            .id()
            .to_string()
    }

    /// Score one sample's retrieval against the gold answer.
    pub fn verdict(&self, question: &str, answer: &str, retrieved: &[String]) -> JudgeVerdict {
        let context = if retrieved.is_empty() {
            "(nothing was retrieved)".to_string()
        } else {
            retrieved.join("\n---\n")
        };
        let messages = [
            ChatMessage::system(
                "You are a strict evaluator for a memory-retrieval benchmark. \
                 You are given a question, the gold answer, and the retrieved context. \
                 Respond with a single number from 0.0 to 1.0: the degree to which the \
                 retrieved context contains the information needed to answer the question \
                 with the gold answer. 1.0 = it does; 0.0 = it does not. \
                 Respond with the number only.",
            ),
            ChatMessage::user(format!(
                "Question: {question}\nGold answer: {answer}\nRetrieved context:\n{context}"
            )),
        ];
        let provider = self.runtime.provider().expect("wired at construction");
        // The budget must cover a reasoning judge's thinking phase: a 32-token
        // cap left content empty (`finish_reason: length`) on thinking models,
        // which scored every sample `unparseable`. 2048 still bounds the call;
        // the score is parsed from the content, never from the reasoning.
        match provider.chat(&messages, &[], Some(2048), Some(0.0)) {
            Ok(response) => parse_score(response.content),
            Err(error) => JudgeVerdict::error(error.to_string()),
        }
    }
}

/// Extract the first 0..=1 number the judge produced. Anything else is
/// honestly `unparseable`, never guessed.
fn parse_score(raw: String) -> JudgeVerdict {
    for token in raw.split_whitespace() {
        let cleaned = token.trim_matches(|c: char| !c.is_ascii_digit() && c != '.' && c != '-');
        if let Ok(value) = cleaned.parse::<f64>() {
            if (0.0..=1.0).contains(&value) {
                return JudgeVerdict::scored(raw, value);
            }
        }
    }
    JudgeVerdict::unparseable(raw)
}

#[cfg(test)]
mod tests {
    use super::*;
    use intelligence_core::llm_provider::{
        LlmError, LlmProvider, LlmResult, NullLlm, ToolDefinition,
    };
    use std::sync::Arc;

    /// A provider that always fails: the failure path must be honest, not fatal.
    struct FailingLlm;

    impl LlmProvider for FailingLlm {
        fn chat(
            &self,
            _messages: &[ChatMessage],
            _tools: &[ToolDefinition],
            _max_tokens: Option<u32>,
            _temperature: Option<f32>,
        ) -> LlmResult<intelligence_core::llm_provider::ChatResponse> {
            Err(LlmError::Transport {
                reason: "the judge endpoint is unreachable".to_string(),
            })
        }

        fn available(&self) -> bool {
            false
        }

        fn id(&self) -> &str {
            "failing-llm"
        }
    }

    #[test]
    fn an_unwired_runtime_is_a_named_refusal_never_a_fallback() {
        // The fail-closed (authorization-class) path: no configured provider,
        // so the arm refuses and names the missing variable names — never
        // the values, never a substitute model.
        let result = JudgeArm::new(LlmRuntime::default());
        let error = result.expect_err("an unwired runtime must be refused");
        assert!(
            error.contains("UKMA_LLM_") || error.contains("unwired"),
            "the refusal must name what is missing: {error}"
        );
        assert!(
            !error.contains("sk-"),
            "the refusal must never name credential material"
        );
    }

    #[test]
    fn a_scored_verdict_parses_the_judges_number() {
        let arm = JudgeArm::new(LlmRuntime::with_provider(Arc::new(NullLlm::new(
            "The retrieved context contains the gold answer: 0.85",
        ))))
        .expect("wired");
        assert_eq!(arm.model(), "null-llm");
        let verdict = arm.verdict(
            "Where did Ana move?",
            "Lisbon",
            &["... Lisbon ...".to_string()],
        );
        assert_eq!(verdict.status, "scored");
        assert_eq!(verdict.score, Some(0.85));
    }

    #[test]
    fn a_non_numeric_judge_answer_is_unparseable_not_guessed() {
        let arm = JudgeArm::new(LlmRuntime::with_provider(Arc::new(NullLlm::new(
            "looks good, I cannot give a number",
        ))))
        .expect("wired");
        let verdict = arm.verdict("q", "a", &[]);
        assert_eq!(verdict.status, "unparseable");
        assert_eq!(verdict.score, None);
    }

    #[test]
    fn an_out_of_range_number_is_unparseable() {
        let arm =
            JudgeArm::new(LlmRuntime::with_provider(Arc::new(NullLlm::new("7")))).expect("wired");
        let verdict = arm.verdict("q", "a", &[]);
        assert_eq!(verdict.status, "unparseable", "{verdict:?}");
    }

    #[test]
    fn a_failed_call_is_an_error_verdict_not_a_panic() {
        let arm = JudgeArm::new(LlmRuntime::with_provider(Arc::new(FailingLlm))).expect("wired");
        let verdict = arm.verdict("q", "a", &["ctx".to_string()]);
        assert_eq!(verdict.status, "error");
        assert!(verdict.detail.contains("unreachable"));
        assert_eq!(verdict.score, None);
    }
}
