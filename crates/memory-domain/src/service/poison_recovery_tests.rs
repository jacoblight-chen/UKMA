//! OP-A2: a panic while the domain lock is held must not take the whole
//! memory domain down.
//!
//! Before this card, `MemoryService::lock` was `self.state.lock()
//! .expect("memory service state poisoned")`: one panic poisoned the mutex and
//! every later `memory.*` call panicked too (the domain answered nothing while
//! the lock-free `health` probe stayed green). The recovery policy now lives in
//! `ukma_types::lock`: recover the guard, count the recovery, clear the poison.

use super::*;

fn context() -> RequestContext {
    RequestContext {
        request_id: "req-poison".into(),
        trace_id: "trace-poison".into(),
        scope: ukma_contracts::ScopeRef {
            tenant_id: "tenant-poison".into(),
            project_id: "project-poison".into(),
            repo_id: None,
            workspace_id: None,
            agent_id: Some("agent".into()),
            session_id: Some("s1".into()),
        },
        principal_id: "tester".into(),
        scopes: vec!["memory:read".into(), "memory:write".into()],
        deadline_at: None,
        consistency: ukma_contracts::Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    }
}

fn episode_input(summary: &str) -> crate::domain::StoreEpisode {
    crate::domain::StoreEpisode {
        input: crate::domain::EpisodeInput {
            session_id: "s1".into(),
            agent_id: "agent".into(),
            agent_depth: 0,
            episode_type: crate::domain::EpisodeType::ConversationTurn,
            summary: summary.into(),
            full_text_ref: None,
            key_facts: Vec::new(),
            outcome: crate::domain::EpisodeOutcome::Success,
            importance_score: 0.5,
            evidence: Vec::new(),
            source_refs: Vec::new(),
            language: String::new(),
        },
    }
}

/// Failure path: the holder panics while holding the domain lock; the *next*
/// write must still land (the guard is recovered, not refused) and the recovery
/// must be counted (never silent).
#[test]
fn a_panicked_holder_does_not_take_the_memory_domain_down() {
    use std::sync::Arc;

    let service = Arc::new(MemoryService::new());
    let ctx = context();
    // A write before the panic proves the service works normally.
    service
        .store_episode(&ctx, &episode_input("before the panic"))
        .expect("the domain works before the panic");
    let before = service.recovered_lock_count();

    let held = Arc::clone(&service);
    let panicked = std::thread::spawn(move || {
        let _guard = held.lock();
        panic!("the holder panics on purpose");
    })
    .join();
    assert!(panicked.is_err(), "the holder must have panicked");

    // Positive after failure: the very next write goes through.
    let receipt = service
        .store_episode(&ctx, &episode_input("after the panic"))
        .expect("store_episode recovers the poisoned lock instead of panicking");
    assert!(!receipt.resource_id.is_empty(), "the write landed");
    assert!(
        service.recovered_lock_count() > before,
        "the recovery is counted, so it can never pass unobserved"
    );

    // And the state is consistent: the earlier record is still readable.
    let state = service.lock();
    assert_eq!(state.items.len(), 2, "both episodes are present");
}

/// Positive: a healthy service never counts a recovery, and the counter the
/// domain exposes is the shared one (`ukma_types::lock`).
#[test]
fn a_healthy_service_counts_no_recovery() {
    let service = MemoryService::new();
    let ctx = context();
    let before = service.recovered_lock_count();
    service
        .store_episode(&ctx, &episode_input("no panic here"))
        .expect("the domain works");
    drop(service.lock());
    assert_eq!(
        service.recovered_lock_count(),
        before,
        "a healthy lock is never counted as recovered"
    );
    assert_eq!(
        service.recovered_lock_count(),
        ukma_types::lock::poison_recovered_count(),
        "the domain exposes the shared counter, not a private copy"
    );
}
