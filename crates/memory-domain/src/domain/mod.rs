//! Canonical memory types (§21, §34.1) and the request/response shapes of the
//! memory operations (§34.2).
//!
//! Wire forms follow §34.1 (`'working'|'episodic'|...`) rather than the §21.1
//! envelope example (`"WORKING"`): §34 is the normative catalog for the domain
//! API and §21.1 is an illustrative envelope. The mapping is recorded in
//! ADR-051 (D-01).

use serde::{Deserialize, Serialize};

use crate::summary::Freshness;
use std::fmt;

use crate::time::TimeError;

pub mod chat;
pub mod core;
pub mod gateway;
pub mod oauth;
pub mod ops;
pub mod sessions;
pub mod snapshot;
pub mod types;
pub mod views;

// M9-S18-T5: the privacy wire types live in `domain_privacy.rs`; they are
// re-exported here so every `crate::domain::Privacy*` path is unchanged.
pub use crate::domain_privacy::{
    PrivacyActivate, PrivacyConfigView, PrivacyDetectionView, PrivacyEntry, PrivacyEntryView,
    PrivacyGet, PrivacyRuleView, PrivacyScan, PrivacyScanResult, PrivacyStateView, PrivacyUpsert,
};

pub use self::chat::*;
pub use self::core::*;
pub use self::gateway::*;
pub use self::oauth::*;
pub use self::ops::*;
pub use self::sessions::*;
pub use self::snapshot::*;
pub use self::types::*;
pub use self::views::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_kind_wire_form_is_lowercase_per_section_34() {
        assert_eq!(
            serde_json::to_string(&MemoryKind::Episodic).unwrap(),
            "\"episodic\""
        );
        assert_eq!(
            serde_json::to_string(&WorkingState::Paged).unwrap(),
            "\"paged\""
        );
        assert_eq!(
            serde_json::to_string(&EpisodeState::Tombstoned).unwrap(),
            "\"tombstoned\""
        );
        assert_eq!(
            serde_json::to_string(&AgentStatus::TimedOut).unwrap(),
            "\"timed_out\""
        );
        assert_eq!(
            serde_json::to_string(&PagingStatus::PagedOut).unwrap(),
            "\"paged_out\""
        );
    }

    #[test]
    fn agent_status_reports_terminal_states() {
        for status in [
            AgentStatus::Completed,
            AgentStatus::Partial,
            AgentStatus::Failed,
            AgentStatus::Cancelled,
            AgentStatus::TimedOut,
        ] {
            assert!(status.is_terminal(), "{}", status.as_str());
        }
        for status in [
            AgentStatus::Starting,
            AgentStatus::Running,
            AgentStatus::Waiting,
            AgentStatus::Folding,
            AgentStatus::Sealed,
            AgentStatus::CleanupEligible,
        ] {
            assert!(!status.is_terminal(), "{}", status.as_str());
        }
    }

    #[test]
    fn trust_validation_rejects_out_of_range_columns() {
        assert!(Trust::default().validate().is_ok());
        let bad = Trust {
            source: 1.5,
            ..Trust::default()
        };
        assert_eq!(bad.validate().unwrap_err().code(), "INVALID_ARGUMENT");
        let nan = Trust {
            agent: f64::NAN,
            ..Trust::default()
        };
        assert!(nan.validate().is_err());
        assert!((Trust::default().rank() - 0.5).abs() < f64::EPSILON);
    }

    #[test]
    fn evidence_requires_id_and_bounded_confidence() {
        let good = Evidence {
            evidence_id: "e1".into(),
            source_ref: "artifact:sha256:aa".into(),
            confidence: 0.8,
            source_group: "doc-a".into(),
        };
        assert!(good.validate().is_ok());
        let mut bad = good.clone();
        bad.evidence_id = "  ".into();
        assert!(bad.validate().is_err());
        let mut bad = good;
        bad.confidence = 1.1;
        assert!(bad.validate().is_err());
    }

    #[test]
    fn page_of_paginates_and_reports_the_next_cursor() {
        let request = PageRequest::new(2);
        let page = build_page(vec![1, 2, 3], &request).unwrap();
        assert_eq!(page.items, vec![1, 2]);
        assert_eq!(page.next_cursor.as_deref(), Some("2"));
        let second = build_page(
            vec![1, 2, 3],
            &PageRequest {
                cursor: Some("2".into()),
                limit: 2,
            },
        )
        .unwrap();
        assert_eq!(second.items, vec![3]);
        assert_eq!(second.next_cursor, None);
        assert_eq!(
            build_page(
                vec![1],
                &PageRequest {
                    cursor: Some("9".into()),
                    limit: 2
                }
            )
            .unwrap_err()
            .code(),
            "CURSOR_EXPIRED"
        );
        assert_eq!(
            build_page(vec![1], &PageRequest::new(0))
                .unwrap_err()
                .code(),
            "INVALID_ARGUMENT"
        );
    }

    #[test]
    fn error_codes_match_the_registry() {
        assert_eq!(
            MemoryError::DeletionBlocked {
                reason: "hold".into()
            }
            .code(),
            "DELETION_BLOCKED"
        );
        assert_eq!(
            MemoryError::CapabilityUnavailable {
                capability: "memory.consolidate".into()
            }
            .code(),
            "CAPABILITY_UNAVAILABLE"
        );
        assert_eq!(
            MemoryError::StateConflict {
                resource: "fact".into(),
                state: "verified".into(),
                operation: "verify".into()
            }
            .code(),
            "LINK_STATE_CONFLICT"
        );
        assert!(MemoryError::SourceUnavailable {
            reference: "page:1".into()
        }
        .retryable());
        assert!(!MemoryError::EtagMismatch {
            expected: "a".into(),
            actual: "b".into()
        }
        .retryable());
    }

    #[test]
    fn memory_patch_detects_emptiness_and_validates_bounds() {
        assert!(MemoryPatch::default().is_empty());
        let patch = MemoryPatch {
            summary: Some("s".into()),
            ..MemoryPatch::default()
        };
        assert!(!patch.is_empty());
        assert!(patch.validate().is_ok());
        let bad = MemoryPatch {
            importance_score: Some(-0.1),
            ..MemoryPatch::default()
        };
        assert_eq!(bad.validate().unwrap_err().code(), "INVALID_ARGUMENT");
    }
}
