//! The CodeLink ↔ TraceLink bridge (W-2.1, §4.9 / §35.1 / §40.3).
//!
//! Memory code links (MAPI: `memory.code_link` / `memory.code_unlink`) are
//! exposed as traceability links. The memory record is the source endpoint;
//! the code symbol is the target endpoint (`EndpointKind::Code`); the
//! relation maps to `TraceKind::{Implements, References}`; the relevance
//! becomes the evidence confidence; the line range becomes the evidence
//! source ref; and the memory link's verification state projects onto the
//! three-dimensional `ValidityVector` (historical / current / index).
//!
//! The bridge is a pure projection: it never mutates either side, and it
//! reports a capability gap (an unverified link, a moved code head) instead
//! of guessing (ADR-022).

use serde::{Deserialize, Serialize};
use traceability_engine::domain::{
    CurrentApplicability, EndpointKind, Evidence, HistoricalValidity, IndexFreshness, Ref,
    TraceKind, TraceLink, TraceState, ValidityVector,
};

/// The relation a memory code link expresses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CodeLinkRelation {
    /// The memory implements the code.
    Implements,
    /// The memory references the code.
    References,
}

impl CodeLinkRelation {
    /// The traceability kind this relation maps to.
    pub fn trace_kind(self) -> TraceKind {
        match self {
            CodeLinkRelation::Implements => TraceKind::Implements,
            CodeLinkRelation::References => TraceKind::References,
        }
    }
}

/// One memory↔code link (the memory-domain side of the bridge).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CodeLink {
    /// Address of the link itself.
    pub id: String,
    /// The memory record id (source endpoint).
    pub memory_id: String,
    /// The memory record revision.
    pub memory_revision: String,
    /// The code symbol id (target endpoint, `EndpointKind::Code`).
    pub code_id: String,
    /// The code revision.
    pub code_revision: String,
    /// The relation.
    pub relation: CodeLinkRelation,
    /// Relevance on `[0,1]` → evidence confidence.
    pub relevance: f64,
    /// Optional line range → evidence source ref.
    pub line_range: Option<(u32, u32)>,
    /// Whether the link is verified (→ historical validity).
    pub verified: bool,
    /// Whether the code head moved on (→ current applicability = requires
    /// revalidation).
    pub code_moved: bool,
    /// Observed head revision, when known.
    pub observed_head_revision: Option<String>,
    /// The assessment instant (RFC 3339).
    pub assessed_at: String,
}

impl CodeLink {
    /// Construct a link. Refuses an out-of-range relevance (the evidence
    /// confidence must be in `[0,1]`, §40.3).
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: impl Into<String>,
        memory_id: impl Into<String>,
        memory_revision: impl Into<String>,
        code_id: impl Into<String>,
        code_revision: impl Into<String>,
        relation: CodeLinkRelation,
        relevance: f64,
        line_range: Option<(u32, u32)>,
        verified: bool,
        code_moved: bool,
        observed_head_revision: Option<String>,
        assessed_at: impl Into<String>,
    ) -> Self {
        assert!(
            relevance.is_finite() && (0.0..=1.0).contains(&relevance),
            "relevance must be in [0,1]"
        );
        Self {
            id: id.into(),
            memory_id: memory_id.into(),
            memory_revision: memory_revision.into(),
            code_id: code_id.into(),
            code_revision: code_revision.into(),
            relation,
            relevance,
            line_range,
            verified,
            code_moved,
            observed_head_revision,
            assessed_at: assessed_at.into(),
        }
    }

    /// Render the evidence source ref from the line range.
    pub fn evidence_source_ref(&self) -> String {
        match self.line_range {
            Some((start, end)) => format!("{}#L{}-L{}", self.code_id, start, end),
            None => self.code_id.clone(),
        }
    }

    /// The endpoint kind of the code (target) endpoint.
    pub fn code_endpoint_kind(&self) -> EndpointKind {
        EndpointKind::Code
    }

    /// The wire token of the code endpoint kind.
    pub fn code_endpoint_token(&self) -> &'static str {
        endpoint_token(self.code_endpoint_kind())
    }

    /// The memory-domain review flag (W-2.2, paired with the
    /// `trace.link.stale` event): the memory record needs review when the
    /// code head moved on and the link has not been re-verified. This is a
    /// derived, non-mutating flag — the bridge never flips state itself.
    pub fn review_required(&self) -> bool {
        self.code_moved && !self.verified
    }

    /// Project this memory code link onto a traceability link
    /// (§35.1 / §40.3).
    ///
    /// Historical validity: a verified link is `valid`, otherwise
    /// `unverified` (never guessed). Current applicability: a moved code
    /// head is `requires_revalidation`, otherwise `applicable`. Index
    /// freshness is reported `current` — the bridge never claims a lagging
    /// or unavailable index it did not observe (ADR-022).
    pub fn to_trace_link(&self) -> TraceLink {
        let historical = if self.verified {
            HistoricalValidity::Valid
        } else {
            HistoricalValidity::Unverified
        };
        let current = if self.code_moved {
            CurrentApplicability::RequiresRevalidation
        } else {
            CurrentApplicability::Applicable
        };
        let evidence = vec![Evidence {
            evidence_id: format!("{}:evidence", self.id),
            source_ref: self.evidence_source_ref(),
            confidence: self.relevance,
        }];
        let validity = ValidityVector {
            historical_validity: historical,
            current_applicability: current,
            index_freshness: IndexFreshness::Current,
            asserted_source_revision: self.memory_revision.clone(),
            observed_head_revision: self.observed_head_revision.clone(),
            assessed_at: self.assessed_at.clone(),
            evidence_refs: vec![],
        };
        TraceLink {
            reference: Ref::new(self.id.clone(), "code_link", self.memory_revision.clone()),
            source: Ref::new(
                self.memory_id.clone(),
                "memory",
                self.memory_revision.clone(),
            ),
            target: Ref::new(
                self.code_id.clone(),
                self.code_endpoint_token(),
                self.code_revision.clone(),
            ),
            kind: self.relation.trace_kind(),
            state: if self.code_moved {
                TraceState::Stale
            } else {
                TraceState::Proposed
            },
            evidence,
            rationale: None,
            created_at: self.assessed_at.clone(),
            verified_at: None,
            source_revision: self.memory_revision.clone(),
            target_revision: self.code_revision.clone(),
            etag: String::new(),
            validity,
        }
    }
}

/// Stable wire token for an endpoint kind.
pub fn endpoint_token(kind: EndpointKind) -> &'static str {
    match kind {
        EndpointKind::Requirement => "requirement",
        EndpointKind::Code => "code",
        EndpointKind::Test => "test",
        EndpointKind::Document => "document",
        EndpointKind::Other => "other",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(relation: CodeLinkRelation, verified: bool, code_moved: bool) -> CodeLink {
        CodeLink::new(
            "cl-1",
            "mem-1",
            "rev-m1",
            "code-1",
            "rev-c1",
            relation,
            0.8,
            Some((10, 20)),
            verified,
            code_moved,
            Some("rev-c1-head".to_string()),
            "2026-12-13T00:00:00Z",
        )
    }

    #[test]
    fn implements_maps_to_trace_kind_and_code_endpoint() {
        let t = link(CodeLinkRelation::Implements, true, false).to_trace_link();
        assert_eq!(t.kind, TraceKind::Implements);
        assert_eq!(t.target.kind, "code");
        assert_eq!(t.source.kind, "memory");
    }

    #[test]
    fn references_maps_to_trace_kind() {
        let t = link(CodeLinkRelation::References, true, false).to_trace_link();
        assert_eq!(t.kind, TraceKind::References);
    }

    #[test]
    fn relevance_becomes_evidence_confidence_and_line_range_becomes_source_ref() {
        let l = link(CodeLinkRelation::Implements, true, false);
        let t = l.to_trace_link();
        assert_eq!(t.evidence[0].confidence, 0.8);
        assert_eq!(t.evidence[0].source_ref, "code-1#L10-L20");
        // No line range → the code id alone.
        let l2 = CodeLink::new(
            "cl-2",
            "mem-2",
            "rm",
            "code-2",
            "rc",
            CodeLinkRelation::References,
            0.5,
            None,
            true,
            false,
            None,
            "2026-12-13T00:00:00Z",
        );
        assert_eq!(l2.to_trace_link().evidence[0].source_ref, "code-2");
    }

    #[test]
    fn verified_project_to_valid_unverified_to_unverified() {
        assert_eq!(
            link(CodeLinkRelation::Implements, true, false)
                .to_trace_link()
                .validity
                .historical_validity,
            HistoricalValidity::Valid
        );
        assert_eq!(
            link(CodeLinkRelation::Implements, false, false)
                .to_trace_link()
                .validity
                .historical_validity,
            HistoricalValidity::Unverified
        );
    }

    #[test]
    fn moved_code_head_is_stale_and_requires_revalidation() {
        let t = link(CodeLinkRelation::Implements, true, true).to_trace_link();
        assert_eq!(t.state, TraceState::Stale);
        assert_eq!(
            t.validity.current_applicability,
            CurrentApplicability::RequiresRevalidation
        );
    }

    #[test]
    fn stable_code_head_is_proposed_and_applicable() {
        let t = link(CodeLinkRelation::Implements, true, false).to_trace_link();
        assert_eq!(t.state, TraceState::Proposed);
        assert_eq!(
            t.validity.current_applicability,
            CurrentApplicability::Applicable
        );
        assert_eq!(t.validity.index_freshness, IndexFreshness::Current);
    }

    #[test]
    fn the_review_flag_is_set_only_when_the_code_head_moved_and_unverified() {
        // Code head moved + unverified → review required.
        assert!(link(CodeLinkRelation::Implements, false, true).review_required());
        // Code head moved but re-verified → no review needed.
        assert!(!link(CodeLinkRelation::Implements, true, true).review_required());
        // Stable code head → no review needed regardless of verification.
        assert!(!link(CodeLinkRelation::Implements, false, false).review_required());
        assert!(!link(CodeLinkRelation::Implements, true, false).review_required());
    }
}
