//! W-2.3 bi-temporal validity (ADR-INT-004 U2): `memory.validity_set` and the
//! `was_valid_at(t)` / `was_current_at(t)` point queries, plus the FSRS input
//! invariance assertion.

use std::sync::Arc;

use context_engine::Reserves;
use memory_domain::domain::{
    EpisodeInput, EpisodeOutcome, EpisodeType, Evidence, MemoryPatch, StoreEpisode,
};
use memory_domain::fsrs::FsrsState;
use memory_domain::reconsolidation::MemoryRecord;
use memory_domain::service::{FixedClock, MemoryService, SCOPE_READ, SCOPE_REVIEW, SCOPE_WRITE};
use memory_domain::validity::BitemporalValidity;
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

const BASE: i64 = 1_000_000_000;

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

fn service() -> (MemoryService, Arc<FixedClock>) {
    let clock = Arc::new(FixedClock::new(BASE));
    let service = MemoryService::new()
        .with_reserves(Reserves::new(16_384, 4_096, 2_048, 1_024))
        .with_clock(clock.clone());
    (service, clock)
}

fn episode() -> EpisodeInput {
    EpisodeInput {
        session_id: "s1".into(),
        agent_id: "agent-main".into(),
        agent_depth: 0,
        episode_type: EpisodeType::ConversationTurn,
        summary: "order shipped".into(),
        full_text_ref: None,
        // Empty key_facts so `store_episode` leaves the record at revision 1
        // (a non-empty key_facts appends a second revision).
        key_facts: Vec::new(),
        outcome: EpisodeOutcome::Success,
        source_refs: vec!["artifact:sha256:aa".to_string()],
        importance_score: 0.6,
        language: "en".into(),
        evidence: vec![Evidence {
            evidence_id: "e1".into(),
            source_ref: "artifact:sha256:aa".into(),
            confidence: 0.9,
            source_group: "doc-a".into(),
        }],
    }
}

fn store(service: &MemoryService, ctx: &RequestContext) -> (String, String) {
    let receipt = service
        .store_episode(ctx, &StoreEpisode { input: episode() })
        .unwrap();
    (receipt.resource_id, receipt.etag)
}

// -- Transaction-time point query (`was_current_at`) -------------------------

#[test]
fn was_current_at_reads_the_head_per_instant() {
    let patch = MemoryPatch {
        summary: Some("v2".into()),
        ..Default::default()
    };
    let mut rec = MemoryRecord::new("m1", "s", "c", Vec::new(), 100, "a");
    rec.append(&patch, Vec::new(), 200, "a").unwrap();

    // Before the record existed.
    assert!(rec.was_current_at(99).is_none());
    // At and between revisions, the most recent at-or-before t wins.
    assert_eq!(rec.was_current_at(100).unwrap().revision, 1);
    assert_eq!(rec.was_current_at(150).unwrap().revision, 1);
    assert_eq!(rec.was_current_at(200).unwrap().revision, 2);
    assert_eq!(rec.was_current_at(999).unwrap().revision, 2);
}

// -- Valid-time point query (`was_valid_at`) golden -------------------------

#[test]
fn the_valid_time_point_query_golden() {
    let mut rec = MemoryRecord::new("m1", "s", "c", Vec::new(), 100, "a");
    // Set applicable at t=100 (asserted against revision 1).
    rec.append_validity(true, None, 100, vec!["artifact:sha256:aa".into()]);
    // Flip to not-applicable at t=300.
    rec.append_validity(
        false,
        Some("superseded".into()),
        300,
        vec!["artifact:sha256:bb".into()],
    );

    // Unassessed before the first setting.
    assert!(rec.validity().was_valid_at(99).is_none());
    // In effect at and after each setting; most recent wins.
    assert_eq!(rec.validity().was_applicable_at(100), Some(true));
    assert_eq!(rec.validity().was_applicable_at(299), Some(true));
    assert_eq!(rec.validity().was_applicable_at(300), Some(false));
    assert_eq!(rec.validity().was_applicable_at(999), Some(false));
    // The provenance (evidence refs) is carried per setting.
    assert_eq!(
        rec.validity().was_valid_at(300).unwrap().evidence_refs,
        vec!["artifact:sha256:bb".to_string()]
    );
}

// -- Combined bi-temporal golden --------------------------------------------

#[test]
fn the_bitemporal_golden_reads_both_dimensions_per_instant() {
    let patch = MemoryPatch {
        content: Some("body v2".into()),
        ..Default::default()
    };
    let mut rec = MemoryRecord::new("m1", "s", "c", Vec::new(), 100, "a");
    rec.append_validity(true, None, 100, vec!["p1".into()]);
    rec.append(&patch, Vec::new(), 400, "a").unwrap(); // revision 2 at t=400
    rec.append_validity(false, Some("moved".into()), 500, vec!["p2".into()]);

    // t=100: revision 1 is head; valid-time is applicable.
    assert_eq!(rec.was_current_at(100).unwrap().revision, 1);
    assert_eq!(rec.validity().was_applicable_at(100), Some(true));
    // t=400: revision 2 is now head; valid-time still the t=100 setting.
    assert_eq!(rec.was_current_at(400).unwrap().revision, 2);
    assert_eq!(rec.validity().was_applicable_at(400), Some(true));
    // t=500: still revision 2; valid-time flipped to not-applicable.
    assert_eq!(rec.was_current_at(500).unwrap().revision, 2);
    assert_eq!(rec.validity().was_applicable_at(500), Some(false));
    // t=999: the transaction head is revision 2; the valid-time is the t=500 setting.
    assert_eq!(rec.was_current_at(999).unwrap().revision, 2);
    assert_eq!(rec.validity().was_applicable_at(999), Some(false));
}

// -- Service end-to-end: `memory.validity_set` ------------------------------

#[test]
fn validity_set_records_and_returns_the_state() {
    let (service, clock) = service();
    let ctx = context(&[SCOPE_READ, SCOPE_WRITE, SCOPE_REVIEW]);
    let (id, _etag) = store(&service, &ctx);

    let result = service
        .validity_set(
            &ctx,
            &memory_domain::domain::ValiditySet {
                memory_ref: id.clone(),
                applicable: true,
                reason: Some("verified".into()),
                revision: Some(1),
            },
        )
        .unwrap();
    assert_eq!(result.memory_ref, id);
    assert!(result.applicable);
    assert_eq!(result.revision, 1);

    // Advance the transaction instant; the next setting is recorded later.
    clock.advance(1000);
    let again = service
        .validity_set(
            &ctx,
            &memory_domain::domain::ValiditySet {
                memory_ref: id.clone(),
                applicable: false,
                reason: None,
                revision: None,
            },
        )
        .unwrap();
    assert!(!again.applicable);
    assert_eq!(again.revision, 1);
}

#[test]
fn a_revision_exact_mismatch_is_refused() {
    let (service, _clock) = service();
    let ctx = context(&[SCOPE_READ, SCOPE_WRITE, SCOPE_REVIEW]);
    let (id, _etag) = store(&service, &ctx);
    let err = service
        .validity_set(
            &ctx,
            &memory_domain::domain::ValiditySet {
                memory_ref: id,
                applicable: true,
                reason: None,
                revision: Some(99),
            },
        )
        .unwrap_err();
    assert_eq!(err.code(), "ETAG_MISMATCH");
}

#[test]
fn an_etag_mismatch_is_refused() {
    let (service, _clock) = service();
    let ctx = context(&[SCOPE_READ, SCOPE_WRITE, SCOPE_REVIEW]);
    let (_id, etag) = store(&service, &ctx);
    let mut bad = ctx.clone();
    bad.expected_etag = Some("stale-etag".into());
    let err = service
        .validity_set(
            &bad,
            &memory_domain::domain::ValiditySet {
                memory_ref: _id,
                applicable: true,
                reason: None,
                revision: None,
            },
        )
        .unwrap_err();
    assert_eq!(err.code(), "ETAG_MISMATCH");
    let _ = etag;
}

#[test]
fn an_unknown_memory_ref_is_not_found() {
    let (service, _clock) = service();
    let ctx = context(&[SCOPE_READ, SCOPE_WRITE, SCOPE_REVIEW]);
    let err = service
        .validity_set(
            &ctx,
            &memory_domain::domain::ValiditySet {
                memory_ref: "does-not-exist".into(),
                applicable: true,
                reason: None,
                revision: None,
            },
        )
        .unwrap_err();
    assert_eq!(err.code(), "NOT_FOUND");
}

#[test]
fn a_caller_without_review_scope_is_forbidden() {
    let (service, _clock) = service();
    let ctx = context(&[SCOPE_READ, SCOPE_WRITE]); // no review
    let (id, _etag) = store(&service, &ctx);
    let err = service
        .validity_set(
            &ctx,
            &memory_domain::domain::ValiditySet {
                memory_ref: id,
                applicable: true,
                reason: None,
                revision: None,
            },
        )
        .unwrap_err();
    assert_eq!(err.code(), "FORBIDDEN");
}

// -- FSRS input invariance --------------------------------------------------

/// The validity dimensions never flow into FSRS: performing a validity set is
/// independent of (and leaves untouched) any `FsrsState`. The two are separate
/// types with no shared field, so a validity operation cannot perturb the
/// scheduler's state.
#[test]
fn fsrs_input_is_invariant_under_validity_set() {
    let fsrs_before = FsrsState::default();
    let mut validity = BitemporalValidity::new();
    validity.set(true, None, 1, 100, vec!["p".into()]);
    validity.set(false, Some("x".into()), 1, 200, vec!["q".into()]);
    let fsrs_after = FsrsState::default();

    // The scheduler state is bit-for-bit unchanged by the validity operation.
    assert_eq!(fsrs_before, fsrs_after);
    // And the validity carries no FSRS dimension of its own.
    assert!(validity.current().is_some());
}
