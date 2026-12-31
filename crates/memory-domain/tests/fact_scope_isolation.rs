//! RM-B3: fact lookups, quarantine freezing and contradiction derivation are
//! all bounded by the caller's tenant/project.
//!
//! - positive: the caller's own facts merge/verify/quarantine normally;
//! - negative: another tenant's fact id is `NOT_FOUND` (no field of it is
//!   returned, and existence is not confirmed);
//! - authorization: `SCOPE_CONSOLIDATE`/`SCOPE_REVIEW` is checked before any
//!   lookup (a refusal never reveals whether the id exists);
//! - failure: a quarantine opened in one tenant never freezes another
//!   tenant's promotion, and a contradicting claim of another tenant never
//!   marks this tenant's fact as contradicted.

use context_engine::Reserves;
use memory_domain::domain::{
    Evidence, FactDecision, MemoryKind, MergeGate, ProposeFact, Ref, SemanticFactInput, VerifyFact,
};
use memory_domain::poisoning::SourceObservation;
use memory_domain::service::{
    FixedClock, MemoryService, SCOPE_CONSOLIDATE, SCOPE_MANAGE, SCOPE_READ, SCOPE_REVIEW,
    SCOPE_WRITE,
};
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

const ALL_SCOPES: &[&str] = &[
    SCOPE_READ,
    SCOPE_WRITE,
    SCOPE_REVIEW,
    SCOPE_CONSOLIDATE,
    SCOPE_MANAGE,
];

fn context(tenant: &str, scopes: &[&str]) -> RequestContext {
    RequestContext {
        request_id: "req-b3".into(),
        trace_id: "trace-b3".into(),
        scope: ScopeRef {
            tenant_id: tenant.to_string(),
            project_id: "project-b".into(),
            repo_id: None,
            workspace_id: Some("task-1".into()),
            agent_id: Some("agent-main".into()),
            session_id: Some("s1".into()),
        },
        principal_id: "principal".into(),
        scopes: scopes.iter().map(|scope| (*scope).to_string()).collect(),
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    }
}

fn full(tenant: &str) -> RequestContext {
    context(tenant, ALL_SCOPES)
}

fn service() -> MemoryService {
    let clock = std::sync::Arc::new(FixedClock::new(1_000_000_000));
    MemoryService::new()
        .with_reserves(Reserves::new(16_384, 4_096, 2_048, 1_024))
        .with_clock(clock)
}

fn evidence(id: &str, group: &str) -> Evidence {
    Evidence {
        evidence_id: id.to_string(),
        source_ref: format!("artifact:sha256:{id}"),
        confidence: 0.9,
        source_group: group.to_string(),
    }
}

fn fact_input(object: &str, group: &str) -> SemanticFactInput {
    SemanticFactInput {
        subject: Ref::new("concept:order", MemoryKind::Semantic, "\"1\""),
        predicate: "status".to_string(),
        object: object.to_string(),
        language: "en".to_string(),
        evidence: vec![evidence("e0", group)],
        confidence: 0.7,
    }
}

fn propose(service: &MemoryService, ctx: &RequestContext, object: &str, group: &str) -> Ref {
    service
        .propose_fact(
            ctx,
            &ProposeFact {
                input: fact_input(object, group),
            },
        )
        .expect("propose fact")
}

fn quarantine(service: &MemoryService, ctx: &RequestContext, group: &str) {
    service
        .quarantine_source(
            ctx,
            &SourceObservation {
                source_group: group.to_string(),
                source_mutated: true,
                writes_last_hour: 1,
                contradictions_last_hour: 0,
                trust_delta_z: 0.1,
                instruction_like: false,
            },
        )
        .expect("quarantine source");
}

/// Positive: the caller's own facts pass the merge gate.
#[test]
fn a_merge_gate_over_own_facts_answers_allow() {
    let service = service();
    let ctx = full("tenant-a");
    let target = propose(&service, &ctx, "shipped", "doc-0");
    let candidate = propose(&service, &ctx, "shipped", "doc-0");
    let result = service
        .merge_gate(
            &ctx,
            &MergeGate {
                target_ref: target.id.clone(),
                // The merged set must keep the target (no-drop invariant).
                candidate_fact_ids: vec![target.id.clone(), candidate.id.clone()],
                candidate_confidence: Some(0.8),
            },
        )
        .expect("merge gate");
    assert!(result.allowed);
    assert!(!result.facts_reduced);
    assert!(!result.confidence_reduced);
    assert_eq!(result.target_ref, target.id);
}

/// Negative: another tenant's fact id is `NOT_FOUND` — the verdict never
/// reveals the foreign claim's subject or confidence.
#[test]
fn another_tenants_fact_is_not_found_through_the_merge_gate() {
    let service = service();
    let a = full("tenant-a");
    let b = full("tenant-b");
    let foreign = propose(&service, &b, "shipped", "doc-0");
    let mine = propose(&service, &a, "shipped", "doc-0");

    // Foreign target id.
    let error = service
        .merge_gate(
            &a,
            &MergeGate {
                target_ref: foreign.id.clone(),
                candidate_fact_ids: vec![mine.id.clone()],
                candidate_confidence: None,
            },
        )
        .expect_err("foreign target is absent");
    assert_eq!(error.code(), "NOT_FOUND");

    // Foreign candidate id.
    let error = service
        .merge_gate(
            &a,
            &MergeGate {
                target_ref: mine.id.clone(),
                candidate_fact_ids: vec![mine.id.clone(), foreign.id.clone()],
                candidate_confidence: None,
            },
        )
        .expect_err("foreign candidate is absent");
    assert_eq!(error.code(), "NOT_FOUND");
}

/// Authorization: a caller without `memory:consolidate` is refused before any
/// lookup — a refusal says nothing about whether the id exists.
#[test]
fn a_merge_gate_without_the_scope_is_forbidden_before_the_lookup() {
    let service = service();
    let foreign = propose(&service, &full("tenant-b"), "shipped", "doc-0");
    let unauthorized = context("tenant-a", &[SCOPE_READ]);
    let error = service
        .merge_gate(
            &unauthorized,
            &MergeGate {
                target_ref: foreign.id.clone(),
                candidate_fact_ids: vec![foreign.id.clone()],
                candidate_confidence: None,
            },
        )
        .expect_err("refused");
    assert_eq!(error.code(), "FORBIDDEN");
}

/// Failure: a quarantine opened in one tenant does not freeze another
/// tenant's promotion of a fact backed by the same source group.
#[test]
fn a_quarantine_never_freezes_another_tenants_promotion() {
    let service = service();
    let a = full("tenant-a");
    let b = full("tenant-b");
    let a_fact = propose(&service, &a, "shipped", "doc-0");
    let b_fact = propose(&service, &b, "shipped", "doc-0");

    quarantine(&service, &a, "doc-0");
    assert!(service.is_quarantined(&a, "doc-0"));
    assert!(
        !service.is_quarantined(&b, "doc-0"),
        "tenant-b never opened a quarantine for doc-0"
    );

    // tenant-a is frozen …
    assert_eq!(
        service
            .verify_fact(
                &a,
                &VerifyFact {
                    fact: a_fact.clone(),
                    evidence_ids: vec!["e0".into()],
                    decision: FactDecision::Verify,
                    expected_etag: a_fact.revision.clone(),
                }
            )
            .unwrap_err()
            .code(),
        "POLICY_DENIED"
    );
    // … tenant-b is not.
    let receipt = service
        .verify_fact(
            &b,
            &VerifyFact {
                fact: b_fact.clone(),
                evidence_ids: vec!["e0".into()],
                decision: FactDecision::Verify,
                expected_etag: b_fact.revision.clone(),
            },
        )
        .expect("tenant-b's promotion is not frozen by tenant-a's quarantine");
    assert!(receipt.changed);
}

/// Failure: another tenant's contradicting claim does not mark this tenant's
/// fact as contradicted when it is verified.
#[test]
fn another_tenants_claim_never_contradicts_this_tenants_fact() {
    let memory = service();
    let a = full("tenant-a");
    let b = full("tenant-b");
    let a_fact = propose(&memory, &a, "shipped", "doc-0");
    // A contradicting claim (same subject/predicate, different object) that
    // belongs to tenant-b only.
    propose(&memory, &b, "cancelled", "doc-0");

    let receipt = memory
        .verify_fact(
            &a,
            &VerifyFact {
                fact: a_fact.clone(),
                evidence_ids: vec!["e0".into()],
                decision: FactDecision::Verify,
                expected_etag: a_fact.revision.clone(),
            },
        )
        .expect("tenant-a's fact verifies");
    assert!(receipt.changed);

    // And the same contradiction inside tenant-a's own scope is still caught:
    // a second fact of tenant-a contradicts the first.
    let second_service = service();
    let first = propose(&second_service, &a, "shipped", "doc-0");
    propose(&second_service, &a, "cancelled", "doc-0");
    assert_eq!(
        second_service
            .verify_fact(
                &a,
                &VerifyFact {
                    fact: first.clone(),
                    evidence_ids: vec!["e0".into()],
                    decision: FactDecision::Verify,
                    expected_etag: first.revision.clone(),
                }
            )
            .unwrap_err()
            .code(),
        "POLICY_DENIED",
        "a contradiction inside the tenant's own scope is still derived"
    );
}
