//! Memory type schema system (P3-T2, §7.5).
//!
//! Defines per-type extraction schemas that tell the LLM what to look for
//! and how to structure the output. Each `MemoryTypeSchema` maps a
//! `MemoryKind` to its extraction prompt fragment, required fields, and
//! validation rules.

use memory_domain::domain::MemoryKind;
use serde::{Deserialize, Serialize};

/// A single field definition within a memory type schema.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FieldDef {
    /// Field name (used as JSON key in extraction output).
    pub name: String,
    /// Human-readable description shown to the LLM.
    pub description: String,
    /// Whether this field is required in the output.
    pub required: bool,
    /// Expected JSON type: "string", "number", "boolean", "array", "object".
    pub json_type: String,
}

impl FieldDef {
    /// Create a new field definition.
    pub fn new(
        name: impl Into<String>,
        description: impl Into<String>,
        required: bool,
        json_type: impl Into<String>,
    ) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            required,
            json_type: json_type.into(),
        }
    }
}

/// A complete extraction schema for one memory kind.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryTypeSchema {
    /// The memory kind this schema applies to.
    pub kind: MemoryKind,
    /// Short label shown in prompts.
    pub label: String,
    /// Instruction fragment appended to the extraction prompt.
    pub prompt_fragment: String,
    /// Fields the LLM must produce.
    pub fields: Vec<FieldDef>,
    /// Minimum importance score (0.0–1.0) for this kind.
    pub min_importance: f64,
    /// Maximum number of extractions per session turn for this kind.
    pub max_per_turn: u32,
}

impl MemoryTypeSchema {
    /// Build the default set of schemas for all 4 memory kinds.
    pub fn default_schemas() -> Vec<Self> {
        vec![
            Self {
                kind: MemoryKind::Working,
                label: "Working".into(),
                prompt_fragment: "Extract working memory: session-scoped context, active tasks, recent decisions, and in-progress state that should persist across turns within this session.".into(),
                fields: vec![
                    FieldDef::new("content", "The working memory content", true, "string"),
                    FieldDef::new("context", "Session or task context", false, "string"),
                    FieldDef::new("ttl_minutes", "Suggested TTL in minutes", false, "number"),
                    FieldDef::new("confidence", "Confidence 0.0-1.0", true, "number"),
                ],
                min_importance: 0.2,
                max_per_turn: 10,
            },
            Self {
                kind: MemoryKind::Episodic,
                label: "Episode".into(),
                prompt_fragment: "Extract significant events: what happened, who was involved, outcomes, and why it matters. Include timestamps and participants.".into(),
                fields: vec![
                    FieldDef::new("event", "What happened (one sentence)", true, "string"),
                    FieldDef::new("participants", "People or entities involved", true, "array"),
                    FieldDef::new("outcome", "The outcome or result", false, "string"),
                    FieldDef::new("significance", "Why this event matters", false, "string"),
                    FieldDef::new("confidence", "Confidence 0.0-1.0", true, "number"),
                ],
                min_importance: 0.4,
                max_per_turn: 5,
            },
            Self {
                kind: MemoryKind::Semantic,
                label: "Fact".into(),
                prompt_fragment: "Extract verifiable facts, concepts, definitions, and relationships. Include specific names, dates, numbers, and evidence.".into(),
                fields: vec![
                    FieldDef::new("subject", "The entity or person the fact is about", true, "string"),
                    FieldDef::new("predicate", "The relationship or action", true, "string"),
                    FieldDef::new("object", "The object or result", true, "string"),
                    FieldDef::new("evidence", "Supporting evidence or source", false, "string"),
                    FieldDef::new("confidence", "Confidence 0.0-1.0", true, "number"),
                ],
                min_importance: 0.3,
                max_per_turn: 10,
            },
            Self {
                kind: MemoryKind::Procedural,
                label: "Procedure".into(),
                prompt_fragment: "Extract procedures, workflows, and step-by-step instructions. Capture the sequence of actions, preconditions, and expected outcomes.".into(),
                fields: vec![
                    FieldDef::new("title", "Short title of the procedure", true, "string"),
                    FieldDef::new("steps", "Ordered list of steps", true, "array"),
                    FieldDef::new("preconditions", "Conditions that must hold before starting", false, "array"),
                    FieldDef::new("outcome", "Expected result after completion", false, "string"),
                    FieldDef::new("confidence", "Confidence 0.0-1.0", true, "number"),
                ],
                min_importance: 0.5,
                max_per_turn: 3,
            },
        ]
    }

    /// Validate an extraction output against this schema.
    pub fn validate(&self, output: &serde_json::Value) -> Vec<String> {
        let mut errors = Vec::new();
        for field in &self.fields {
            if field.required && !output.get(&field.name).is_some() {
                errors.push(format!("missing required field '{}'", field.name));
            }
        }
        errors
    }

    /// The seven built-in memory types of §21.1, each mapped onto the memory
    /// kind that stores it.
    ///
    /// The four kinds are the *storage* taxonomy; the seven types are the
    /// *extraction* taxonomy a prompt can ask for. Keeping them separate is what
    /// lets a caller ask for "cases" and still land on `episodic` storage.
    pub fn builtin_types() -> Vec<MemoryType> {
        vec![
            MemoryType::new(
                "profile",
                MemoryKind::Semantic,
                "Stable attributes of a person or system: role, stack, constraints.",
            ),
            MemoryType::new(
                "preferences",
                MemoryKind::Semantic,
                "How the user wants work done: style, format, verbosity, tooling.",
            ),
            MemoryType::new(
                "entities",
                MemoryKind::Semantic,
                "Named things and how they relate: services, repositories, owners.",
            ),
            MemoryType::new(
                "events",
                MemoryKind::Episodic,
                "Something that happened at a point in time, with participants.",
            ),
            MemoryType::new(
                "cases",
                MemoryKind::Episodic,
                "A problem and the resolution that worked, reusable as precedent.",
            ),
            MemoryType::new(
                "trajectories",
                MemoryKind::Procedural,
                "The concrete sequence of actions that produced an outcome.",
            ),
            MemoryType::new(
                "experiences",
                MemoryKind::Procedural,
                "A distilled lesson: what to do, what to avoid, and why.",
            ),
        ]
    }
}

/// One of the seven built-in extraction types (§21.1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryType {
    /// Type name, e.g. `preferences`.
    pub name: String,
    /// Storage kind the type lands on.
    pub kind: MemoryKind,
    /// What the extractor should look for.
    pub prompt_fragment: String,
}

impl MemoryType {
    /// Create a type descriptor.
    pub fn new(
        name: impl Into<String>,
        kind: MemoryKind,
        prompt_fragment: impl Into<String>,
    ) -> Self {
        Self {
            name: name.into(),
            kind,
            prompt_fragment: prompt_fragment.into(),
        }
    }
}

/// The full extraction configuration for a session.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtractionConfig {
    /// Schemas for all enabled memory kinds.
    pub schemas: Vec<MemoryTypeSchema>,
    /// Global maximum extractions per turn across all kinds.
    pub global_max_per_turn: u32,
    /// Minimum overall confidence threshold (0.0–1.0).
    pub min_confidence: f64,
}

impl Default for ExtractionConfig {
    fn default() -> Self {
        Self {
            schemas: MemoryTypeSchema::default_schemas(),
            global_max_per_turn: 20,
            min_confidence: 0.5,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_schemas_cover_all_kinds() {
        let schemas = MemoryTypeSchema::default_schemas();
        assert_eq!(schemas.len(), 4);
        let kinds: Vec<MemoryKind> = schemas.iter().map(|s| s.kind).collect();
        assert!(kinds.contains(&MemoryKind::Working));
        assert!(kinds.contains(&MemoryKind::Episodic));
        assert!(kinds.contains(&MemoryKind::Semantic));
        assert!(kinds.contains(&MemoryKind::Procedural));
    }

    #[test]
    fn schema_validation_catches_missing_fields() {
        let schemas = MemoryTypeSchema::default_schemas();
        // schemas[2] is Semantic (Fact) — requires subject, predicate, object, confidence
        let semantic = &schemas[2];
        let incomplete = serde_json::json!({"subject": "Alice"});
        let errors = semantic.validate(&incomplete);
        assert!(!errors.is_empty());
        assert!(errors.iter().any(|e| e.contains("predicate")));
    }

    #[test]
    fn schema_validation_passes_complete_output() {
        let schemas = MemoryTypeSchema::default_schemas();
        let semantic = &schemas[2];
        let complete = serde_json::json!({
            "subject": "Alice",
            "predicate": "wrote",
            "object": "a book",
            "confidence": 0.9
        });
        let errors = semantic.validate(&complete);
        assert!(errors.is_empty());
    }

    #[test]
    fn the_seven_builtin_types_cover_three_kinds() {
        let types = MemoryTypeSchema::builtin_types();
        assert_eq!(types.len(), 7);
        let names: Vec<&str> = types.iter().map(|item| item.name.as_str()).collect();
        for expected in [
            "profile",
            "preferences",
            "entities",
            "events",
            "cases",
            "trajectories",
            "experiences",
        ] {
            assert!(names.contains(&expected), "{expected} missing");
        }
        // Every built-in type lands on a kind the extractor knows about.
        let kinds: Vec<MemoryKind> = MemoryTypeSchema::default_schemas()
            .iter()
            .map(|schema| schema.kind)
            .collect();
        for item in &types {
            assert!(kinds.contains(&item.kind), "{} has no kind", item.name);
            assert!(!item.prompt_fragment.trim().is_empty());
        }
    }

    #[test]
    fn extraction_config_defaults_are_sane() {
        let config = ExtractionConfig::default();
        assert_eq!(config.schemas.len(), 4);
        assert_eq!(config.global_max_per_turn, 20);
        assert!((config.min_confidence - 0.5).abs() < f64::EPSILON);
    }
}
