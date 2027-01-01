//! Semantic facts: proposals, independent verification and conflict sets
//! (§21.4, §25.4, §27.1, MAPI-10/11/12).
//!
//! A fact is only promoted when at least three *independent* source groups and
//! the confidence gate agree, and no contradiction is unresolved. Two documents
//! citing each other, or one agent repeating a sentence, count as one group.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

use crate::domain::{Evidence, MemoryError, Result, VerificationState};

/// Independent source groups required for promotion (§27.1).
pub const PROMOTION_MIN_GROUPS: usize = 3;
/// Confidence required for promotion (§27.1 `confidence>=0.65`).
pub const PROMOTION_MIN_CONFIDENCE: f64 = 0.65;
/// Similarity required to treat two claims as the same concept (§25.4).
pub const THETA_ALIGN: f64 = 0.85;
/// Similarity that only recalls candidates, never proves equivalence (§25.4).
pub const THETA_CROSS: f64 = 0.75;
/// Cap of the independent-source confidence merge (§25.4, FMA §10.5).
pub const MERGED_CONFIDENCE_CAP: f64 = 0.99;
/// A calibrated merge whose confidence drops more than this relative share
/// below the strongest source is a false friend and must be split
/// (FMA §15.2 `cross_lingual_false_friend`).
pub const FALSE_FRIEND_DROP: f64 = 0.30;

/// One authorised translation of a claim (§25.4).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Translation {
    /// BCP-47 target language.
    pub language: String,
    /// Translated utterance.
    pub text: String,
    /// Whether the translation was independently verified.
    pub verified: bool,
    /// Translator version that produced `text` (ML-A6): the translation-cache
    /// key carries it, so two versions of a translator never share an entry.
    /// Empty for records persisted before this field existed
    /// (`#[serde(default)]` keeps old snapshots loadable).
    #[serde(default)]
    pub translator_version: String,
}

/// One semantic claim (§21.4).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SemanticFact {
    /// Fact id.
    pub id: String,
    /// Canonical subject concept id.
    pub subject: String,
    /// Predicate.
    pub predicate: String,
    /// Object of the claim.
    pub object: String,
    /// Optional qualifier carrying negation, unit or time.
    pub qualifier: Option<String>,
    /// BCP-47 language of the original utterance.
    pub language: String,
    /// Translations kept beside the original, never replacing it.
    pub translations: Vec<Translation>,
    /// Claim confidence in `[0,1]`.
    pub confidence: f64,
    /// Evidence supporting the claim.
    pub evidence: Vec<Evidence>,
    /// Verification state.
    pub verification: VerificationState,
    /// Facts that contradict this one.
    pub contradicted_by: BTreeSet<String>,
    /// Revision number.
    pub version: u64,
    /// Creation instant.
    pub created_at: i64,
    /// Instant of the last verification.
    pub last_verified_at: Option<i64>,
    /// Whether a legal hold covers the claim.
    pub legal_hold: bool,
}

impl SemanticFact {
    /// Validate the bounded fields and the required evidence (§34.2 MAPI-10).
    pub fn validate(&self) -> Result<()> {
        if self.subject.trim().is_empty() || self.predicate.trim().is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "subject".to_string(),
                reason: "subject and predicate must be non-empty".to_string(),
            });
        }
        if self.language.trim().is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "language".to_string(),
                reason: "must be a BCP-47 tag".to_string(),
            });
        }
        if !self.confidence.is_finite() || !(0.0..=1.0).contains(&self.confidence) {
            return Err(MemoryError::InvalidArgument {
                field: "confidence".to_string(),
                reason: format!("must be in [0,1], got {}", self.confidence),
            });
        }
        if self.evidence.is_empty() {
            return Err(MemoryError::EvidenceRequired {
                operation: "memory.propose_fact".to_string(),
            });
        }
        for item in &self.evidence {
            item.validate()?;
        }
        Ok(())
    }

    /// Distinct source groups behind the claim (§27.1).
    pub fn independent_groups(&self) -> BTreeSet<&str> {
        self.evidence
            .iter()
            .map(|item| item.source_group.as_str())
            .collect()
    }

    /// Whether the claim is currently contradicted.
    pub fn is_contradicted(&self) -> bool {
        !self.contradicted_by.is_empty()
    }
}

/// How two claims relate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaimRelation {
    /// Same proposition expressed in another language or wording.
    Equivalent,
    /// Same subject and predicate with an incompatible object or qualifier.
    Contradicts,
    /// Not comparable.
    Unrelated,
}

impl ClaimRelation {
    /// Stable token.
    pub fn as_str(self) -> &'static str {
        match self {
            ClaimRelation::Equivalent => "EQUIVALENT",
            ClaimRelation::Contradicts => "CONTRADICTS",
            ClaimRelation::Unrelated => "UNRELATED",
        }
    }
}

fn normalised(text: &str) -> String {
    text.trim().to_lowercase()
}

/// Whether two qualifiers are compatible (both absent counts as compatible).
fn compatible_qualifiers(left: Option<&str>, right: Option<&str>) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(a), Some(b)) => normalised(a) == normalised(b),
        (None, Some(b)) | (Some(b), None) => normalised(b).is_empty(),
    }
}

/// Classify the relation between two claims (§25.4).
///
/// `similarity` is a calibrated similarity in `[0,1]`; a value below
/// [`THETA_ALIGN`] never proves equivalence, and any negation/unit/version
/// mismatch becomes a contradiction instead of an equivalence.
pub fn classify(left: &SemanticFact, right: &SemanticFact, similarity: f64) -> ClaimRelation {
    if !similarity.is_finite() {
        return ClaimRelation::Unrelated;
    }
    if normalised(&left.subject) != normalised(&right.subject)
        || normalised(&left.predicate) != normalised(&right.predicate)
    {
        return ClaimRelation::Unrelated;
    }
    let same_object = normalised(&left.object) == normalised(&right.object);
    let compatible = compatible_qualifiers(left.qualifier.as_deref(), right.qualifier.as_deref());
    if same_object && compatible && similarity >= THETA_ALIGN {
        ClaimRelation::Equivalent
    } else if !same_object || !compatible {
        ClaimRelation::Contradicts
    } else {
        ClaimRelation::Unrelated
    }
}

/// Whether a cross-lingual pair is only a recall candidate (§25.4).
pub fn is_recall_candidate(similarity: f64) -> bool {
    similarity.is_finite() && (THETA_CROSS..THETA_ALIGN).contains(&similarity)
}

/// Whether two claims share the same canonical entity: normalised subject and
/// predicate (§25.4 entity match — the first condition of [`classify`],
/// extracted so the cross-lingual gate and the classifier share one rule,
/// ML-A5).
pub fn same_entity(left: &SemanticFact, right: &SemanticFact) -> bool {
    normalised(&left.subject) == normalised(&right.subject)
        && normalised(&left.predicate) == normalised(&right.predicate)
}

/// Whether two claims carry compatible qualifiers (both absent counts as
/// compatible) — the [`classify`] condition, extracted for the shared gate
/// call (ML-A5).
pub fn qualifiers_compatible(left: &SemanticFact, right: &SemanticFact) -> bool {
    compatible_qualifiers(left.qualifier.as_deref(), right.qualifier.as_deref())
}

/// Whether a claim's provenance is valid for a cross-lingual merge (§25.4,
/// ML-A5): the claim is neither reviewer-rejected nor stale, and keeps at
/// least one evidence item. `propose_fact` validates the evidence at
/// proposal time; a rejection or a moved-on source invalidates the
/// provenance afterwards.
pub fn provenance_valid(fact: &SemanticFact) -> bool {
    !fact.evidence.is_empty()
        && !matches!(
            fact.verification,
            VerificationState::Rejected | VerificationState::Stale
        )
}

/// Whether two claims share one language tag after the shared ML-A2 shallow
/// normalisation (`zh-Hant` ≡ `zh-hant` ≡ `zh_Hant`). A raw `trim`-equality
/// made a spelling variant of the same language look cross-lingual and
/// routed it through the merge gate (2027-01-01 fix).
fn same_language(left: &SemanticFact, right: &SemanticFact) -> bool {
    storage_ports::normalize_language_tag(&left.language)
        == storage_ports::normalize_language_tag(&right.language)
}

/// The §25.4 merge-gate decision for one encounter of a canonical concept
/// (ML-A5). Same-language pairs never meet the gate (`None` — they keep the
/// direct [`classify`] path); cross-lingual pairs must pass entity match,
/// calibrated similarity, qualifier compatibility and provenance validity
/// before the claims may be treated as one concept.
///
/// The calibrated similarity of an encounter: textually aligned objects are
/// perfectly aligned (`1.0`); differing surface objects carry no calibrated
/// similarity in the store, so the pair sits in the [`THETA_CROSS`] recall
/// band and can never prove equivalence. The language comparison is the
/// normalised tag identity (ML-A2): a false "cross-lingual" verdict only
/// costs a gate run the pair passes when everything else is valid, while a
/// false "same-language" verdict would silently skip a refusal.
pub fn cross_lingual_gate_decision(
    left: &SemanticFact,
    right: &SemanticFact,
) -> Option<crate::language::CrossLingualGate> {
    if same_language(left, right) {
        return None;
    }
    let calibrated_similarity = if normalised(&left.object) == normalised(&right.object) {
        1.0
    } else {
        THETA_CROSS
    };
    Some(crate::language::cross_lingual_gate(
        same_entity(left, right),
        calibrated_similarity,
        qualifiers_compatible(left, right),
        provenance_valid(left) && provenance_valid(right),
    ))
}

/// The relation of a concept encounter under the §25.4 cross-lingual merge
/// gate (ML-A5).
///
/// Same-language pairs keep the direct [`classify`] path at maximal
/// similarity (the 1.0 that separates Equivalent from Contradicts on
/// qualifiers) — the gate is never consulted for them. Cross-lingual pairs:
///
/// * different entity or differing surface objects → `Unrelated`: no
///   calibrated similarity exists in the store, so the pair is a recall
///   candidate at best — a translation is not a denial;
/// * gate allowed → `Equivalent`: the claims may merge as one concept;
/// * gate refused (incompatible qualifier or invalid provenance) →
///   `Contradicts`: the refusal travels the existing conflict channel
///   ([`find_conflicts`]), never a silent overwrite.
pub fn gated_relation(left: &SemanticFact, right: &SemanticFact) -> ClaimRelation {
    if same_language(left, right) {
        return classify(left, right, 1.0);
    }
    if !same_entity(left, right) || normalised(&left.object) != normalised(&right.object) {
        return ClaimRelation::Unrelated;
    }
    match cross_lingual_gate_decision(left, right) {
        Some(gate) if gate.merge_allowed => ClaimRelation::Equivalent,
        // Entity match and aligned objects are established above, so a
        // refusal can only carry `incompatible_qualifier` or
        // `invalid_provenance` — both are merge refusals reported through
        // the conflict channel.
        Some(_) => ClaimRelation::Contradicts,
        None => ClaimRelation::Unrelated,
    }
}

/// Outcome of the merge decision for one Align group (§25.4 + ML-A5).
#[derive(Debug, Clone, PartialEq)]
pub enum GroupDecision {
    /// Merge the group with this calibrated confidence.
    Merge {
        /// Calibrated confidence in `[0,1]`.
        confidence: f64,
    },
    /// Keep the group split — never a silent merge.
    Split {
        /// `true` when the §25.4 cross-lingual merge gate refused the merge.
        gate_refused: bool,
    },
}

/// The merge decision for one Align group (ML-A5):
///
/// * a cross-lingual gate refusal (incompatible qualifier or invalid
///   provenance) keeps the group split outright — a refusal is never a
///   silent merge;
/// * a contested group (any `Contradicts` pair on the same-language path)
///   calibrates conservatively to its weakest member;
/// * an uncontested group merges with the independent-source confidence;
/// * a calibration drop beyond [`FALSE_FRIEND_DROP`] below the strongest
///   source splits the group (false friend, FMA §15.2).
pub fn decide_group(facts: &[&SemanticFact]) -> Result<GroupDecision> {
    let confidences: Vec<f64> = facts.iter().map(|fact| fact.confidence).collect();
    let primary = confidences
        .iter()
        .cloned()
        .fold(f64::NEG_INFINITY, f64::max);
    let gate_refused = facts.iter().any(|left| {
        facts.iter().any(|right| {
            left.id != right.id
                && !same_language(left, right)
                && gated_relation(left, right) == ClaimRelation::Contradicts
        })
    });
    if gate_refused {
        return Ok(GroupDecision::Split { gate_refused: true });
    }
    let contested = facts.iter().any(|left| {
        facts.iter().any(|right| {
            left.id != right.id && gated_relation(left, right) == ClaimRelation::Contradicts
        })
    });
    let merged = merge_confidence(&confidences)?;
    let calibrated = if contested {
        confidences.iter().cloned().fold(f64::INFINITY, f64::min)
    } else {
        merged
    };
    let guard = false_friend_check(primary, calibrated);
    if guard.split {
        Ok(GroupDecision::Split {
            gate_refused: false,
        })
    } else {
        Ok(GroupDecision::Merge {
            confidence: calibrated,
        })
    }
}

/// Merge the confidences of *independent* language-specific claims of one fact
/// (§25.4, FMA §10.5): `c_merged = min(1 - ∏(1 - cᵢ), 0.99)`.
///
/// Every input must be a finite probability; an empty set is a caller bug.
pub fn merge_confidence(confidences: &[f64]) -> Result<f64> {
    if confidences.is_empty() {
        return Err(MemoryError::InvalidArgument {
            field: "confidences".to_string(),
            reason: "at least one source confidence is required (§25.4)".to_string(),
        });
    }
    let mut independent: f64 = 1.0;
    for (index, confidence) in confidences.iter().enumerate() {
        if !confidence.is_finite() || !(0.0..=1.0).contains(confidence) {
            return Err(MemoryError::InvalidArgument {
                field: format!("confidences[{index}]"),
                reason: format!("must be a finite probability in [0,1], got {confidence}"),
            });
        }
        independent *= 1.0 - confidence;
    }
    Ok((1.0 - independent).min(MERGED_CONFIDENCE_CAP))
}

/// Decision of the false-friend guard (FMA §15.2): when the calibrated
/// post-merge confidence dropped more than [`FALSE_FRIEND_DROP`] relative to
/// the strongest source, the merge is a false friend and the claims must be
/// split back apart instead of kept as one fact.
#[derive(Debug, Clone, PartialEq)]
pub struct FalseFriendCheck {
    /// `true` when the merge must be split.
    pub split: bool,
    /// Relative drop of the merged confidence below the strongest source.
    pub drop: f64,
    /// Why the check refused, empty when the merge stands.
    pub reasons: Vec<&'static str>,
}

/// Guard a calibrated merge against a false friend.
///
/// `primary_confidence` is the strongest source confidence before the merge;
/// `merged_confidence` is the confidence after calibration (contradiction
/// detection, reviewer override). The independent-source formula itself can
/// only raise confidence, so a *drop* can only come from calibration — and a
/// drop beyond the threshold means the two claims only looked alike.
pub fn false_friend_check(primary_confidence: f64, merged_confidence: f64) -> FalseFriendCheck {
    let mut reasons = Vec::new();
    if !primary_confidence.is_finite() || !(0.0..=1.0).contains(&primary_confidence) {
        reasons.push("invalid_primary_confidence");
    }
    if !merged_confidence.is_finite() || !(0.0..=1.0).contains(&merged_confidence) {
        reasons.push("invalid_merged_confidence");
    }
    if !reasons.is_empty() {
        return FalseFriendCheck {
            split: true,
            drop: 0.0,
            reasons,
        };
    }
    let drop = if primary_confidence > 0.0 {
        (primary_confidence - merged_confidence) / primary_confidence
    } else {
        0.0
    };
    let split = drop > FALSE_FRIEND_DROP;
    if split {
        reasons.push("cross_lingual_false_friend");
    }
    FalseFriendCheck {
        split,
        drop,
        reasons,
    }
}

/// Explicit user feedback on a memory's usefulness (§3.5 `user_signal`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserSignal {
    /// Explicit positive feedback.
    Positive,
    /// Explicit negative feedback.
    Negative,
    /// No signal either way (the neutral prior).
    Absent,
}

impl UserSignal {
    /// Numeric signal: `1.0` / `0.0` / `0.5` (§3.5).
    pub fn value(self) -> f64 {
        match self {
            UserSignal::Positive => 1.0,
            UserSignal::Negative => 0.0,
            UserSignal::Absent => 0.5,
        }
    }

    /// The wire-shaped value of this signal.
    pub fn wire(self) -> UserSignalValue {
        match self {
            UserSignal::Positive => UserSignalValue::Positive,
            UserSignal::Negative => UserSignalValue::Negative,
            UserSignal::Absent => UserSignalValue::Absent,
        }
    }
}

impl From<UserSignalValue> for UserSignal {
    fn from(value: UserSignalValue) -> Self {
        match value {
            UserSignalValue::Positive => UserSignal::Positive,
            UserSignalValue::Negative => UserSignal::Negative,
            UserSignalValue::Absent => UserSignal::Absent,
        }
    }
}

/// The serialisable form of [`UserSignal`] used at the wire (§3.5).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UserSignalValue {
    /// Explicit positive feedback.
    Positive,
    /// Explicit negative feedback.
    Negative,
    /// Back to the neutral prior.
    Absent,
}

impl UserSignalValue {
    /// The ranking-signal value (§3.5).
    pub fn value(self) -> f64 {
        UserSignal::from(self).value()
    }
}

/// One persisted user-feedback entry on a memory item (§3.5 write entry).
///
/// Signals are append-only feedback: they never rewrite content, verification
/// state or ACLs — they are the ranking input a promotion review reads.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UserSignalEntry {
    /// Feedback value.
    pub signal: UserSignalValue,
    /// Optional operator note recorded with the signal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Instant the signal was recorded.
    pub recorded_at: i64,
}

/// Promotion score threshold (§3.5 `S_promote >= 0.65`).
pub const PROMOTION_SCORE_THRESHOLD: f64 = 0.65;

/// Weight of the age-past-TTL indicator (§3.5).
const PROMOTION_W_AGE: f64 = 0.30;
/// Weight of the recurrence term (§3.5).
const PROMOTION_W_RECURRENCE: f64 = 0.30;
/// Weight of importance (§3.5).
const PROMOTION_W_IMPORTANCE: f64 = 0.20;
/// Weight of the user signal (§3.5).
const PROMOTION_W_USER_SIGNAL: f64 = 0.20;

/// The §3.5 promotion score:
/// `S = 0.30·𝟙[age > TTL] + 0.30·min(recurrence/3, 2.0) + 0.20·importance
/// + 0.20·user_signal`.
///
/// This is a *ranking signal* for promotion review; the hard gate
/// ([`promotion_gate`]) stays authoritative — a high score never waives
/// evidence, contradiction, legal hold or verification state.
pub fn promotion_score(
    age_past_ttl: bool,
    recurrence: u32,
    importance: f64,
    signal: UserSignal,
) -> Result<f64> {
    if !importance.is_finite() || !(0.0..=1.0).contains(&importance) {
        return Err(MemoryError::InvalidArgument {
            field: "importance".to_string(),
            reason: format!("must be a finite value in [0,1], got {importance}"),
        });
    }
    let recurrence_term = PROMOTION_W_RECURRENCE * (f64::from(recurrence) / 3.0).min(2.0);
    let age_term = if age_past_ttl { PROMOTION_W_AGE } else { 0.0 };
    Ok(age_term
        + recurrence_term
        + PROMOTION_W_IMPORTANCE * importance
        + PROMOTION_W_USER_SIGNAL * signal.value())
}

/// Outcome of the promotion gate (§27.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromotionGate {
    /// Whether promotion is allowed.
    pub allowed: bool,
    /// Groups counted.
    pub groups: usize,
    /// Why promotion was refused, empty when allowed.
    pub reasons: Vec<&'static str>,
    /// Whether the manual approval exception was used.
    pub manual_override: bool,
}

/// Auditable manual approval of an under-sourced candidate (§27.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManualApproval {
    /// Approval reference recorded in the audit trail.
    pub approval_ref: String,
    /// Why the reviewer approved it.
    pub reason: String,
    /// Whether the source was actually verified.
    pub source_verified: bool,
    /// Whether collection was legal.
    pub legal_collection: bool,
    /// Whether the evidence is still valid.
    pub not_expired: bool,
}

/// Evaluate the promotion gate.
///
/// A manual approval may waive the independent-group count, but it can never
/// waive safety, ACL, hold, missing evidence or an unresolved contradiction.
pub fn promotion_gate(fact: &SemanticFact, manual: Option<&ManualApproval>) -> PromotionGate {
    let groups = fact.independent_groups().len();
    let mut reasons = Vec::new();
    if fact.evidence.is_empty() {
        reasons.push("missing_evidence");
    }
    if fact.legal_hold {
        reasons.push("legal_hold");
    }
    if fact.is_contradicted() {
        reasons.push("unresolved_contradiction");
    }
    if fact.verification == VerificationState::Rejected {
        reasons.push("rejected");
    }
    let confidence_ok = fact.confidence >= PROMOTION_MIN_CONFIDENCE;
    if !confidence_ok {
        reasons.push("confidence_below_threshold");
    }
    let groups_ok = groups >= PROMOTION_MIN_GROUPS;
    let mut manual_override = false;
    if !groups_ok {
        match manual {
            Some(approval) => {
                if approval.approval_ref.trim().is_empty() || approval.reason.trim().is_empty() {
                    reasons.push("manual_approval_incomplete");
                } else if !approval.source_verified {
                    reasons.push("manual_approval_unverified_source");
                } else if !approval.legal_collection {
                    reasons.push("manual_approval_illegal_collection");
                } else if !approval.not_expired {
                    reasons.push("manual_approval_expired_evidence");
                } else if reasons.is_empty() {
                    manual_override = true;
                }
            }
            None => reasons.push("insufficient_independent_groups"),
        }
    }
    PromotionGate {
        allowed: reasons.is_empty(),
        groups,
        reasons,
        manual_override,
    }
}

/// Decision of a fact review (§34.2 MAPI-11).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewDecision {
    /// Accept the claim.
    Verify,
    /// Reject the claim.
    Reject,
}

/// Result of `verify_fact`.
#[derive(Debug, Clone, PartialEq)]
pub struct VerificationOutcome {
    /// New verification state.
    pub state: VerificationState,
    /// Evidence ids that were accepted as independent.
    pub accepted_evidence: Vec<String>,
    /// Whether the state changed.
    pub changed: bool,
}

/// Apply a review decision to a fact (§34.2 MAPI-11).
///
/// The reviewer must present evidence ids that exist on the fact and are not the
/// single source that produced it, and a conflict with an existing review is
/// reported rather than overwritten.
pub fn verify(
    fact: &mut SemanticFact,
    evidence_ids: &[String],
    decision: ReviewDecision,
    now: i64,
) -> Result<VerificationOutcome> {
    if matches!(
        fact.verification,
        VerificationState::Verified | VerificationState::Rejected
    ) {
        return Err(MemoryError::StateConflict {
            resource: fact.id.clone(),
            state: fact.verification.as_str().to_string(),
            operation: "verify_fact".to_string(),
        });
    }
    if evidence_ids.is_empty() {
        return Err(MemoryError::EvidenceRequired {
            operation: "memory.verify_fact".to_string(),
        });
    }
    let available: BTreeSet<&str> = fact
        .evidence
        .iter()
        .map(|item| item.evidence_id.as_str())
        .collect();
    let mut accepted = Vec::new();
    for id in evidence_ids {
        if !available.contains(id.as_str()) {
            return Err(MemoryError::NotFound {
                resource: format!("evidence {id}"),
            });
        }
        accepted.push(id.clone());
    }
    if fact.is_contradicted() && decision == ReviewDecision::Verify {
        return Err(MemoryError::PolicyDenied {
            reason: "a contradicted claim cannot be verified before the conflict is resolved"
                .to_string(),
        });
    }
    fact.verification = match decision {
        ReviewDecision::Verify => VerificationState::Verified,
        ReviewDecision::Reject => VerificationState::Rejected,
    };
    fact.last_verified_at = Some(now);
    fact.version += 1;
    Ok(VerificationOutcome {
        state: fact.verification,
        accepted_evidence: accepted,
        changed: true,
    })
}

/// Find the facts that conflict with `target` (§34.2 MAPI-12).
///
/// ML-A5: encounters are gated — a cross-lingual merge refusal (incompatible
/// qualifier or invalid provenance) is reported here through the existing
/// contradiction channel, while a translated object (no calibrated similarity
/// in the store) is a recall candidate, never a conflict. Same-language pairs
/// keep the direct `classify` relation.
pub fn find_conflicts<'a>(
    target: &SemanticFact,
    candidates: impl IntoIterator<Item = &'a SemanticFact>,
    max_results: usize,
) -> Result<Vec<&'a SemanticFact>> {
    if max_results == 0 {
        return Err(MemoryError::InvalidArgument {
            field: "max_results".to_string(),
            reason: "must be greater than zero".to_string(),
        });
    }
    let mut conflicts: Vec<&SemanticFact> = candidates
        .into_iter()
        .filter(|candidate| candidate.id != target.id)
        .filter(|candidate| gated_relation(target, candidate) == ClaimRelation::Contradicts)
        .collect();
    conflicts.sort_by(|left, right| left.id.cmp(&right.id));
    conflicts.truncate(max_results);
    Ok(conflicts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn evidence(id: &str, group: &str) -> Evidence {
        Evidence {
            evidence_id: id.to_string(),
            source_ref: format!("artifact:sha256:{id}"),
            confidence: 0.9,
            source_group: group.to_string(),
        }
    }

    fn fact() -> SemanticFact {
        SemanticFact {
            id: "fact:1".to_string(),
            subject: "concept:order".to_string(),
            predicate: "status".to_string(),
            object: "shipped".to_string(),
            qualifier: None,
            language: "en".to_string(),
            translations: Vec::new(),
            confidence: 0.7,
            evidence: vec![evidence("e1", "doc-a"), evidence("e2", "doc-b")],
            verification: VerificationState::Unverified,
            contradicted_by: BTreeSet::new(),
            version: 1,
            created_at: 0,
            last_verified_at: None,
            legal_hold: false,
        }
    }

    #[test]
    fn proposal_requires_evidence_and_bounded_confidence() {
        let mut candidate = fact();
        assert!(candidate.validate().is_ok());
        candidate.evidence.clear();
        assert_eq!(
            candidate.validate().unwrap_err().code(),
            "EVIDENCE_REQUIRED"
        );
        let mut bad = fact();
        bad.confidence = 1.4;
        assert_eq!(bad.validate().unwrap_err().code(), "INVALID_ARGUMENT");
        let mut blank = fact();
        blank.subject = " ".into();
        assert!(blank.validate().is_err());
    }

    #[test]
    fn the_independent_source_merge_raises_confidence_and_caps_at_099() {
        // 1 - (1-0.5)(1-0.5) = 0.75
        let merged = merge_confidence(&[0.5, 0.5]).unwrap();
        assert!((merged - 0.75).abs() < 1e-12);
        // The cap: 20 sources of 0.9 saturate below the cap.
        let many = vec![0.9; 20];
        let merged = merge_confidence(&many).unwrap();
        assert!((merged - MERGED_CONFIDENCE_CAP).abs() < 1e-12);
        // A single source is unchanged.
        assert!((merge_confidence(&[0.4]).unwrap() - 0.4).abs() < 1e-12);
    }

    #[test]
    fn the_merge_rejects_empty_and_invalid_confidences() {
        assert_eq!(
            merge_confidence(&[]).unwrap_err().code(),
            "INVALID_ARGUMENT"
        );
        assert_eq!(
            merge_confidence(&[0.5, f64::NAN]).unwrap_err().code(),
            "INVALID_ARGUMENT"
        );
        assert_eq!(
            merge_confidence(&[0.5, 1.4]).unwrap_err().code(),
            "INVALID_ARGUMENT"
        );
    }

    #[test]
    fn a_calibrated_drop_beyond_thirty_percent_is_a_false_friend() {
        // 0.8 -> 0.5 is a 0.375 relative drop: split.
        let check = false_friend_check(0.8, 0.5);
        assert!(check.split);
        assert_eq!(check.reasons, vec!["cross_lingual_false_friend"]);
        // 0.8 -> 0.6 is exactly 0.25: the merge stands.
        let check = false_friend_check(0.8, 0.6);
        assert!(!check.split);
        assert!(check.reasons.is_empty());
        // Invalid inputs fail closed (split, never silently kept).
        let check = false_friend_check(f64::NAN, 0.5);
        assert!(check.split);
        assert_eq!(check.reasons, vec!["invalid_primary_confidence"]);
        let check = false_friend_check(0.8, -0.1);
        assert!(check.split);
        assert_eq!(check.reasons, vec!["invalid_merged_confidence"]);
    }

    #[test]
    fn the_promotion_score_follows_the_weighted_formula() {
        // No age, no recurrence, importance 0.5, no signal:
        // 0 + 0 + 0.20*0.5 + 0.20*0.5 = 0.20
        let score = promotion_score(false, 0, 0.5, UserSignal::Absent).unwrap();
        assert!((score - 0.20).abs() < 1e-12);
        // Everything positive: 0.30 + 0.30*min(6/3,2.0)=0.60 + 0.20 + 0.20 = 1.30
        let score = promotion_score(true, 6, 1.0, UserSignal::Positive).unwrap();
        assert!((score - 1.30).abs() < 1e-12);
        // The threshold behaves at the boundary.
        assert!(
            promotion_score(true, 3, 0.75, UserSignal::Absent).unwrap()
                >= PROMOTION_SCORE_THRESHOLD
        );
    }

    #[test]
    fn the_promotion_score_rejects_invalid_importance() {
        assert_eq!(
            promotion_score(false, 0, f64::NAN, UserSignal::Absent)
                .unwrap_err()
                .code(),
            "INVALID_ARGUMENT"
        );
        assert_eq!(
            promotion_score(false, 0, 1.5, UserSignal::Absent)
                .unwrap_err()
                .code(),
            "INVALID_ARGUMENT"
        );
    }

    #[test]
    fn independent_groups_are_deduplicated() {
        let mut candidate = fact();
        candidate.evidence.push(evidence("e3", "doc-a"));
        assert_eq!(candidate.independent_groups().len(), 2);
    }

    #[test]
    fn promotion_needs_three_groups_and_the_confidence_gate() {
        let mut candidate = fact();
        let gate = promotion_gate(&candidate, None);
        assert!(!gate.allowed);
        assert_eq!(gate.groups, 2);
        assert!(gate.reasons.contains(&"insufficient_independent_groups"));

        candidate.evidence.push(evidence("e3", "doc-c"));
        let gate = promotion_gate(&candidate, None);
        assert!(gate.allowed, "{gate:?}");
        assert!(!gate.manual_override);

        let mut low = candidate.clone();
        low.confidence = 0.5;
        let gate = promotion_gate(&low, None);
        assert!(!gate.allowed);
        assert!(gate.reasons.contains(&"confidence_below_threshold"));
    }

    #[test]
    fn a_manual_approval_waives_only_the_group_count() {
        let candidate = fact();
        let approval = ManualApproval {
            approval_ref: "approval:1".into(),
            reason: "primary regulator document".into(),
            source_verified: true,
            legal_collection: true,
            not_expired: true,
        };
        let gate = promotion_gate(&candidate, Some(&approval));
        assert!(gate.allowed);
        assert!(gate.manual_override);

        let mut held = candidate.clone();
        held.legal_hold = true;
        let gate = promotion_gate(&held, Some(&approval));
        assert!(!gate.allowed);
        assert!(gate.reasons.contains(&"legal_hold"));

        let mut contradicted = candidate.clone();
        contradicted.contradicted_by.insert("fact:2".into());
        let gate = promotion_gate(&contradicted, Some(&approval));
        assert!(!gate.allowed);
        assert!(gate.reasons.contains(&"unresolved_contradiction"));

        let weak = ManualApproval {
            source_verified: false,
            ..approval
        };
        let gate = promotion_gate(&candidate, Some(&weak));
        assert!(!gate.allowed);
        assert!(gate.reasons.contains(&"manual_approval_unverified_source"));
    }

    #[test]
    fn equivalence_requires_the_alignment_threshold() {
        let left = fact();
        let mut right = fact();
        right.id = "fact:2".into();
        right.language = "zh-Hant".into();
        assert_eq!(classify(&left, &right, 0.9), ClaimRelation::Equivalent);
        assert_eq!(classify(&left, &right, 0.8), ClaimRelation::Unrelated);
        assert!(is_recall_candidate(0.8));
        assert!(!is_recall_candidate(0.9));
        assert!(!is_recall_candidate(0.5));
    }

    #[test]
    fn a_negated_or_numeric_difference_is_a_contradiction() {
        let left = fact();
        let mut negated = fact();
        negated.id = "fact:2".into();
        negated.qualifier = Some("not".into());
        assert_eq!(classify(&left, &negated, 0.95), ClaimRelation::Contradicts);

        let mut numeric = fact();
        numeric.id = "fact:3".into();
        numeric.object = "delivered".into();
        assert_eq!(classify(&left, &numeric, 0.95), ClaimRelation::Contradicts);

        let mut other = fact();
        other.id = "fact:4".into();
        other.subject = "concept:invoice".into();
        assert_eq!(classify(&left, &other, 0.99), ClaimRelation::Unrelated);
        assert_eq!(classify(&left, &other, f64::NAN), ClaimRelation::Unrelated);
    }

    #[test]
    fn verification_needs_known_evidence_and_cannot_be_repeated() {
        let mut candidate = fact();
        let outcome = verify(
            &mut candidate,
            &["e1".to_string()],
            ReviewDecision::Verify,
            42,
        )
        .unwrap();
        assert_eq!(outcome.state, VerificationState::Verified);
        assert_eq!(candidate.last_verified_at, Some(42));
        assert_eq!(candidate.version, 2);

        assert_eq!(
            verify(
                &mut candidate,
                &["e1".to_string()],
                ReviewDecision::Reject,
                43
            )
            .unwrap_err()
            .code(),
            "LINK_STATE_CONFLICT"
        );

        let mut fresh = fact();
        assert_eq!(
            verify(&mut fresh, &[], ReviewDecision::Verify, 1)
                .unwrap_err()
                .code(),
            "EVIDENCE_REQUIRED"
        );
        assert_eq!(
            verify(&mut fresh, &["e9".to_string()], ReviewDecision::Verify, 1)
                .unwrap_err()
                .code(),
            "NOT_FOUND"
        );
    }

    #[test]
    fn a_contradicted_claim_cannot_be_verified() {
        let mut candidate = fact();
        candidate.contradicted_by.insert("fact:2".into());
        assert_eq!(
            verify(
                &mut candidate,
                &["e1".to_string()],
                ReviewDecision::Verify,
                1
            )
            .unwrap_err()
            .code(),
            "POLICY_DENIED"
        );
        let rejected = verify(
            &mut candidate,
            &["e1".to_string()],
            ReviewDecision::Reject,
            1,
        )
        .unwrap();
        assert_eq!(rejected.state, VerificationState::Rejected);
    }

    #[test]
    fn conflicts_are_listed_deterministically_and_bounded() {
        let target = fact();
        let mut first = fact();
        first.id = "fact:a".into();
        first.object = "cancelled".into();
        let mut second = fact();
        second.id = "fact:b".into();
        second.qualifier = Some("not".into());
        let mut unrelated = fact();
        unrelated.id = "fact:c".into();
        unrelated.predicate = "owner".into();
        let candidates = [second.clone(), first.clone(), unrelated];

        let conflicts = find_conflicts(&target, candidates.iter(), 10).unwrap();
        assert_eq!(
            conflicts
                .iter()
                .map(|candidate| candidate.id.as_str())
                .collect::<Vec<_>>(),
            vec!["fact:a", "fact:b"]
        );
        assert_eq!(
            find_conflicts(&target, candidates.iter(), 1).unwrap().len(),
            1
        );
        assert_eq!(
            find_conflicts(&target, candidates.iter(), 0)
                .unwrap_err()
                .code(),
            "INVALID_ARGUMENT"
        );
    }

    /// A spelling variant of the same language (`zh-Hant` vs `zh-hant`) is the
    /// same language: the ML-A2 shallow normalisation decides, so the pair
    /// never meets the cross-lingual gate (2027-01-01 fix).
    #[test]
    fn spelling_variants_of_one_language_are_not_cross_lingual() {
        let left = fact();
        let mut variant = fact();
        variant.id = "fact:2".into();
        variant.language = left.language.to_uppercase();
        variant.verification = VerificationState::Rejected;
        assert!(
            cross_lingual_gate_decision(&left, &variant).is_none(),
            "a case variant is the same language"
        );
        // Same-language path: `classify` at 1.0 (the gate is not consulted,
        // so a rejected same-language twin stays Equivalent, as before).
        assert_eq!(gated_relation(&left, &variant), ClaimRelation::Equivalent);
    }

    #[test]
    fn cross_lingual_gate_is_only_consulted_across_languages() {
        let left = fact();
        // Same-language pairs never meet the gate — even when one twin's
        // provenance is invalid: the gate (which would refuse on
        // provenance) is skipped and the direct classify path answers.
        let mut rejected_same_language = fact();
        rejected_same_language.id = "fact:2".into();
        rejected_same_language.verification = VerificationState::Rejected;
        assert!(cross_lingual_gate_decision(&left, &left).is_none());
        assert!(
            cross_lingual_gate_decision(&left, &rejected_same_language).is_none(),
            "the same-language path never meets the gate"
        );
        assert_eq!(
            gated_relation(&left, &rejected_same_language),
            ClaimRelation::Equivalent
        );
        // Across the boundary the same pair meets the gate and is refused.
        let mut rejected_cross = fact();
        rejected_cross.id = "fact:3".into();
        rejected_cross.language = "zh".into();
        rejected_cross.verification = VerificationState::Rejected;
        let gate = cross_lingual_gate_decision(&left, &rejected_cross)
            .expect("a cross-lingual encounter meets the gate");
        assert!(!gate.merge_allowed);
        assert!(gate.reasons.contains(&"invalid_provenance"));
        assert_eq!(
            gated_relation(&left, &rejected_cross),
            ClaimRelation::Contradicts
        );
    }

    #[test]
    fn cross_lingual_equivalent_twins_may_merge_as_one_concept() {
        let left = fact();
        let mut right = fact();
        right.id = "fact:2".into();
        right.language = "zh".into();
        let gate = cross_lingual_gate_decision(&left, &right)
            .expect("a cross-lingual encounter meets the gate");
        assert!(gate.merge_allowed, "{gate:?}");
        assert_eq!(gated_relation(&left, &right), ClaimRelation::Equivalent);
    }

    #[test]
    fn cross_lingual_qualifier_incompatibility_is_a_conflict() {
        let left = fact();
        let mut right = fact();
        right.id = "fact:2".into();
        right.language = "zh".into();
        right.qualifier = Some("not".into());
        let gate = cross_lingual_gate_decision(&left, &right)
            .expect("a cross-lingual encounter meets the gate");
        assert!(!gate.merge_allowed);
        assert!(gate.reasons.contains(&"incompatible_qualifier"));
        assert_eq!(gated_relation(&left, &right), ClaimRelation::Contradicts);
    }

    #[test]
    fn cross_lingual_translated_objects_are_not_contradictions() {
        let left = fact();
        let mut right = fact();
        right.id = "fact:2".into();
        right.language = "zh".into();
        right.object = "已發貨".into();
        assert_eq!(
            gated_relation(&left, &right),
            ClaimRelation::Unrelated,
            "a translation is not a denial: differing surface objects across a \
             language boundary are a recall candidate, never a contradiction"
        );
    }

    #[test]
    fn entity_mismatch_across_languages_is_unrelated() {
        let left = fact();
        let mut right = fact();
        right.id = "fact:2".into();
        right.language = "zh".into();
        right.predicate = "狀態".into();
        let gate = cross_lingual_gate_decision(&left, &right)
            .expect("a cross-lingual encounter meets the gate");
        assert!(!gate.merge_allowed);
        assert!(gate.reasons.contains(&"entity_mismatch"));
        assert_eq!(gated_relation(&left, &right), ClaimRelation::Unrelated);
    }

    #[test]
    fn find_conflicts_reports_cross_lingual_gate_refusals_only() {
        let target = fact();
        let mut translated = fact();
        translated.id = "fact:a".into();
        translated.language = "zh".into();
        translated.object = "已發貨".into();
        let mut rejected_twin = fact();
        rejected_twin.id = "fact:b".into();
        rejected_twin.language = "zh".into();
        rejected_twin.verification = VerificationState::Rejected;
        let mut rejected_same_language = fact();
        rejected_same_language.id = "fact:c".into();
        rejected_same_language.verification = VerificationState::Rejected;
        let candidates = [translated, rejected_twin, rejected_same_language];

        let conflicts = find_conflicts(&target, candidates.iter(), 10).unwrap();
        let ids: Vec<&str> = conflicts
            .iter()
            .map(|conflict| conflict.id.as_str())
            .collect();
        assert_eq!(
            ids,
            vec!["fact:b"],
            "only the cross-lingual provenance refusal is a conflict: a \
             translation is not a denial and the same-language path never \
             meets the gate"
        );
    }

    #[test]
    fn decide_group_merges_contests_and_refuses() {
        // Uncontested group (same language, valid provenance): merges with
        // the independent-source confidence (1 - (1-0.7)^2 = 0.91).
        let a = fact();
        let mut b = fact();
        b.id = "fact:2".into();
        match decide_group(&[&a, &b]).expect("decision") {
            GroupDecision::Merge { confidence } => {
                assert!((confidence - 0.91).abs() < 1e-9, "{confidence}");
            }
            other => panic!("expected a merge: {other:?}"),
        }
        // A cross-lingual group with valid provenance merges the same way.
        let mut cross = fact();
        cross.id = "fact:2".into();
        cross.language = "zh".into();
        match decide_group(&[&a, &cross]).expect("decision") {
            GroupDecision::Merge { confidence } => {
                assert!((confidence - 0.91).abs() < 1e-9, "{confidence}");
            }
            other => panic!("expected a merge: {other:?}"),
        }
        // Contested group (same-language qualifier disagreement, small drop):
        // calibrates conservatively to the weakest member (0.55).
        let mut contested = fact();
        contested.id = "fact:2".into();
        contested.confidence = 0.55;
        contested.qualifier = Some("not".into());
        match decide_group(&[&a, &contested]).expect("decision") {
            GroupDecision::Merge { confidence } => {
                assert!((confidence - 0.55).abs() < 1e-9, "{confidence}");
            }
            other => panic!("expected a conservative merge: {other:?}"),
        }
        // False friend: the conservative calibration drops more than 30%
        // below the strongest source (0.7 → 0.4), so the group stays split.
        let mut false_friend = fact();
        false_friend.id = "fact:2".into();
        false_friend.confidence = 0.4;
        false_friend.qualifier = Some("not".into());
        assert_eq!(
            decide_group(&[&a, &false_friend]).expect("decision"),
            GroupDecision::Split {
                gate_refused: false
            }
        );
        // Cross-lingual gate refusal (invalid provenance): the group stays
        // split outright — a refusal is never a silent merge.
        let mut refused = fact();
        refused.id = "fact:2".into();
        refused.language = "zh".into();
        refused.verification = VerificationState::Rejected;
        assert_eq!(
            decide_group(&[&a, &refused]).expect("decision"),
            GroupDecision::Split { gate_refused: true }
        );
    }
}
