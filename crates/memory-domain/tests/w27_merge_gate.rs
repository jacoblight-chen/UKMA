//! W-2.7 merge gate (U9 invariants, ADR-INT-014 / §4.14): `memory.merge_gate`
//! is a read-only policy gate (registry `events: []`, `state_machine:
//! read_only`) that checks the assertable U9 invariants before a merge is
//! allowed:
//! - **no drop / no generalize**: the target claim stays in the merged set
//!   (`facts_reduced`; a generalized replacement removes the more-specific
//!   target, so it is the same assertable check);
//! - **no weaken**: the merged confidence is not below the target's
//!   (`confidence_reduced`);
//! - **same identity**: every candidate fact shares the target's subject (a
//!   cross-identity merge is refused even when the other two hold).
//!
//! The golden pins the four violation types (drop / weaken / generalize /
//! cross identity) each refused and the legitimate merge allowed.

use memory_domain::domain::{Evidence, MemoryKind, MergeGate, ProposeFact, Ref, SemanticFactInput};
use memory_domain::service::MemoryService;
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

fn context(scopes: &[&str]) -> RequestContext {
    RequestContext {
        request_id: "req-1".into(),
        trace_id: "trace-1".into(),
        scope: ScopeRef {
            tenant_id: "tenant-a".into(),
            project_id: "project-b".into(),
            repo_id: None,
            workspace_id: Some("task-1".into()),
            agent_id: Some("agent-main".into()),
            session_id: Some("s1".into()),
        },
        principal_id: "principal".into(),
        scopes: scopes.iter().map(|s| (*s).to_string()).collect(),
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    }
}

/// A context that may create facts (`memory:write`) and gate merges
/// (`memory:consolidate`).
fn setup_ctx() -> RequestContext {
    context(&["memory:write", "memory:consolidate"])
}

/// A context that may only gate merges.
fn gate_ctx() -> RequestContext {
    context(&["memory:consolidate"])
}

/// Create a stored fact with the given `subject` (identity) and `confidence`;
/// returns its fact id (used as `target_ref` / a `candidate_fact_ids` entry).
fn make_fact(service: &MemoryService, subject: &str, confidence: f64) -> String {
    service
        .propose_fact(
            &setup_ctx(),
            &ProposeFact {
                input: SemanticFactInput {
                    subject: Ref::new(subject, MemoryKind::Semantic, "etag"),
                    predicate: "is".into(),
                    object: "blue".into(),
                    language: "en".into(),
                    evidence: vec![Evidence {
                        evidence_id: "e1".into(),
                        source_ref: "artifact:sha256:aa".into(),
                        confidence: 0.9,
                        source_group: "doc-a".into(),
                    }],
                    confidence,
                },
            },
        )
        .expect("fact stored")
        .id
}

fn gate(
    service: &MemoryService,
    target: &str,
    candidates: &[String],
    confidence: Option<f64>,
) -> memory_domain::domain::MergeGateResult {
    service
        .merge_gate(
            &gate_ctx(),
            &MergeGate {
                target_ref: target.to_string(),
                candidate_fact_ids: candidates.to_vec(),
                candidate_confidence: confidence,
            },
        )
        .expect("gate")
}

/// Legitimate merge: the target is preserved, every candidate shares the
/// target's identity, and the merged confidence is not below the target's.
#[test]
fn legitimate_merge_is_allowed() {
    let service = MemoryService::new();
    let target = make_fact(&service, "sky", 0.9);
    let added = make_fact(&service, "sky", 0.95);
    let result = gate(&service, &target, &[target.clone(), added], Some(0.95));
    assert!(
        result.allowed,
        "a non-reducing, same-identity merge is allowed"
    );
    assert!(!result.facts_reduced);
    assert!(!result.confidence_reduced);
}

/// DROP: the target claim is absent from the merged set → `facts_reduced`.
#[test]
fn a_drop_is_refused() {
    let service = MemoryService::new();
    let target = make_fact(&service, "sky", 0.9);
    let other = make_fact(&service, "sky", 0.9);
    // The merged set keeps `other` but not the target.
    let result = gate(&service, &target, &[other], None);
    assert!(!result.allowed, "a merge that drops the target is refused");
    assert!(result.facts_reduced, "the target claim is reduced");
    assert!(!result.confidence_reduced);
}

/// GENERALIZE: the target is replaced by a more-general claim of the same
/// identity (a new fact is added, the target is removed) → `facts_reduced`.
#[test]
fn a_generalize_is_refused() {
    let service = MemoryService::new();
    let target = make_fact(&service, "sky", 0.9);
    // A "more general" replacement (same identity, different claim).
    let general = make_fact(&service, "sky", 0.9);
    let result = gate(&service, &target, &[general], None);
    assert!(
        !result.allowed,
        "a merge that generalizes (drops the target) is refused"
    );
    assert!(
        result.facts_reduced,
        "generalizing replaces the target, reducing the set"
    );
    assert!(!result.confidence_reduced);
}

/// WEAKEN: the merged confidence is below the target's → `confidence_reduced`.
#[test]
fn a_weaken_is_refused() {
    let service = MemoryService::new();
    let target = make_fact(&service, "sky", 0.9);
    // The target is preserved (no drop), but the confidence is lowered.
    let result = gate(&service, &target, std::slice::from_ref(&target), Some(0.5));
    assert!(
        !result.allowed,
        "a merge that weakens the confidence is refused"
    );
    assert!(!result.facts_reduced);
    assert!(result.confidence_reduced, "the confidence is reduced");
}

/// CROSS IDENTITY: a candidate fact of a different subject is refused even
/// when the target is preserved and the confidence is not reduced — this is
/// the only violation in the scenario.
#[test]
fn a_cross_identity_merge_is_refused() {
    let service = MemoryService::new();
    let target = make_fact(&service, "sky", 0.9);
    let foreign = make_fact(&service, "sea", 0.95);
    let result = gate(&service, &target, &[target.clone(), foreign], Some(0.95));
    assert!(!result.allowed, "a cross-identity merge is refused");
    assert!(!result.facts_reduced, "the target is preserved here");
    assert!(
        !result.confidence_reduced,
        "the confidence is not reduced here"
    );
}

/// A missing target (or candidate) fact is a `NOT_FOUND` — the gate reads
/// each candidate's identity from the store, so an unknown id cannot be gated.
#[test]
fn a_missing_fact_is_not_found() {
    let service = MemoryService::new();
    let err = service
        .merge_gate(
            &gate_ctx(),
            &MergeGate {
                target_ref: "fact:does-not-exist".into(),
                candidate_fact_ids: Vec::new(),
                candidate_confidence: None,
            },
        )
        .expect_err("must refuse");
    assert!(
        matches!(err, memory_domain::domain::MemoryError::NotFound { .. }),
        "expected NotFound, got {err:?}"
    );
}

/// A caller without `memory:consolidate` is refused (`FORBIDDEN`).
#[test]
fn a_missing_consolidate_scope_is_forbidden() {
    let service = MemoryService::new();
    let target = make_fact(&service, "sky", 0.9);
    let err = service
        .merge_gate(
            &context(&["memory:read"]),
            &MergeGate {
                target_ref: target,
                candidate_fact_ids: Vec::new(),
                candidate_confidence: None,
            },
        )
        .expect_err("must refuse");
    assert!(
        matches!(err, memory_domain::domain::MemoryError::Forbidden { .. }),
        "expected Forbidden, got {err:?}"
    );
}
