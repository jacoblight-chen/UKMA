//! W-7.3 — RAG acceptance (Qasper / SyllabusQA / FinanceBench).
//!
//! Honest boundary: a full RAG run requires a **live LLM provider
//! (the Qasper 0–4 judge) and the published datasets** (external,
//! non-deterministic). What this slice adds is the **pure policy**
//! the plan row names: the three datasets, the five-metric set (F1,
//! evidence Recall, Qasper 0–4 judge, latency, tokens), and the
//! danger-confirmation flow (`all` / `del` recursive delete of
//! `viking://resources` requires an explicit confirmation — danger,
//! not silent: an unconfirmed delete is refused). Implemented as a
//! pure, deterministic policy module; nothing is copied from
//! upstream.

/// The three RAG datasets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RagDataset {
    /// Qasper.
    Qasper,
    /// SyllabusQA.
    SyllabusQA,
    /// FinanceBench.
    FinanceBench,
}

impl RagDataset {
    /// The three datasets, in a stable order.
    pub const ALL: [Self; 3] = [Self::Qasper, Self::SyllabusQA, Self::FinanceBench];

    /// Wire token.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Qasper => "qasper",
            Self::SyllabusQA => "syllabusqa",
            Self::FinanceBench => "financebench",
        }
    }

    /// Parse a wire token.
    pub fn from_token(token: &str) -> Option<Self> {
        Self::ALL.iter().find(|d| d.as_str() == token).copied()
    }
}

/// The five RAG metrics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RagMetric {
    /// F1 score.
    F1,
    /// Evidence recall.
    EvidenceRecall,
    /// The Qasper 0–4 judge.
    QasperJudge,
    /// Latency.
    Latency,
    /// Token count.
    Tokens,
}

impl RagMetric {
    /// The five metrics, in a stable order.
    pub const ALL: [Self; 5] = [
        Self::F1,
        Self::EvidenceRecall,
        Self::QasperJudge,
        Self::Latency,
        Self::Tokens,
    ];

    /// Wire token.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::F1 => "f1",
            Self::EvidenceRecall => "evidence_recall",
            Self::QasperJudge => "qasper_judge",
            Self::Latency => "latency",
            Self::Tokens => "tokens",
        }
    }

    /// Parse a wire token.
    pub fn from_token(token: &str) -> Option<Self> {
        Self::ALL.iter().find(|m| m.as_str() == token).copied()
    }
}

/// The recursive-delete target (the namespace whose `all` / `del` is
/// the danger operation).
pub const DELETE_TARGET: &str = "viking://resources";

/// The delete decision (danger, not silent).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeleteDecision {
    /// An explicit confirmation was given — proceed.
    Confirmed,
    /// No confirmation — refused (danger is never silent).
    Refused,
}

/// The danger-confirmation flow: `all` / `del` recursive delete of
/// `viking://resources` proceeds **only** on an explicit confirmation;
/// otherwise it is refused (never silent).
pub fn confirm_recursive_delete(explicit_confirmation: bool) -> DeleteDecision {
    if explicit_confirmation {
        DeleteDecision::Confirmed
    } else {
        DeleteDecision::Refused
    }
}

/// Honest boundary: a full run requires these (external, non-deterministic).
pub const RUN_REQUIRES: &[&str] = &["llm-provider", "qasper-dataset"];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_three_datasets_round_trip() {
        for dataset in RagDataset::ALL {
            assert_eq!(RagDataset::from_token(dataset.as_str()), Some(dataset));
        }
        assert_eq!(RagDataset::from_token("bogus"), None);
        // Distinct tokens.
        let tokens: Vec<&str> = RagDataset::ALL.iter().map(|d| d.as_str()).collect();
        let unique: std::collections::HashSet<&str> = tokens.iter().copied().collect();
        assert_eq!(tokens.len(), unique.len());
    }

    #[test]
    fn the_five_metrics_round_trip_with_distinct_tokens() {
        for metric in RagMetric::ALL {
            assert_eq!(RagMetric::from_token(metric.as_str()), Some(metric));
        }
        assert_eq!(RagMetric::from_token("bogus"), None);
        // The full metric set (the acceptance "metrics set complete").
        assert_eq!(RagMetric::ALL.len(), 5);
        let tokens: Vec<&str> = RagMetric::ALL.iter().map(|m| m.as_str()).collect();
        let unique: std::collections::HashSet<&str> = tokens.iter().copied().collect();
        assert_eq!(tokens.len(), unique.len());
    }

    #[test]
    fn an_unconfirmed_recursive_delete_is_refused_and_a_confirmed_one_proceeds() {
        // Danger, not silent: no confirmation -> refused.
        assert_eq!(confirm_recursive_delete(false), DeleteDecision::Refused);
        // Explicit confirmation -> proceed.
        assert_eq!(confirm_recursive_delete(true), DeleteDecision::Confirmed);
        assert_eq!(DELETE_TARGET, "viking://resources");
    }

    #[test]
    fn a_full_run_requires_an_llm_provider_and_the_dataset() {
        assert!(RUN_REQUIRES.contains(&"llm-provider"));
        assert!(RUN_REQUIRES.contains(&"qasper-dataset"));
    }
}
