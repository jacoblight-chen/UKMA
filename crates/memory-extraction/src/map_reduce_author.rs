//! A map-reduce implementation of the memory domain's `CompileAuthorPort`
//! (Phase 11, ADR-065 / ADR-090).
//!
//! [`LlmCompileAuthor`](crate::compile_author::LlmCompileAuthor) authors the
//! narrative in a single model call, which is correct for a budget-sized
//! source set but cannot grow: a very large compilation would push every
//! source into one prompt. [`MapReduceCompileAuthor`] scales that same
//! authoring to any size with two model stages:
//!
//! - **map** — the sources are chunked into batches of `batch_size`; the
//!   model authors a partial narrative per batch (the same per-source
//!   "preserve every fact and cite the record id" contract as the single-shot
//!   author);
//! - **reduce** — the partial narratives are merged into one coherent
//!   markdown document, still preserving every fact and citation.
//!
//! A small source set (≤ one batch) is the fast path: a single authoring
//! call, identical in behaviour to the single-shot author.
//!
//! Fail-closed (INV-06): an unavailable provider, or a map/reduce stage that
//! errors or comes back empty, is an error. The domain then serves the
//! deterministic rendering and records the warning — a quality regression,
//! never a silent degradation. The model never sees the API key.

use std::sync::Arc;

use intelligence_core::llm_provider::{ChatMessage, LlmError, LlmProvider};
use memory_domain::domain::{MemoryError, Result};
use memory_domain::service::CompileAuthorPort;

/// Default number of sources per map batch.
const DEFAULT_BATCH_SIZE: usize = 8;
/// Per-source text cap in the map prompt (chars), matching the single-shot
/// author so the two implementations agree on what the model sees per record.
const MAX_SOURCE_CHARS: usize = 2000;
/// A partial or final narrative shorter than this is "the model produced
/// nothing usable" (fail-closed).
const MIN_NARRATIVE_CHARS: usize = 40;

/// The per-batch authoring prompt (map stage).
const MAP_PROMPT: &str = "You write part of a knowledge document distilled from an \
agent's long-term memory. You are given numbered memory records (id, kind, text). \
Write ONE coherent markdown section that distills these records. Preserve every \
specific fact, number and identifier exactly as stated. Cite the record id in \
parentheses at the end of each distilled passage, e.g. (m1). Do not invent facts \
that are not in the records. Return ONLY the markdown section (no top-level title).";

/// The merge prompt (reduce stage).
const REDUCE_PROMPT: &str = "You are given several markdown sections that were each \
distilled from a disjoint set of an agent's memory records. Merge them into ONE \
coherent markdown document. Preserve every specific fact, number, identifier and \
record-id citation exactly as given; do not drop or invent facts. Reconcile \
overlapping material without contradiction. Return ONLY the merged markdown \
document, with a single top-level title.";

/// The map-reduce compile author (ADR-065: the domain never calls a model;
/// this bridge is the only place the model touches compile authoring).
pub struct MapReduceCompileAuthor {
    llm: Arc<dyn LlmProvider>,
    batch_size: usize,
}

impl MapReduceCompileAuthor {
    /// Wrap a shared provider with the default batch size.
    #[must_use]
    pub fn new(llm: Arc<dyn LlmProvider>) -> Self {
        Self {
            llm,
            batch_size: DEFAULT_BATCH_SIZE,
        }
    }

    /// Set the number of sources per map batch.
    #[must_use]
    pub fn with_batch_size(mut self, size: usize) -> Self {
        self.batch_size = size.max(1);
        self
    }

    fn map_chunk(&self, chunk: &[(String, String, String)]) -> Result<String> {
        let numbered = self.number(chunk);
        self.llm
            .chat(
                &[ChatMessage::system(MAP_PROMPT), ChatMessage::user(numbered)],
                &[],
                None,
                Some(0.2),
            )
            .map(|response| response.content.trim().to_string())
            .and_then(|text| ensure_nontrivial(text, "map"))
            .map_err(|error| to_memory_error(error))
    }

    fn reduce(&self, partials: &[String]) -> Result<String> {
        let merged = partials
            .iter()
            .enumerate()
            .map(|(index, part)| format!("## Part {}\n\n{}", index + 1, part))
            .collect::<Vec<_>>()
            .join("\n\n");
        self.llm
            .chat(
                &[ChatMessage::system(REDUCE_PROMPT), ChatMessage::user(merged)],
                &[],
                None,
                Some(0.2),
            )
            .map(|response| response.content.trim().to_string())
            .and_then(|text| ensure_nontrivial(text, "reduce"))
            .map_err(|error| to_memory_error(error))
    }
}

impl CompileAuthorPort for MapReduceCompileAuthor {
    fn author(&self, sources: &[(String, String, String)]) -> Result<String> {
        if sources.is_empty() {
            return Err(MemoryError::ExtractionFailed {
                stage: "llm".to_string(),
                reason: "no cited sources to author a narrative from".to_string(),
            });
        }
        if !self.llm.available() {
            return Err(MemoryError::ModelUnavailable {
                profile: "map_reduce_author".to_string(),
            });
        }
        // Fast path: one batch is a single authoring call (same contract as the
        // single-shot author, so a small compilation is byte-stable in shape).
        if sources.len() <= self.batch_size {
            return self.map_chunk(sources).map(|text| text);
        }
        // Map.
        let batches = (sources.len() + self.batch_size - 1) / self.batch_size;
        let mut partials: Vec<String> = Vec::with_capacity(batches);
        for chunk in sources.chunks(self.batch_size) {
            partials.push(self.map_chunk(chunk)?);
        }
        // Reduce (a single-batch map already returned on the fast path, so
        // here there are always at least two parts to merge).
        self.reduce(&partials)
    }
}

impl MapReduceCompileAuthor {
    fn number(&self, sources: &[(String, String, String)]) -> String {
        sources
            .iter()
            .enumerate()
            .map(|(index, (id, kind, text))| {
                let text = truncate_chars(text, MAX_SOURCE_CHARS);
                format!(
                    "{index_plus_one}. [{kind}] ({id}) {text}",
                    index_plus_one = index + 1
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// Trim a string to `max` chars on a char boundary.
fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    text.chars().take(max).collect()
}

/// Fail-closed: a narrative shorter than the floor is "nothing usable".
fn ensure_nontrivial(text: String, stage: &str) -> std::result::Result<String, LlmError> {
    if text.chars().count() < MIN_NARRATIVE_CHARS {
        return Err(LlmError::ParseFailure {
            reason: format!("{stage} produced no usable narrative"),
        });
    }
    Ok(text)
}

/// Map a transport/unavailable LLM error to the domain's error type.
fn to_memory_error(error: LlmError) -> MemoryError {
    match error {
        LlmError::Unavailable { .. } => MemoryError::ModelUnavailable {
            profile: "map_reduce_author".to_string(),
        },
        other => MemoryError::ExtractionFailed {
            stage: "llm".to_string(),
            reason: other.to_string(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use intelligence_core::llm_provider::LlmResult;

    /// A scripted provider that records the calls it receives. Each call
    /// returns a nontrivial markdown body, so map and reduce both succeed.
    struct ScriptedLlm {
        calls: Mutex<Vec<String>>,
    }

    impl ScriptedLlm {
        fn new() -> Self {
            Self {
                calls: Mutex::new(Vec::new()),
            }
        }
    }

    impl LlmProvider for ScriptedLlm {
        fn chat(
            &self,
            messages: &[ChatMessage],
            _tools: &[intelligence_core::llm_provider::ToolDefinition],
            _max_tokens: Option<u32>,
            _temperature: Option<f32>,
        ) -> LlmResult<intelligence_core::llm_provider::ChatResponse> {
            let user = messages
                .iter()
                .find(|m| m.role == "user")
                .map(|m| m.content.clone())
                .unwrap_or_default();
            self.calls.lock().unwrap().push(user);
            Ok(intelligence_core::llm_provider::ChatResponse {
                content: "The migration uses Flyway; the API base URL is configurable \
                        and the retry budget is 3. (m1)".to_string(),
                tool_calls: Vec::new(),
                prompt_tokens: Some(0),
                completion_tokens: Some(0),
            })
        }
        fn available(&self) -> bool {
            true
        }
        fn id(&self) -> &str {
            "scripted-llm"
        }
    }

    /// An unavailable provider (fail-closed path).
    struct UnavailableLlm;

    impl LlmProvider for UnavailableLlm {
        fn chat(
            &self,
            _m: &[ChatMessage],
            _t: &[intelligence_core::llm_provider::ToolDefinition],
            _mt: Option<u32>,
            _te: Option<f32>,
        ) -> LlmResult<intelligence_core::llm_provider::ChatResponse> {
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

    fn sources(n: usize) -> Vec<(String, String, String)> {
        (0..n)
            .map(|i| {
                (
                    format!("m{i}"),
                    "episode".to_string(),
                    format!("The fact {i} is recorded with identifier X{i}."),
                )
            })
            .collect()
    }

    #[test]
    fn a_small_source_set_is_a_single_call() {
        let llm = Arc::new(ScriptedLlm::new());
        let author = MapReduceCompileAuthor::new(llm.clone());
        let out = author.author(&sources(3)).unwrap();
        assert!(out.chars().count() >= MIN_NARRATIVE_CHARS);
        assert_eq!(llm.calls.lock().unwrap().len(), 1, "one map call, no reduce");
    }

    #[test]
    fn a_large_source_set_maps_then_reduces() {
        let llm = Arc::new(ScriptedLlm::new());
        let author = MapReduceCompileAuthor::new(llm.clone()).with_batch_size(2);
        // 5 sources / batch 2 => 3 map calls + 1 reduce = 4 calls.
        let out = author.author(&sources(5)).unwrap();
        assert!(out.chars().count() >= MIN_NARRATIVE_CHARS);
        assert_eq!(
            llm.calls.lock().unwrap().len(),
            4,
            "3 map calls + 1 reduce"
        );
    }

    #[test]
    fn an_unavailable_provider_fails_closed() {
        let author = MapReduceCompileAuthor::new(Arc::new(UnavailableLlm));
        assert!(
            matches!(
                author.author(&sources(2)),
                Err(MemoryError::ModelUnavailable { .. })
            )
        );
    }

    #[test]
    fn an_empty_source_list_is_an_error() {
        let author = MapReduceCompileAuthor::new(Arc::new(ScriptedLlm::new()));
        assert!(author.author(&[]).is_err());
    }

    #[test]
    fn a_map_stage_that_returns_too_little_fails_closed() {
        // A provider that returns a too-short body on the first (map) call.
        struct ShortLlm;
        impl LlmProvider for ShortLlm {
            fn chat(
                &self,
                _m: &[ChatMessage],
                _t: &[intelligence_core::llm_provider::ToolDefinition],
                _mt: Option<u32>,
                _te: Option<f32>,
            ) -> LlmResult<intelligence_core::llm_provider::ChatResponse> {
                Ok(intelligence_core::llm_provider::ChatResponse {
                    content: "too short".to_string(),
                    tool_calls: Vec::new(),
                    prompt_tokens: Some(0),
                    completion_tokens: Some(0),
                })
            }
            fn available(&self) -> bool {
                true
            }
            fn id(&self) -> &str {
                "short-llm"
            }
        }
        let author = MapReduceCompileAuthor::new(Arc::new(ShortLlm));
        assert!(author.author(&sources(2)).is_err());
    }
}
