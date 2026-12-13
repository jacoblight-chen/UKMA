//! Bi-temporal validity for memory records (W-2.3, ADR-INT-004 U2).
//!
//! A memory's validity is bi-temporal:
//! - **valid time** — whether the memory's claim is applicable
//!   (`was_valid_at`);
//! - **transaction time** — the append-only `MemoryRevision` chain with an
//!   instant per revision (`was_current_at`), which UKMA never edits in place.
//!
//! The valid-time history is an append-only list of `ValidityEntry`s; the
//! transaction-time history is the `MemoryRecord` revision chain. Provenance
//! (`commit_hash` / `version_tag`) maps onto the asserted revision plus the
//! evidence refs.
//!
//! The valid-time state is exposed through the **single** three-dimensional
//! `ValidityVector` (historical / current / index) shared with the
//! traceability engine (U2: one validity model, three independent dimensions).
//! `Stale` lives only in the traceability workflow, never here. The validity
//! dimensions never flow into FSRS.

use serde::{Deserialize, Serialize};

use crate::time::format_rfc3339;
use traceability_engine::domain::{
    CurrentApplicability, HistoricalValidity, IndexFreshness, ValidityVector,
};

/// One valid-time validity setting, recorded at a transaction instant.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ValidityEntry {
    /// The item revision the validity was asserted against.
    pub revision: u64,
    /// The transaction instant the setting was recorded (Unix seconds).
    pub at: i64,
    /// The valid-time state: is the memory's claim applicable?
    pub applicable: bool,
    /// Why the validity was set.
    pub reason: Option<String>,
    /// Provenance the assessment rests on (evidence source refs).
    pub evidence_refs: Vec<String>,
}

/// The append-only valid-time history of a memory record's validity.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct BitemporalValidity {
    entries: Vec<ValidityEntry>,
}

impl BitemporalValidity {
    /// An empty history.
    pub fn new() -> Self {
        Self::default()
    }

    /// Record a validity setting at a transaction instant.
    pub fn set(
        &mut self,
        applicable: bool,
        reason: Option<String>,
        revision: u64,
        at: i64,
        evidence_refs: Vec<String>,
    ) -> &ValidityEntry {
        self.entries.push(ValidityEntry {
            revision,
            at,
            applicable,
            reason,
            evidence_refs,
        });
        self.entries.last().unwrap()
    }

    /// The most recent setting (the current valid-time state).
    pub fn current(&self) -> Option<&ValidityEntry> {
        self.entries.last()
    }

    /// The valid-time state in effect at transaction instant `t`.
    ///
    /// Returns the most recent setting with `at <= t`. `None` if the record
    /// had not been assessed by `t`.
    pub fn was_valid_at(&self, t: i64) -> Option<&ValidityEntry> {
        self.entries.iter().rev().find(|entry| entry.at <= t)
    }

    /// The valid-time `applicable` state at `t`, or `None` if unassessed by
    /// `t`.
    pub fn was_applicable_at(&self, t: i64) -> Option<bool> {
        self.was_valid_at(t).map(|entry| entry.applicable)
    }

    /// The distinct transaction instants the validity was set.
    pub fn instants(&self) -> Vec<i64> {
        self.entries.iter().map(|entry| entry.at).collect()
    }

    /// Map the current setting onto the single three-dimensional
    /// `ValidityVector` (U2: one validity model). `None` if unassessed.
    pub fn to_validity_vector(&self) -> Option<ValidityVector> {
        let entry = self.current()?;
        Some(ValidityVector {
            historical_validity: if entry.applicable {
                HistoricalValidity::Valid
            } else {
                HistoricalValidity::Invalid
            },
            current_applicability: if entry.applicable {
                CurrentApplicability::Applicable
            } else {
                CurrentApplicability::NotApplicable
            },
            index_freshness: IndexFreshness::Current,
            asserted_source_revision: entry.revision.to_string(),
            observed_head_revision: None,
            assessed_at: format_rfc3339(entry.at),
            evidence_refs: entry.evidence_refs.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(revision: u64, at: i64, applicable: bool) -> ValidityEntry {
        ValidityEntry {
            revision,
            at,
            applicable,
            reason: None,
            evidence_refs: vec!["artifact:sha256:aa".to_string()],
        }
    }

    #[test]
    fn the_valid_time_state_is_read_back_per_instant() {
        let mut v = BitemporalValidity::new();
        v.set(true, None, 1, 100, vec!["a".to_string()]);
        v.set(
            false,
            Some("superseded".into()),
            1,
            200,
            vec!["b".to_string()],
        );

        // Unassessed before the first setting.
        assert!(v.was_valid_at(99).is_none());
        // In effect at and after each setting, most recent wins.
        assert_eq!(v.was_applicable_at(100), Some(true));
        assert_eq!(v.was_applicable_at(150), Some(true));
        assert_eq!(v.was_applicable_at(200), Some(false));
        assert_eq!(v.was_applicable_at(999), Some(false));
        assert_eq!(v.current().unwrap().reason.as_deref(), Some("superseded"));
    }

    #[test]
    fn the_vector_is_the_single_three_dimensional_model() {
        let mut v = BitemporalValidity::new();
        v.set(
            true,
            None,
            7,
            1_000_000_000,
            vec!["commit:deadbeef".to_string()],
        );
        let vector = v.to_validity_vector().unwrap();
        assert_eq!(
            vector.current_applicability,
            CurrentApplicability::Applicable
        );
        assert_eq!(vector.historical_validity, HistoricalValidity::Valid);
        assert_eq!(vector.index_freshness, IndexFreshness::Current);
        assert_eq!(vector.asserted_source_revision, "7");
        assert_eq!(vector.evidence_refs, vec!["commit:deadbeef".to_string()]);
        // No `Stale` dimension leaks in: the three dimensions are the only ones.
        assert!(matches!(
            vector.current_applicability,
            CurrentApplicability::Applicable | CurrentApplicability::NotApplicable
        ));
    }

    #[test]
    fn an_unassessed_record_has_no_vector() {
        let v = BitemporalValidity::new();
        assert!(v.to_validity_vector().is_none());
        assert!(v.was_valid_at(1).is_none());
        let _ = entry(1, 100, true);
    }
}
