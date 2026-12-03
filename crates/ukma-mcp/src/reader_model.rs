//! Reader-model adapter (M9-S16-T7).
//!
//! Defines the port for a model that reads and scores memory records during
//! evaluation. The default `NullReaderModel` returns a neutral score so the
//! eval pipeline can run without a real model; a deployment wires in a real
//! implementation by replacing the port.

use serde::{Deserialize, Serialize};

/// A single record to be scored by the reader model.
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
    /// Optional explanation from the model.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rationale: Option<String>,
}

/// The port a reader model implements.
pub trait ReaderModelPort: Send + Sync {
    /// Model identifier recorded in eval provenance.
    fn model_id(&self) -> &str;

    /// Whether the model is available right now.
    fn available(&self) -> bool;

    /// Score a batch of records against a query.
    fn score(
        &self,
        query: &str,
        records: &[ReaderInput],
    ) -> Result<Vec<ReaderScore>, ReaderModelError>;
}

/// Why a reader-model call failed.
#[derive(Debug, Clone, PartialEq)]
pub enum ReaderModelError {
    /// The model is not deployed or not reachable.
    Unavailable,
    /// The model returned a malformed response.
    MalformedResponse(String),
}

impl std::fmt::Display for ReaderModelError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unavailable => write!(f, "reader model unavailable"),
            Self::MalformedResponse(msg) => write!(f, "malformed response: {msg}"),
        }
    }
}

impl std::error::Error for ReaderModelError {}

/// A no-op reader model that returns a neutral 0.5 score for every record.
/// Use this in development and tests where no real model is deployed.
pub struct NullReaderModel;

impl ReaderModelPort for NullReaderModel {
    fn model_id(&self) -> &str {
        "null-reader/1"
    }

    fn available(&self) -> bool {
        true
    }

    fn score(
        &self,
        _query: &str,
        records: &[ReaderInput],
    ) -> Result<Vec<ReaderScore>, ReaderModelError> {
        Ok(records
            .iter()
            .map(|record| ReaderScore {
                memory_id: record.memory_id.clone(),
                score: 0.5,
                rationale: Some("neutral score (no model deployed)".to_string()),
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn null_reader_scores_neutral() {
        let model = NullReaderModel;
        assert_eq!(model.model_id(), "null-reader/1");
        assert!(model.available());
        let inputs = vec![
            ReaderInput {
                memory_id: "m1".into(),
                summary: "s1".into(),
                content: "c1".into(),
            },
            ReaderInput {
                memory_id: "m2".into(),
                summary: "s2".into(),
                content: "c2".into(),
            },
        ];
        let scores = model.score("query", &inputs).unwrap();
        assert_eq!(scores.len(), 2);
        assert!((scores[0].score - 0.5).abs() < f64::EPSILON);
        assert!((scores[1].score - 0.5).abs() < f64::EPSILON);
    }

    #[test]
    fn error_display() {
        assert_eq!(
            ReaderModelError::Unavailable.to_string(),
            "reader model unavailable"
        );
        assert!(ReaderModelError::MalformedResponse("x".into())
            .to_string()
            .contains("x"));
    }
}
