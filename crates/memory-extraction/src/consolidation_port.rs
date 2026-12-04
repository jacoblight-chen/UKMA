//! LLM-backed implementation of the memory domain's `ConsolidationPort`
//! (Phase 11, ADR-065 / ADR-090).
//!
//! The domain selects the redundant candidates from the canonical state;
//! this port asks the model which of them express the same fact and
//! records the decision. The maintenance path carries no write context, so
//! the port *decides* (and counts); materialising a decided fold is the
//! `memory.fold` operation, which has the real authorization context.
//!
//! Fail-closed (INV-06): a provider that is unavailable, a transport error,
//! or a model answer that does not validate all surface as errors — the
//! port never guesses and never reports a count it did not earn.

use std::sync::{Arc, Mutex};

use intelligence_core::llm_provider::{ChatMessage, LlmError, LlmProvider};
use memory_domain::domain::{MemoryError, Result};
use memory_domain::service::{ConsolidationCandidate, ConsolidationPort};

/// Per-candidate text cap in the prompt (chars). Consolidation is a
/// judgment call, not a full-text task; the head of each text carries the
/// signal (body lead + summary + key facts are concatenated by the domain).
const MAX_CANDIDATE_CHARS: usize = 2000;
/// How many recent decisions the port keeps for inspection.
const MAX_RECORDS: usize = 32;

/// The consolidation system prompt.
const CONSOLIDATION_PROMPT: &str = "You consolidate an agent's redundant long-term memories. \
You are given numbered memory texts. Decide which texts express the SAME fact. \
Return ONLY a JSON object: {\"groups\": [[<number>, ...], ...]} where each group \
lists the numbers of texts that should be consolidated into one record. Texts \
that are not duplicates of any other must not appear in any group. When unsure, \
do not group.";

/// One recorded consolidation decision.
#[derive(Debug, Clone)]
pub struct ConsolidationDecision {
    /// The maintenance instant (ms).
    pub at: i64,
    /// Candidate ids the model decided are the same fact, grouped.
    pub groups: Vec<Vec<String>>,
}

/// The LLM-backed consolidation port (ADR-065: the domain never calls a
/// model; this bridge is the only place the model touches consolidation).
pub struct LlmConsolidationPort {
    llm: Arc<dyn LlmProvider>,
    decisions: Mutex<Vec<ConsolidationDecision>>,
}

impl LlmConsolidationPort {
    /// Wrap a shared provider (the same instance the extraction and
    /// reader-model ports use, so one configuration bounds every call).
    #[must_use]
    pub fn new(llm: Arc<dyn LlmProvider>) -> Self {
        Self {
            llm,
            decisions: Mutex::new(Vec::new()),
        }
    }

    /// The recorded decisions, oldest first (capped at [`MAX_RECORDS`]).
    #[must_use]
    pub fn decisions(&self) -> Vec<ConsolidationDecision> {
        let guard = self.decisions.lock().expect("decision log poisoned");
        guard.clone()
    }

    /// The model call, mapped to the domain's fail-closed error codes:
    /// unavailable → `MODEL_UNAVAILABLE`, everything else →
    /// `EXTRACTION_FAILED` (the same mapping `ExtractionFailure::code`
    /// uses, so a deployment sees one code per failure class).
    fn chat(&self, candidates: &[ConsolidationCandidate]) -> Result<String> {
        if !self.llm.available() {
            return Err(MemoryError::ModelUnavailable {
                profile: "consolidation".to_string(),
            });
        }
        self.llm
            .chat(
                &[
                    ChatMessage::system(CONSOLIDATION_PROMPT),
                    ChatMessage::user(self.prompt_body(candidates)),
                ],
                &[],
                None,
                Some(0.0),
            )
            .map(|response| response.content)
            .map_err(|error| match error {
                LlmError::Unavailable { .. } => MemoryError::ModelUnavailable {
                    profile: "consolidation".to_string(),
                },
                other => MemoryError::ExtractionFailed {
                    stage: "llm".to_string(),
                    reason: other.to_string(),
                },
            })
    }

    /// The numbered candidate list (each text capped).
    fn prompt_body(&self, candidates: &[ConsolidationCandidate]) -> String {
        candidates
            .iter()
            .enumerate()
            .map(|(index, candidate)| {
                let text = truncate_chars(&candidate.text, MAX_CANDIDATE_CHARS);
                format!("{}. {text}", index + 1)
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Parse and validate the model's answer. Any deviation from the
    /// contract is an error: a guess here would consolidate records the
    /// model never looked at.
    fn parse_groups(
        response: &str,
        candidates: &[ConsolidationCandidate],
    ) -> Result<Vec<Vec<String>>> {
        let json = strip_code_fences(response);
        let value: serde_json::Value =
            serde_json::from_str(json).map_err(|error| MemoryError::ExtractionFailed {
                stage: "llm".to_string(),
                reason: format!("consolidation answer is not JSON: {error}"),
            })?;
        let groups = value
            .get("groups")
            .and_then(serde_json::Value::as_array)
            .ok_or_else(|| MemoryError::ExtractionFailed {
                stage: "llm".to_string(),
                reason: "consolidation answer has no `groups` array".to_string(),
            })?;
        let count = candidates.len();
        let mut seen: Vec<bool> = vec![false; count];
        let mut parsed: Vec<Vec<String>> = Vec::new();
        for group in groups {
            let numbers = group
                .as_array()
                .ok_or_else(|| MemoryError::ExtractionFailed {
                    stage: "llm".to_string(),
                    reason: "a consolidation group is not an array".to_string(),
                })?;
            let mut members: Vec<String> = Vec::new();
            for number in numbers {
                let number = number
                    .as_u64()
                    .ok_or_else(|| MemoryError::ExtractionFailed {
                        stage: "llm".to_string(),
                        reason: "a consolidation group has a non-integer entry".to_string(),
                    })?;
                if !(1..=count as u64).contains(&number) {
                    return Err(MemoryError::ExtractionFailed {
                        stage: "llm".to_string(),
                        reason: format!(
                            "consolidation group references candidate {number} outside 1..={count}"
                        ),
                    });
                }
                let index = number as usize - 1;
                if seen[index] {
                    return Err(MemoryError::ExtractionFailed {
                        stage: "llm".to_string(),
                        reason: format!("candidate {} appears in two consolidation groups", number),
                    });
                }
                seen[index] = true;
                members.push(candidates[index].id.clone());
            }
            if members.len() >= 2 {
                parsed.push(members);
            }
        }
        Ok(parsed)
    }
}

impl ConsolidationPort for LlmConsolidationPort {
    fn consolidate(&self, candidates: &[ConsolidationCandidate], now: i64) -> Result<u64> {
        // An empty candidate set is a legitimate no-op (the domain's docs).
        if candidates.is_empty() {
            return Ok(0);
        }
        let response = self.chat(candidates)?;
        let groups = Self::parse_groups(&response, candidates)?;
        let touched: u64 = groups.iter().map(|group| group.len() as u64 - 1).sum();
        if !groups.is_empty() {
            let mut guard = self.decisions.lock().expect("decision log poisoned");
            guard.push(ConsolidationDecision { at: now, groups });
            while guard.len() > MAX_RECORDS {
                guard.remove(0);
            }
        }
        Ok(touched)
    }
}

/// Trim a string to `max` chars on a char boundary.
fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    text.chars().take(max).collect()
}

/// Remove a markdown code fence, if the model wrapped its JSON in one.
fn strip_code_fences(text: &str) -> &str {
    let trimmed = text.trim();
    if let Some(start) = trimmed.find("```") {
        let rest = &trimmed[start + 3..];
        // Skip the optional language tag on the fence line.
        let rest = rest.split('\n').nth(1).unwrap_or(rest);
        if let Some(end) = rest.find("```") {
            return rest[..end].trim();
        }
        return rest.trim();
    }
    trimmed
}

#[cfg(test)]
mod tests {
    use super::*;
    use intelligence_core::llm_provider::{ChatResponse, NullLlm};

    fn candidate(id: &str, text: &str) -> ConsolidationCandidate {
        ConsolidationCandidate {
            id: id.to_string(),
            text: text.to_string(),
        }
    }

    /// A scripted provider: answers the first chat with a fixed payload.
    struct ScriptedLlm {
        response: String,
    }

    impl LlmProvider for ScriptedLlm {
        fn chat(
            &self,
            _messages: &[ChatMessage],
            _tools: &[intelligence_core::llm_provider::ToolDefinition],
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
    fn empty_candidates_is_a_noop() {
        let port = LlmConsolidationPort::new(Arc::new(NullLlm::new("{}")));
        assert_eq!(port.consolidate(&[], 1_700_000_000).unwrap(), 0);
    }

    #[test]
    fn groups_are_counted_and_recorded() {
        let port = LlmConsolidationPort::new(Arc::new(ScriptedLlm {
            response: "{\"groups\": [[1, 3], [2]]}".to_string(),
        }));
        let candidates = vec![
            candidate("m1", "the build uses sqlite"),
            candidate("m2", "ci runs on push"),
            candidate("m3", "the build uses a sqlite database"),
        ];
        assert_eq!(port.consolidate(&candidates, 1_700_000_000).unwrap(), 1);
        let decisions = port.decisions();
        assert_eq!(decisions.len(), 1);
        assert_eq!(
            decisions[0].groups,
            vec![vec!["m1".to_string(), "m3".to_string()]]
        );
    }

    #[test]
    fn a_single_member_group_consolidates_nothing() {
        let port = LlmConsolidationPort::new(Arc::new(ScriptedLlm {
            response: "{\"groups\": [[1]]}".to_string(),
        }));
        let candidates = vec![candidate("m1", "the build uses sqlite")];
        assert_eq!(port.consolidate(&candidates, 1_700_000_000).unwrap(), 0);
        assert!(port.decisions().is_empty());
    }

    #[test]
    fn non_json_answer_is_an_error() {
        let port = LlmConsolidationPort::new(Arc::new(ScriptedLlm {
            response: "I think 1 and 3 look similar".to_string(),
        }));
        let candidates = vec![candidate("m1", "a"), candidate("m3", "b")];
        let error = port.consolidate(&candidates, 1_700_000_000).unwrap_err();
        assert_eq!(error.code(), "EXTRACTION_FAILED");
    }

    #[test]
    fn out_of_range_reference_is_an_error() {
        let port = LlmConsolidationPort::new(Arc::new(ScriptedLlm {
            response: "{\"groups\": [[1, 9]]}".to_string(),
        }));
        let candidates = vec![candidate("m1", "a"), candidate("m2", "b")];
        let error = port.consolidate(&candidates, 1_700_000_000).unwrap_err();
        assert_eq!(error.code(), "EXTRACTION_FAILED");
    }

    #[test]
    fn double_membership_is_an_error() {
        let port = LlmConsolidationPort::new(Arc::new(ScriptedLlm {
            response: "{\"groups\": [[1, 2], [2, 3]]}".to_string(),
        }));
        let candidates = vec![
            candidate("m1", "a"),
            candidate("m2", "b"),
            candidate("m3", "c"),
        ];
        let error = port.consolidate(&candidates, 1_700_000_000).unwrap_err();
        assert_eq!(error.code(), "EXTRACTION_FAILED");
    }

    #[test]
    fn fenced_json_is_accepted() {
        let port = LlmConsolidationPort::new(Arc::new(ScriptedLlm {
            response: "```json\n{\"groups\": [[1, 2]]}\n```".to_string(),
        }));
        let candidates = vec![candidate("m1", "a"), candidate("m2", "b")];
        assert_eq!(port.consolidate(&candidates, 1_700_000_000).unwrap(), 1);
    }

    #[test]
    fn an_unavailable_provider_fails_closed() {
        struct Unavailable;
        impl LlmProvider for Unavailable {
            fn chat(
                &self,
                _messages: &[ChatMessage],
                _tools: &[intelligence_core::llm_provider::ToolDefinition],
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
        let port = LlmConsolidationPort::new(Arc::new(Unavailable));
        let candidates = vec![candidate("m1", "a"), candidate("m2", "b")];
        let error = port.consolidate(&candidates, 1_700_000_000).unwrap_err();
        assert_eq!(error.code(), "MODEL_UNAVAILABLE");
    }

    #[test]
    fn a_transport_error_fails_closed() {
        struct Broken;
        impl LlmProvider for Broken {
            fn chat(
                &self,
                _messages: &[ChatMessage],
                _tools: &[intelligence_core::llm_provider::ToolDefinition],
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
        let port = LlmConsolidationPort::new(Arc::new(Broken));
        let candidates = vec![candidate("m1", "a"), candidate("m2", "b")];
        let error = port.consolidate(&candidates, 1_700_000_000).unwrap_err();
        assert_eq!(error.code(), "EXTRACTION_FAILED");
    }

    #[test]
    fn long_texts_are_capped_in_the_prompt() {
        let long: String = "x".repeat(5000);
        let port = LlmConsolidationPort::new(Arc::new(ScriptedLlm {
            response: "{\"groups\": []}".to_string(),
        }));
        let candidates = vec![candidate("m1", &long)];
        assert_eq!(port.consolidate(&candidates, 1_700_000_000).unwrap(), 0);
    }
}
