//! ReAct extraction loop (P3-T3, §7.5).
//!
//! Implements a single-LLM-call-with-tool-use extraction pattern:
//! 1. Build a prompt from conversation turns + memory type schemas.
//! 2. Call the LLM with tool definitions for each memory kind.
//! 3. Parse tool calls into structured extractions.
//! 4. Validate against schema and confidence thresholds.
//! 5. Return validated `ExtractedMemory` items ready for merge.

use crate::memory_schema::ExtractionConfig;
use intelligence_core::llm_provider::{ChatMessage, LlmProvider, ToolDefinition};
use memory_domain::domain::MemoryKind;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// A single extracted memory item before merging.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExtractedMemory {
    /// The memory kind.
    pub kind: MemoryKind,
    /// The structured payload (kind-specific fields).
    pub payload: serde_json::Value,
    /// Confidence score (0.0–1.0) from the LLM.
    pub confidence: f64,
    /// The source turn index this was extracted from.
    pub source_turn: u32,
    /// The model that produced this extraction.
    pub model_id: String,
}

impl ExtractedMemory {
    /// Create a new extraction.
    pub fn new(
        kind: MemoryKind,
        payload: serde_json::Value,
        confidence: f64,
        source_turn: u32,
        model_id: impl Into<String>,
    ) -> Self {
        Self {
            kind,
            payload,
            confidence,
            source_turn,
            model_id: model_id.into(),
        }
    }

    /// Derive an importance score (0.0–1.0) from confidence.
    pub fn importance(&self) -> f64 {
        self.confidence
    }
}

/// A single observation in the ReAct loop.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Observation {
    /// The action that produced this observation.
    pub action: String,
    /// The result/observation text.
    pub result: String,
    /// Whether the action succeeded.
    pub success: bool,
}

/// The state of one iteration in the ReAct loop.
#[derive(Debug, Clone)]
pub struct ReActStep {
    /// The thought/reasoning text.
    pub thought: String,
    /// The action taken.
    pub action: Option<ToolCallRecord>,
    /// The observation from the action.
    pub observation: Option<Observation>,
}

/// A recorded tool call within the ReAct loop.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolCallRecord {
    /// Tool name.
    pub name: String,
    /// Arguments.
    pub arguments: serde_json::Value,
}

/// The complete result of an extraction pass over a session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExtractionResult {
    /// All validated extractions.
    pub memories: Vec<ExtractedMemory>,
    /// Total LLM calls made.
    pub llm_calls: u32,
    /// Total tokens used.
    pub total_tokens: u64,
    /// Any errors encountered (non-fatal).
    pub warnings: Vec<String>,
}

/// The ReAct extraction engine.
pub struct ReactExtractor {
    llm: Arc<dyn LlmProvider>,
    config: ExtractionConfig,
    max_iterations: u32,
}

impl ReactExtractor {
    /// Create a new extractor.
    pub fn new(llm: Arc<dyn LlmProvider>, config: ExtractionConfig) -> Self {
        Self {
            llm,
            config,
            max_iterations: 3,
        }
    }

    /// Set the maximum number of ReAct iterations per turn.
    pub fn with_max_iterations(mut self, n: u32) -> Self {
        self.max_iterations = n;
        self
    }

    /// Run the extraction loop over a set of conversation turns.
    pub fn extract(&self, turns: &[TurnInput]) -> Result<ExtractionResult, ExtractionError> {
        let mut all_memories = Vec::new();
        let mut total_llm_calls = 0u32;
        let mut total_tokens = 0u64;
        let mut warnings = Vec::new();

        for (turn_idx, turn) in turns.iter().enumerate() {
            let turn_num = turn_idx as u32;

            // Build the system prompt with all schema instructions.
            let system_prompt = self.build_system_prompt();
            let user_prompt = self.build_user_prompt(turn);

            let messages = vec![
                ChatMessage::system(&system_prompt),
                ChatMessage::user(&user_prompt),
            ];

            // Build tool definitions from schemas.
            let tools = self.build_tool_definitions();

            // Single LLM call with tool use.
            let response = self
                .llm
                .chat(&messages, &tools, Some(4096), Some(0.2))
                .map_err(|e| ExtractionError::Llm(e.to_string()))?;

            total_llm_calls += 1;
            total_tokens +=
                response.prompt_tokens.unwrap_or(0) + response.completion_tokens.unwrap_or(0);

            // Parse tool calls into extractions.
            for tc in &response.tool_calls {
                match self.parse_tool_call(tc, turn_num) {
                    Ok(extractions) => {
                        for ex in extractions {
                            if ex.confidence >= self.config.min_confidence {
                                all_memories.push(ex);
                            } else {
                                warnings.push(format!(
                                    "low confidence ({:.2}) extraction skipped: {:?}",
                                    ex.confidence, ex.kind
                                ));
                            }
                        }
                    }
                    Err(e) => {
                        warnings.push(format!("tool call parse error: {e}"));
                    }
                }
            }

            // Also check if the content itself contains JSON extractions
            // (some models return JSON in content instead of tool_calls).
            if response.tool_calls.is_empty() && !response.content.is_empty() {
                if let Ok(extractions) =
                    self.parse_content_as_extractions(&response.content, turn_num)
                {
                    for ex in extractions {
                        if ex.confidence >= self.config.min_confidence {
                            all_memories.push(ex);
                        }
                    }
                }
            }
        }

        // Enforce global max per turn.
        if all_memories.len() > self.config.global_max_per_turn as usize {
            warnings.push(format!(
                "truncated {} extractions to global max {}",
                all_memories.len(),
                self.config.global_max_per_turn
            ));
            all_memories.truncate(self.config.global_max_per_turn as usize);
        }

        Ok(ExtractionResult {
            memories: all_memories,
            llm_calls: total_llm_calls,
            total_tokens,
            warnings,
        })
    }

    fn build_system_prompt(&self) -> String {
        let mut parts = vec![
            "You are a memory extraction engine. Analyze the conversation and extract \
             persistent memories using the provided tools.\n\n\
             Rules:\n\
             - Only extract information that is likely to be useful in future conversations.\n\
             - Do NOT extract trivial or transient information.\n\
             - Use the appropriate tool for each memory type.\n\
             - Provide a confidence score (0.0-1.0) for each extraction.\n\
             - If there is nothing worth extracting, do not call any tool.\n"
                .to_string(),
        ];
        for schema in &self.config.schemas {
            parts.push(format!(
                "\n## {} ({})\n{}\nFields: {}\n",
                schema.label,
                format!("{:?}", schema.kind).to_lowercase(),
                schema.prompt_fragment,
                schema
                    .fields
                    .iter()
                    .map(|f| format!(
                        "- {} ({}{})",
                        f.name,
                        f.json_type,
                        if f.required { " required" } else { "" }
                    ))
                    .collect::<Vec<_>>()
                    .join("\n")
            ));
        }
        parts.join("")
    }

    fn build_user_prompt(&self, turn: &TurnInput) -> String {
        format!(
            "Conversation turn {}:\nUser: {}\nAssistant: {}\n\nExtract any persistent memories from this exchange.",
            turn.index,
            turn.user_message,
            turn.assistant_message
        )
    }

    fn build_tool_definitions(&self) -> Vec<ToolDefinition> {
        self.config.schemas.iter().map(|s| {
            let params = serde_json::json!({
                "type": "object",
                "properties": s.fields.iter().map(|f| {
                    (f.name.clone(), serde_json::json!({
                        "type": f.json_type,
                        "description": f.description
                    }))
                }).collect::<serde_json::Map<String, serde_json::Value>>(),
                "required": s.fields.iter().filter(|f| f.required).map(|f| f.name.clone()).collect::<Vec<_>>()
            });
            ToolDefinition {
                name: format!("extract_{}", format!("{:?}", s.kind).to_lowercase()),
                parameters: params,
            }
        }).collect()
    }

    fn parse_tool_call(
        &self,
        tc: &intelligence_core::llm_provider::ToolCall,
        turn_num: u32,
    ) -> Result<Vec<ExtractedMemory>, String> {
        let kind_str = tc.name.strip_prefix("extract_").unwrap_or(&tc.name);
        let kind = parse_kind(kind_str).ok_or_else(|| format!("unknown kind: {kind_str}"))?;

        let schema = self
            .config
            .schemas
            .iter()
            .find(|s| s.kind == kind)
            .ok_or_else(|| format!("no schema for {kind_str}"))?;

        // Validate
        let errors = schema.validate(&tc.arguments);
        if !errors.is_empty() {
            return Err(format!("validation failed: {}", errors.join(", ")));
        }

        let confidence = tc
            .arguments
            .get("confidence")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.5);

        Ok(vec![ExtractedMemory::new(
            kind,
            tc.arguments.clone(),
            confidence,
            turn_num,
            self.llm.id().to_string(),
        )])
    }

    fn parse_content_as_extractions(
        &self,
        content: &str,
        turn_num: u32,
    ) -> Result<Vec<ExtractedMemory>, String> {
        let json: serde_json::Value = serde_json::from_str(content).map_err(|e| e.to_string())?;
        let arr = json.as_array().ok_or("expected array")?;
        let mut results = Vec::new();
        for item in arr {
            let kind_str = item.get("kind").and_then(|v| v.as_str()).unwrap_or("");
            let kind = match parse_kind(kind_str) {
                Some(k) => k,
                None => continue,
            };
            let confidence = item
                .get("confidence")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.5);
            let payload = item
                .get("payload")
                .cloned()
                .unwrap_or(serde_json::Value::Null);
            results.push(ExtractedMemory::new(
                kind,
                payload,
                confidence,
                turn_num,
                self.llm.id().to_string(),
            ));
        }
        Ok(results)
    }
}

/// Input for a single conversation turn.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TurnInput {
    /// Turn index.
    pub index: u32,
    /// The user's message.
    pub user_message: String,
    /// The assistant's response.
    pub assistant_message: String,
}

/// Error type for extraction.
#[derive(Debug, Clone)]
pub enum ExtractionError {
    /// An LLM error occurred.
    Llm(String),
    /// No valid extractions could be produced.
    NoExtractions,
}

impl std::fmt::Display for ExtractionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Llm(r) => write!(f, "LLM error: {r}"),
            Self::NoExtractions => write!(f, "no valid extractions"),
        }
    }
}

impl std::error::Error for ExtractionError {}

/// Parse a kind string back to MemoryKind.
fn parse_kind(s: &str) -> Option<MemoryKind> {
    match s {
        "working" => Some(MemoryKind::Working),
        "episodic" => Some(MemoryKind::Episodic),
        "semantic" => Some(MemoryKind::Semantic),
        "procedural" => Some(MemoryKind::Procedural),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use intelligence_core::llm_provider::NullLlm;

    #[test]
    fn extract_with_null_llm_produces_no_memories() {
        let llm = Arc::new(NullLlm::new("nothing to extract"));
        let extractor = ReactExtractor::new(llm, ExtractionConfig::default());
        let turns = vec![TurnInput {
            index: 0,
            user_message: "Hello".into(),
            assistant_message: "Hi there!".into(),
        }];
        let result = extractor.extract(&turns).unwrap();
        assert_eq!(result.memories.len(), 0);
        assert_eq!(result.llm_calls, 1);
    }

    #[test]
    fn parse_kind_round_trips() {
        assert_eq!(parse_kind("working"), Some(MemoryKind::Working));
        assert_eq!(parse_kind("episodic"), Some(MemoryKind::Episodic));
        assert_eq!(parse_kind("semantic"), Some(MemoryKind::Semantic));
        assert_eq!(parse_kind("procedural"), Some(MemoryKind::Procedural));
        assert_eq!(parse_kind("unknown"), None);
    }

    #[test]
    fn extracted_memory_importance_derives_from_confidence() {
        let m1 = ExtractedMemory::new(MemoryKind::Semantic, serde_json::json!({}), 0.9, 0, "test");
        assert!((m1.importance() - 0.9).abs() < f64::EPSILON);
        let m2 = ExtractedMemory::new(MemoryKind::Semantic, serde_json::json!({}), 0.5, 0, "test");
        assert!((m2.importance() - 0.5).abs() < f64::EPSILON);
    }
}
