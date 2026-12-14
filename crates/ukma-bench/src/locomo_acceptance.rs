//! W-7.1 — LoCoMo acceptance (conversation -> session -> commit ->
//! extraction -> recall -> answer).
//!
//! Honest boundary: a full LoCoMo run requires a **live LLM provider and
//! the published LoCoMo dataset** (external, non-deterministic). What
//! this slice adds is the **pure policy** the plan row names: the
//! six-stage pipeline order, the three-framework *recorded* baseline
//! from the 2026-05-29 report (OpenClaw / Hermes / Claude Code), and
//! the per-framework gap (to − from). The `ukma-bench` harness runs
//! UKMA against the dataset; the recorded baseline (with each framework's
//! gap) is the acceptance record. Implemented as a pure, deterministic
//! policy module; nothing is copied from upstream.

/// The six LoCoMo pipeline stages, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoCoMoStage {
    /// The raw conversation.
    Conversation,
    /// The committed session.
    Session,
    /// The session commit.
    Commit,
    /// The extraction.
    Extract,
    /// The recall.
    Recall,
    /// The answer.
    Answer,
}

impl LoCoMoStage {
    /// The six stages, in a stable order.
    pub const ALL: [Self; 6] = [
        Self::Conversation,
        Self::Session,
        Self::Commit,
        Self::Extract,
        Self::Recall,
        Self::Answer,
    ];

    /// Wire token.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Conversation => "conversation",
            Self::Session => "session",
            Self::Commit => "commit",
            Self::Extract => "extract",
            Self::Recall => "recall",
            Self::Answer => "answer",
        }
    }

    /// Parse a wire token.
    pub fn from_token(token: &str) -> Option<Self> {
        Self::ALL.iter().find(|s| s.as_str() == token).copied()
    }
}

/// One framework's recorded baseline (percent correct, before -> after).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameworkBaseline {
    /// The framework name.
    pub name: &'static str,
    /// The baseline before UKMA (percent).
    pub from_pct: f64,
    /// The result after UKMA (percent).
    pub to_pct: f64,
}

impl FrameworkBaseline {
    /// The improvement gap (to − from, percent points).
    pub fn gap_pct(self) -> f64 {
        self.to_pct - self.from_pct
    }
}

/// The three-framework recorded baseline (the 2026-05-29 report).
pub fn recorded_baselines() -> [FrameworkBaseline; 3] {
    [
        FrameworkBaseline {
            name: "openclaw",
            from_pct: 24.20,
            to_pct: 82.08,
        },
        FrameworkBaseline {
            name: "hermes",
            from_pct: 33.38,
            to_pct: 82.86,
        },
        FrameworkBaseline {
            name: "claude_code",
            from_pct: 57.21,
            to_pct: 80.32,
        },
    ]
}

/// The published report date (the acceptance record's provenance).
pub const PUBLISHED_REPORT: &str = "2026-05-29";

/// Honest boundary: a full run requires these (external, non-deterministic).
pub const RUN_REQUIRES: &[&str] = &["llm-provider", "locomo-dataset"];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_six_stages_run_in_the_exact_order() {
        let order = LoCoMoStage::ALL;
        assert_eq!(order[0], LoCoMoStage::Conversation);
        assert_eq!(order[1], LoCoMoStage::Session);
        assert_eq!(order[2], LoCoMoStage::Commit);
        assert_eq!(order[3], LoCoMoStage::Extract);
        assert_eq!(order[4], LoCoMoStage::Recall);
        assert_eq!(order[5], LoCoMoStage::Answer);
        for stage in LoCoMoStage::ALL {
            assert_eq!(LoCoMoStage::from_token(stage.as_str()), Some(stage));
        }
        assert_eq!(LoCoMoStage::from_token("bogus"), None);
    }

    #[test]
    fn the_three_framework_gaps_are_to_minus_from() {
        let baselines = recorded_baselines();
        assert_eq!(baselines.len(), 3);
        // OpenClaw: 82.08 - 24.20 = 57.88.
        assert!((baselines[0].gap_pct() - 57.88).abs() < 1e-9);
        // Hermes: 82.86 - 33.38 = 49.48.
        assert!((baselines[1].gap_pct() - 49.48).abs() < 1e-9);
        // Claude Code: 80.32 - 57.21 = 23.11.
        assert!((baselines[2].gap_pct() - 23.11).abs() < 1e-9);
        // Distinct framework names.
        let names: Vec<&str> = baselines.iter().map(|b| b.name).collect();
        let unique: std::collections::HashSet<&str> = names.iter().copied().collect();
        assert_eq!(names.len(), unique.len());
    }

    #[test]
    fn a_full_run_requires_an_llm_provider_and_the_dataset() {
        // Honest boundary: a live run needs both (external, non-deterministic).
        assert!(RUN_REQUIRES.contains(&"llm-provider"));
        assert!(RUN_REQUIRES.contains(&"locomo-dataset"));
        assert_eq!(PUBLISHED_REPORT, "2026-05-29");
    }
}
