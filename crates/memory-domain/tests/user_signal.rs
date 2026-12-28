//! MAPI-54: `memory.user_signal_record` — the §3.5 user-feedback write entry.
//!
//! The properties that matter:
//! - a signal is append-only ranking input: it never rewrites content or
//!   verification state, and repeated signals accumulate;
//! - the operation is scope-gated (`memory:write`);
//! - an unknown, tombstoned or out-of-scope item is a named `NotFound` — the
//!   surface never confirms what exists outside the caller's visibility;
//! - signals survive a persistence round trip.

use std::sync::Arc;

use memory_domain::domain::{
    EpisodeInput, EpisodeOutcome, EpisodeType, Evidence, StoreEpisode, UserSignalRecord,
};
use memory_domain::facts::UserSignalValue;
use memory_domain::persistence::MemoryPersistence;
use memory_domain::service::MemoryService;
use memory_domain::MemoryError;
use serde_json::json;
use storage_ports::testing::{InMemoryMetadata, InMemoryOutbox};
use storage_ports::OutboxPort;
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

const TENANT: &str = "tenant-x";
const PROJECT: &str = "project-x";
const AGENT: &str = "agent-x";

fn context(tenant: &str, scopes: &[&str]) -> RequestContext {
    RequestContext {
        request_id: "req-x".into(),
        trace_id: "trace-x".into(),
        scope: ScopeRef {
            tenant_id: tenant.into(),
            project_id: PROJECT.into(),
            repo_id: None,
            workspace_id: None,
            agent_id: Some(AGENT.into()),
            session_id: Some("session-x".into()),
        },
        principal_id: "tester".into(),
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

fn writer() -> RequestContext {
    context(TENANT, &["memory:read", "memory:write"])
}

fn store_episode(service: &MemoryService, ctx: &RequestContext, summary: &str) -> String {
    service
        .store_episode(
            ctx,
            &StoreEpisode {
                input: EpisodeInput {
                    session_id: "session-x".into(),
                    agent_id: AGENT.into(),
                    agent_depth: 0,
                    episode_type: EpisodeType::ConversationTurn,
                    summary: summary.into(),
                    full_text_ref: None,
                    key_facts: vec!["the sky is blue".into()],
                    outcome: EpisodeOutcome::Success,
                    source_refs: vec!["artifact:sha256:aa".into()],
                    importance_score: 0.6,
                    language: "en".into(),
                    evidence: vec![Evidence {
                        evidence_id: "e1".into(),
                        source_ref: "artifact:sha256:aa".into(),
                        confidence: 0.9,
                        source_group: "doc-a".into(),
                    }],
                },
            },
        )
        .expect("store")
        .resource_id
}

#[test]
fn a_signal_is_appended_and_counts_accumulate() {
    let service = MemoryService::new();
    let ctx = writer();
    let id = store_episode(&service, &ctx, "the sky is blue");
    let first = service
        .user_signal_record(
            &ctx,
            &UserSignalRecord {
                memory_id: id.clone(),
                signal: UserSignalValue::Positive,
                note: Some("useful".into()),
            },
        )
        .expect("first signal");
    assert_eq!(first.signals_recorded, 1);
    assert_eq!(first.signal, UserSignalValue::Positive);
    // A second, opposite signal does not erase the first: feedback is history.
    let second = service
        .user_signal_record(
            &ctx,
            &UserSignalRecord {
                memory_id: id.clone(),
                signal: UserSignalValue::Negative,
                note: None,
            },
        )
        .expect("second signal");
    assert_eq!(second.signals_recorded, 2);
    // The wire enum round-trips through its lowercase form.
    let wire: serde_json::Value = serde_json::to_value(UserSignalValue::Absent).unwrap();
    assert_eq!(wire, serde_json::json!("absent"));
}

/// The registered audit event `memory.user_signal.recorded` (§40.6): the
/// write is auditable like any other state change, and the payload is the
/// closed `{operation_id, memory_id, signal}` set — the free-text note stays
/// on the item and never travels on the outbox.
#[test]
fn a_recorded_signal_is_anchored_on_the_outbox_without_the_note() {
    let outbox = Arc::new(InMemoryOutbox::new());
    let scope = ScopeRef {
        tenant_id: TENANT.into(),
        project_id: PROJECT.into(),
        repo_id: None,
        workspace_id: None,
        agent_id: Some(AGENT.into()),
        session_id: Some("session-x".into()),
    };
    let service = MemoryService::new().with_outbox(outbox.clone(), scope.clone());
    let ctx = writer();
    let id = store_episode(&service, &ctx, "the sky is blue");
    service
        .user_signal_record(
            &ctx,
            &UserSignalRecord {
                memory_id: id.clone(),
                signal: UserSignalValue::Positive,
                note: Some("useful".into()),
            },
        )
        .expect("signal");
    let events = outbox
        .pending(&scope, "audit-consumer", 100)
        .expect("pending");
    let recorded = events
        .iter()
        .find(|e| e.event_type == "memory.user_signal.recorded")
        .expect("the signal audit event is on the outbox");
    assert_eq!(recorded.aggregate_ref, id);
    assert_eq!(
        recorded.payload,
        json!({
            "operation_id": "memory.user_signal_record",
            "memory_id": id,
            "signal": "positive",
        }),
        "the audit payload is the closed set — the signal value only"
    );
    assert!(
        !recorded.payload.to_string().contains("useful"),
        "the free-text note stays on the item, never on the outbox"
    );
}

#[test]
fn a_read_only_caller_is_refused_by_name() {
    let service = MemoryService::new();
    let ctx = writer();
    let id = store_episode(&service, &ctx, "the sky is blue");
    let reader = context(TENANT, &["memory:read"]);
    let error = service
        .user_signal_record(
            &reader,
            &UserSignalRecord {
                memory_id: id,
                signal: UserSignalValue::Positive,
                note: None,
            },
        )
        .expect_err("a write scope is required");
    assert!(matches!(error, MemoryError::Forbidden { .. }), "{error:?}");
}

#[test]
fn an_unknown_item_is_a_named_not_found_without_creating_anything() {
    let service = MemoryService::new();
    let ctx = writer();
    let error = service
        .user_signal_record(
            &ctx,
            &UserSignalRecord {
                memory_id: "mem:missing".into(),
                signal: UserSignalValue::Positive,
                note: None,
            },
        )
        .expect_err("unknown items are refused");
    assert!(matches!(error, MemoryError::NotFound { .. }), "{error:?}");
}

#[test]
fn another_tenants_item_is_not_found_not_a_leak() {
    let service = MemoryService::new();
    let owner = writer();
    let id = store_episode(&service, &owner, "the sky is blue");
    let stranger = context("tenant-y", &["memory:read", "memory:write"]);
    let error = service
        .user_signal_record(
            &stranger,
            &UserSignalRecord {
                memory_id: id,
                signal: UserSignalValue::Negative,
                note: None,
            },
        )
        .expect_err("the signal surface never confirms cross-tenant items");
    assert!(matches!(error, MemoryError::NotFound { .. }), "{error:?}");
}

#[test]
fn signals_survive_a_persistence_round_trip() {
    let service = MemoryService::new();
    let ctx = writer();
    let id = store_episode(&service, &ctx, "the sky is blue");
    service
        .user_signal_record(
            &ctx,
            &UserSignalRecord {
                memory_id: id.clone(),
                signal: UserSignalValue::Positive,
                note: Some("kept".into()),
            },
        )
        .expect("signal");
    let snapshot = service.snapshot_state();
    let port = InMemoryMetadata::new();
    let scope = ScopeRef {
        tenant_id: TENANT.into(),
        project_id: PROJECT.into(),
        repo_id: None,
        workspace_id: None,
        agent_id: None,
        session_id: None,
    };
    let persistence = MemoryPersistence::new(scope);
    persistence.save(&port, &snapshot).expect("saved");
    let loaded = persistence.load(&port).expect("loaded").expect("state");
    let restored = MemoryService::new();
    restored.apply_state(&loaded);
    // The restored item still carries its signal history: a second signal
    // lands on top of the first, not beside a reset counter.
    let receipt = restored
        .user_signal_record(
            &ctx,
            &UserSignalRecord {
                memory_id: id,
                signal: UserSignalValue::Absent,
                note: None,
            },
        )
        .expect("signal after restore");
    assert_eq!(receipt.signals_recorded, 2);
}
