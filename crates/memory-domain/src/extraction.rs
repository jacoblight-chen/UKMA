//! Extraction proposals (MAPI-34..36, ADR-065).
//!
//! An *extraction* is the record of what an LLM believed it saw in a session.
//! It is deliberately inert: recording proposals changes no memory, and only an
//! explicit review promotes them. The domain never calls a model — it validates
//! proposals and, on acceptance, applies them through the same canonical item
//! store as every other write.
//!
//! Invariants:
//! - recording an extraction is byte-identical to reading, i.e. it never edits
//!   an existing memory record;
//! - a decision is final: accepting or rejecting twice is a state conflict;
//! - a promotion records the created/updated item and its head etag so a later
//!   review can detect that the item moved on.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::domain::{MemoryError, MemoryKind, Result};

/// Maximum proposals accepted in one extraction.
pub const MAX_PROPOSALS: usize = 64;
/// Maximum length of a proposal key.
pub const MAX_KEY_LEN: usize = 512;

/// A proposal's review state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProposalDecision {
    /// Not reviewed yet.
    Pending,
    /// Accepted and applied to memory.
    Accepted,
    /// Rejected; memory untouched.
    Rejected,
}

impl ProposalDecision {
    /// Stable wire token.
    pub fn as_str(self) -> &'static str {
        match self {
            ProposalDecision::Pending => "pending",
            ProposalDecision::Accepted => "accepted",
            ProposalDecision::Rejected => "rejected",
        }
    }
}

/// Aggregate state of an extraction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExtractionState {
    /// Every proposal is pending.
    Pending,
    /// Some proposals are decided, some are not.
    PartiallyApplied,
    /// Every proposal was accepted.
    Applied,
    /// Every proposal was rejected.
    Rejected,
}

impl ExtractionState {
    /// Stable wire token.
    pub fn as_str(self) -> &'static str {
        match self {
            ExtractionState::Pending => "pending",
            ExtractionState::PartiallyApplied => "partially_applied",
            ExtractionState::Applied => "applied",
            ExtractionState::Rejected => "rejected",
        }
    }
}

/// One extracted proposal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProposalRecord {
    /// Stable proposal id (`ext:<extraction>:<ordinal>`).
    pub proposal_id: String,
    /// Memory kind the proposal would create or update.
    pub kind: MemoryKind,
    /// Identity of the claim; also the summary written to memory on acceptance.
    pub key: String,
    /// Structured payload as produced by the extractor.
    pub payload: Value,
    /// Model confidence in `[0, 1]`.
    pub confidence: f64,
    /// Review state.
    pub decision: ProposalDecision,
    /// Item promoted on acceptance.
    pub item_id: Option<String>,
    /// Head etag of the promoted item at acceptance time.
    pub item_etag: Option<String>,
    /// Why the proposal was rejected, when it was.
    pub reason: Option<String>,
    /// Target language of an authorized translation of `key`/body
    /// (§25.4). Set by the extractor (memory-extraction holds the LLM), not
    /// by the caller of `review_extraction` — a reviewer approves what the
    /// extractor proposed; it does not author new content at review time.
    /// `None` keeps the pre-existing shape (additive, wire-compatible).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation: Option<TranslationProposal>,
}

/// A translation proposal attached to an extraction (FMA §25.4).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TranslationProposal {
    /// BCP-47 target language.
    pub language: String,
    /// Translated utterance of the claim.
    pub text: String,
    /// Translator version recorded on the accepted translation.
    pub translator_version: String,
}

impl ProposalRecord {
    /// Body text written to memory: `payload.content` when present, else the
    /// canonical JSON of the whole payload.
    pub fn body(&self) -> String {
        match self.payload.get("content").and_then(Value::as_str) {
            Some(content) => content.to_string(),
            None => self.payload.to_string(),
        }
    }

    /// Validate the shape of a proposal.
    pub fn validate(&self) -> Result<()> {
        if self.key.trim().is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "key".to_string(),
                reason: "must be non-empty".to_string(),
            });
        }
        if self.key.chars().count() > MAX_KEY_LEN {
            return Err(MemoryError::InvalidArgument {
                field: "key".to_string(),
                reason: format!("must be at most {MAX_KEY_LEN} characters"),
            });
        }
        if !self.confidence.is_finite() || !(0.0..=1.0).contains(&self.confidence) {
            return Err(MemoryError::InvalidArgument {
                field: "confidence".to_string(),
                reason: format!("must be in [0,1], got {}", self.confidence),
            });
        }
        if !self.payload.is_object() {
            return Err(MemoryError::InvalidArgument {
                field: "payload".to_string(),
                reason: "must be a JSON object".to_string(),
            });
        }
        Ok(())
    }
}

/// A recorded extraction.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExtractionRecord {
    /// Extraction id.
    pub extraction_id: String,
    /// Owning tenant.
    pub tenant_id: String,
    /// Owning project.
    pub project_id: String,
    /// Agent that requested the extraction.
    pub agent_id: String,
    /// Where the proposals came from (`session`, `document`, `manual`).
    pub source: String,
    /// Session the proposals were extracted from, when there is one.
    pub session_id: Option<String>,
    /// Creation instant.
    pub created_at: i64,
    /// Last mutation instant.
    pub updated_at: i64,
    /// Revision counter (etag source).
    pub revision: u64,
    /// Proposals, in extraction order.
    pub proposals: Vec<ProposalRecord>,
}

impl ExtractionRecord {
    /// Create a pending extraction from validated proposals.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        extraction_id: impl Into<String>,
        tenant_id: impl Into<String>,
        project_id: impl Into<String>,
        agent_id: impl Into<String>,
        source: impl Into<String>,
        session_id: Option<String>,
        proposals: Vec<ProposalRecord>,
        now: i64,
    ) -> Result<Self> {
        if proposals.is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "proposals".to_string(),
                reason: "an extraction must carry at least one proposal".to_string(),
            });
        }
        if proposals.len() > MAX_PROPOSALS {
            return Err(MemoryError::ResourceLimit {
                detail: format!(
                    "{} proposals exceed the limit of {MAX_PROPOSALS}",
                    proposals.len()
                ),
            });
        }
        for proposal in &proposals {
            proposal.validate()?;
        }
        Ok(Self {
            extraction_id: extraction_id.into(),
            tenant_id: tenant_id.into(),
            project_id: project_id.into(),
            agent_id: agent_id.into(),
            source: source.into(),
            session_id,
            created_at: now,
            updated_at: now,
            revision: 0,
            proposals,
        })
    }

    /// Content tag of the current revision.
    pub fn etag(&self) -> String {
        format!("{}:{}", self.extraction_id, self.revision)
    }

    /// Aggregate state derived from the proposal decisions.
    pub fn state(&self) -> ExtractionState {
        let pending = self
            .proposals
            .iter()
            .filter(|p| p.decision == ProposalDecision::Pending)
            .count();
        let accepted = self
            .proposals
            .iter()
            .filter(|p| p.decision == ProposalDecision::Accepted)
            .count();
        if pending == self.proposals.len() {
            ExtractionState::Pending
        } else if pending > 0 {
            ExtractionState::PartiallyApplied
        } else if accepted == 0 {
            ExtractionState::Rejected
        } else {
            ExtractionState::Applied
        }
    }

    /// Find a proposal.
    pub fn proposal(&self, proposal_id: &str) -> Option<&ProposalRecord> {
        self.proposals
            .iter()
            .find(|proposal| proposal.proposal_id == proposal_id)
    }

    /// Record an acceptance. The caller applies the memory write first.
    pub fn accept(
        &mut self,
        proposal_id: &str,
        item_id: String,
        item_etag: String,
        now: i64,
    ) -> Result<()> {
        let index = self.decided_index(proposal_id)?;
        let proposal = &mut self.proposals[index];
        proposal.decision = ProposalDecision::Accepted;
        proposal.item_id = Some(item_id);
        proposal.item_etag = Some(item_etag);
        proposal.reason = None;
        self.revision += 1;
        self.updated_at = now;
        Ok(())
    }

    /// Record a rejection. Memory is untouched.
    pub fn reject(&mut self, proposal_id: &str, reason: Option<String>, now: i64) -> Result<()> {
        let index = self.decided_index(proposal_id)?;
        let proposal = &mut self.proposals[index];
        proposal.decision = ProposalDecision::Rejected;
        proposal.reason = reason;
        self.revision += 1;
        self.updated_at = now;
        Ok(())
    }

    fn decided_index(&self, proposal_id: &str) -> Result<usize> {
        let index = self
            .proposals
            .iter()
            .position(|proposal| proposal.proposal_id == proposal_id)
            .ok_or_else(|| MemoryError::NotFound {
                resource: format!("proposal {proposal_id}"),
            })?;
        if self.proposals[index].decision != ProposalDecision::Pending {
            return Err(MemoryError::StateConflict {
                resource: format!("proposal {proposal_id}"),
                state: self.proposals[index].decision.as_str().to_string(),
                operation: "decide".to_string(),
            });
        }
        Ok(index)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn proposal(key: &str) -> ProposalRecord {
        ProposalRecord {
            proposal_id: format!("ext:x:{key}"),
            kind: MemoryKind::Semantic,
            key: key.to_string(),
            payload: json!({ "content": format!("body {key}") }),
            confidence: 0.9,
            decision: ProposalDecision::Pending,
            item_id: None,
            item_etag: None,
            reason: None,
            translation: None,
        }
    }

    #[test]
    fn a_translation_proposal_survives_serialisation_and_defaults_to_absent() {
        // Wire compatibility: a record without the field loads, and the
        // absent field stays absent on the wire (additive change).
        let plain = proposal("a");
        let serialized = serde_json::to_string(&plain).unwrap();
        assert!(!serialized.contains("translation"));
        let loaded: ProposalRecord = serde_json::from_str(&serialized).unwrap();
        assert_eq!(loaded.translation, None);

        // An extractor-proposed translation round-trips intact.
        let mut with_translation = proposal("b");
        with_translation.translation = Some(TranslationProposal {
            language: "zh-Hant".into(),
            text: "身體內容".into(),
            translator_version: "translator-1".into(),
        });
        let serialized = serde_json::to_string(&with_translation).unwrap();
        let loaded: ProposalRecord = serde_json::from_str(&serialized).unwrap();
        let translation = loaded.translation.expect("translation survives");
        assert_eq!(translation.language, "zh-Hant");
        assert_eq!(translation.translator_version, "translator-1");
    }

    fn record() -> ExtractionRecord {
        ExtractionRecord::new(
            "ext:x",
            "t1",
            "p1",
            "a1",
            "session",
            Some("s1".to_string()),
            vec![proposal("a"), proposal("b")],
            100,
        )
        .expect("valid extraction")
    }

    #[test]
    fn state_tracks_the_decisions() {
        let mut extraction = record();
        assert_eq!(extraction.state(), ExtractionState::Pending);
        extraction
            .accept("ext:x:a", "mem:1".into(), "etag-1".into(), 101)
            .expect("accept");
        assert_eq!(extraction.state(), ExtractionState::PartiallyApplied);
        extraction
            .reject("ext:x:b", Some("noise".into()), 102)
            .expect("reject");
        assert_eq!(extraction.state(), ExtractionState::Applied);
    }

    #[test]
    fn an_all_rejected_extraction_is_rejected() {
        let mut extraction = record();
        for id in ["ext:x:a", "ext:x:b"] {
            extraction.reject(id, None, 101).expect("reject");
        }
        assert_eq!(extraction.state(), ExtractionState::Rejected);
    }

    #[test]
    fn a_decision_is_final() {
        let mut extraction = record();
        extraction
            .accept("ext:x:a", "mem:1".into(), "etag-1".into(), 101)
            .expect("accept");
        let error = extraction
            .reject("ext:x:a", None, 102)
            .expect_err("second decision");
        assert!(matches!(error, MemoryError::StateConflict { .. }));
    }

    #[test]
    fn an_unknown_proposal_is_not_found() {
        let mut extraction = record();
        let error = extraction
            .reject("ext:x:zzz", None, 101)
            .expect_err("unknown");
        assert!(matches!(error, MemoryError::NotFound { .. }));
    }

    #[test]
    fn a_payload_without_content_falls_back_to_json() {
        let mut proposal = proposal("a");
        proposal.payload = json!({ "fact": "sky is blue" });
        assert_eq!(proposal.body(), "{\"fact\":\"sky is blue\"}");
    }
}
