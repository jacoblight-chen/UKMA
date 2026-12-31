//! INV-06 (never silently degrade) — outbox event delivery contract tests.
//!
//! A failed `OutboxPort::enqueue` must (1) propagate to the caller when the
//! call's purpose is the event (`emit_pack_completed`), (2) be recorded in
//! the auditable in-service trail (`event_delivery_failures`), and (3) never
//! abort a mutation that already succeeded (the 19 operational
//! `record_event` callers keep their existing wire behavior).

use std::sync::Arc;

use memory_domain::domain::MemoryError;
use memory_domain::service::{MemoryService, PackCompleted};
use storage_ports::{OutboxEvent, OutboxPort, StorageError};
use ukma_contracts::ScopeRef;

/// An outbox that refuses every enqueue: the backend is unavailable.
struct RejectingOutbox;

impl OutboxPort for RejectingOutbox {
    fn enqueue(
        &self,
        _scope: &ScopeRef,
        _event: OutboxEvent,
    ) -> std::result::Result<(), StorageError> {
        Err(StorageError::CapabilityUnavailable {
            capability: "outbox",
        })
    }

    fn pending(
        &self,
        _scope: &ScopeRef,
        _consumer: &str,
        _limit: usize,
    ) -> std::result::Result<Vec<OutboxEvent>, StorageError> {
        Ok(Vec::new())
    }

    fn ack(
        &self,
        _scope: &ScopeRef,
        _consumer: &str,
        _event_id: &str,
    ) -> std::result::Result<(), StorageError> {
        Ok(())
    }

    fn dead_letter(
        &self,
        _scope: &ScopeRef,
        _consumer: &str,
        _event_id: &str,
        _reason: &str,
    ) -> std::result::Result<(), StorageError> {
        Ok(())
    }

    fn dead_letters(
        &self,
        _scope: &ScopeRef,
        _consumer: &str,
    ) -> std::result::Result<Vec<String>, StorageError> {
        Ok(Vec::new())
    }
}

fn scope() -> ScopeRef {
    ScopeRef {
        tenant_id: "tenant-obx".into(),
        project_id: "project-obx".into(),
        repo_id: None,
        workspace_id: None,
        agent_id: None,
        session_id: None,
    }
}

fn pack() -> PackCompleted<'static> {
    PackCompleted {
        pack_id: "pack-9",
        kind: "export",
        direction: "export",
        entries: 1,
        digest: "d",
        encrypted: false,
        revision: 3,
    }
}

/// Positive path: a healthy outbox enqueues and the failure trail stays empty.
#[test]
fn a_healthy_outbox_records_no_failure() {
    let concrete = Arc::new(storage_ports::testing::InMemoryOutbox::new());
    let service = MemoryService::new().with_outbox(concrete.clone(), scope());
    service
        .emit_pack_completed(&pack())
        .expect("the event is enqueued");
    assert_eq!(concrete.len(&scope()), 1, "the event is enqueued");
    assert!(service.event_delivery_failures().is_empty());
}

/// The memory write operations publish their registered domain event on the
/// durable outbox: `memory.store_episode` → `memory.episode.committed`,
/// `memory.put_working_block` → `memory.working.updated`,
/// `memory.remove_working_block` → `memory.working.removed`.
#[test]
fn memory_writes_publish_their_domain_events() {
    use memory_domain::domain::{
        BlockKind, EpisodeInput, EpisodeOutcome, EpisodeType, PutWorkingBlock, RemoveWorkingBlock,
        StoreEpisode, WorkingBlockInput,
    };
    use ukma_contracts::{Consistency, RequestContext};

    let concrete = Arc::new(storage_ports::testing::InMemoryOutbox::new());
    let service = MemoryService::new().with_outbox(concrete.clone(), scope());
    let ctx = RequestContext {
        request_id: "req-obx-1".into(),
        trace_id: "trace-obx".into(),
        scope: scope(),
        principal_id: "principal-dev".into(),
        scopes: vec!["memory:write".into(), "memory:read".into()],
        deadline_at: None,
        consistency: Consistency::Eventual,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: Some("idem-obx-1".into()),
        expected_etag: None,
        delegation_token: None,
    };
    // RM-B1: the domain's replay ledger is ONE map keyed by the (already
    // scope-qualified) idempotency key, so each operation carries its own
    // key — reusing one key across two operations is an
    // IDEMPOTENCY_CONFLICT by contract, not an accident of the ledger shape.
    let mut block_ctx = ctx.clone();
    block_ctx.idempotency_key = Some("idem-obx-2".into());

    // store_episode
    let episode = service
        .store_episode(
            &ctx,
            &StoreEpisode {
                input: EpisodeInput {
                    session_id: "s-obx".into(),
                    agent_id: "a-obx".into(),
                    agent_depth: 0,
                    episode_type: EpisodeType::ConversationTurn,
                    summary: "the outbox carries the event, not the text".into(),
                    full_text_ref: None,
                    key_facts: Vec::new(),
                    outcome: EpisodeOutcome::Success,
                    source_refs: Vec::new(),
                    importance_score: 0.5,
                    language: "en".into(),
                    evidence: Vec::new(),
                },
            },
        )
        .expect("the episode is stored");
    assert_eq!(episode.events, vec!["memory.episode.committed".to_string()]);

    // put_working_block
    let block = service
        .put_working_block(
            &block_ctx,
            &PutWorkingBlock {
                input: WorkingBlockInput {
                    session_id: "s-obx".into(),
                    agent_id: "a-obx".into(),
                    block_type: BlockKind::ActiveContext,
                    content: "a working block".into(),
                    language: "en".into(),
                    priority: 0.5,
                    protected: false,
                    expires_after_turns: None,
                },
                automatic: false,
            },
        )
        .expect("the block is written");

    // remove_working_block
    service
        .remove_working_block(
            &ctx,
            &RemoveWorkingBlock {
                block: block.clone(),
                expected_etag: block.revision.clone(),
            },
        )
        .expect("the block is removed");

    let pending = concrete
        .pending(&scope(), "consumer-obx", 32)
        .expect("the pending events");
    let types: Vec<&str> = pending
        .iter()
        .map(|event| event.event_type.as_str())
        .collect();
    assert!(types.contains(&"memory.episode.committed"), "{types:?}");
    assert!(types.contains(&"memory.working.updated"), "{types:?}");
    assert!(types.contains(&"memory.working.removed"), "{types:?}");
    // Closed payload (ADR-069): the stored text never travels on the event.
    for event in &pending {
        let payload = event.payload.to_string();
        assert!(!payload.contains("a working block"), "{payload}");
        assert!(
            !payload.contains("the outbox carries the event"),
            "{payload}"
        );
    }
    assert!(service.event_delivery_failures().is_empty());
}

/// Documented behavior: in-memory mode (no outbox) is an honest no-op,
/// not a failure.
#[test]
fn without_an_outbox_the_emit_is_an_honest_noop() {
    let service = MemoryService::new();
    service
        .emit_pack_completed(&pack())
        .expect("no outbox is a no-op");
    assert!(service.event_delivery_failures().is_empty());
}

/// Failure path (INV-06: never silently degrade): a failed enqueue is
/// returned to the caller (the registered `CAPABILITY_UNAVAILABLE` code —
/// wire-neutral) and stays in the audit trail.
#[test]
fn a_failed_enqueue_is_returned_and_recorded() {
    let service = MemoryService::new().with_outbox(Arc::new(RejectingOutbox), scope());
    let error = service
        .emit_pack_completed(&pack())
        .expect_err("the enqueue failure propagates to the caller");
    assert_eq!(
        error.code(),
        "CAPABILITY_UNAVAILABLE",
        "the failure reuses the registered code; no new wire code"
    );
    assert!(matches!(error, MemoryError::CapabilityUnavailable { .. }));

    let failures = service.event_delivery_failures();
    assert_eq!(failures.len(), 1, "the failure is auditable");
    let failure = &failures[0];
    assert_eq!(failure.event_type, "system.pack.completed");
    assert_eq!(failure.aggregate_ref, "pack-9");
    assert_eq!(failure.revision, 3);
    assert!(!failure.detail.is_empty(), "the outbox error is recorded");
}

/// The audit trail accumulates: a second failure is recorded alongside the
/// first, so a maintenance pass sees the whole history.
#[test]
fn the_failure_trail_accumulates_across_events() {
    let service = MemoryService::new().with_outbox(Arc::new(RejectingOutbox), scope());
    service
        .emit_pack_completed(&pack())
        .expect_err("first failure");
    service
        .emit_pack_completed(&pack())
        .expect_err("second failure");
    assert_eq!(
        service.event_delivery_failures().len(),
        2,
        "both failures are auditable"
    );
}

/// A mutation with a failing outbox completes: the event is recorded in the
/// audit trail, the mutation stands, and no failure mode is added to the
/// operation (wire behavior unchanged).
#[test]
fn a_mutation_succeeds_and_the_failure_stays_in_the_trail() {
    use memory_domain::domain::{LiveRegister, LiveTransport};
    use ukma_contracts::{Consistency, RequestContext};

    let scope = scope();
    let ctx = RequestContext {
        request_id: "req-mut".into(),
        trace_id: "trace-mut".into(),
        scope: scope.clone(),
        principal_id: "principal".into(),
        scopes: vec!["live:invoke".to_string()],
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    };
    let service = MemoryService::new().with_outbox(Arc::new(RejectingOutbox), scope);
    service.seed_live_server("127.0.0.1:1", vec![("ping".into(), "a probe".into(), true)]);
    let request = LiveRegister {
        node_id: "node-9".into(),
        transport: LiveTransport::Stdio,
        endpoint: "127.0.0.1:1".into(),
        args: Vec::new(),
    };
    let view = service
        .live_register(&ctx, &request)
        .expect("the mutation succeeds even though the event delivery failed");
    assert_eq!(view.node_id, "node-9", "the mutation applied");
    assert_eq!(
        service.event_delivery_failures().len(),
        1,
        "the failed event delivery is auditable"
    );
}
