//! RM-E1: operations whose registered event had no publish point.
//!
//! E1a were the four that named their event in `ChangeReceipt.events` while
//! publishing nothing; E1b are the twelve memory events the operation
//! registry declares (`events:` on the operation) that nobody published. A
//! subscriber (projection, audit, SSE) saw neither.
//!
//! - positive: each operation now enqueues its registered event on the durable
//!   outbox, with the event type the receipt names;
//! - negative: the payload is closed (§40.6) — the user's text never travels
//!   on the event;
//! - failure: a refused enqueue is recorded in the audit trail and never
//!   aborts the mutation that already succeeded (INV-06, the pinned behaviour
//!   of every operational `record_event` caller, `tests/outbox_failure.rs`).

use std::sync::Arc;

use memory_domain::domain::{
    AgentScopeGrant, BeginReconsolidation, BlockKind, CommitReconsolidation, Consolidate,
    EpisodeInput, EpisodeOutcome, EpisodeType, EvaluateEviction, Evidence, FactDecision, FoldInput,
    FoldMemory, ForgetMemory, MemoryKind, MemoryPatch, OpenAgentScope, PageIn, PageOut,
    ProcedureDecision, ProposeFact, PutWorkingBlock, RecordProcedureOutcome, Ref,
    RegisterProcedure, RegisterSkill, ReviewProcedure, SemanticFactInput, StoreEpisode,
    UpdateMemory, VerifyFact, WorkingBlockInput,
};
use memory_domain::service::MemoryService;
use storage_ports::testing::InMemoryOutbox;
use storage_ports::OutboxPort;
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

const SCOPES: &[&str] = &[
    "memory:read",
    "memory:write",
    "memory:review",
    "memory:procedure_write",
    "memory:procedure_review",
    "memory:consolidate",
    "memory:fold",
    "memory:forget",
    "memory:delegate",
    "memory:manage",
];

fn scope() -> ScopeRef {
    ScopeRef {
        tenant_id: "tenant-e1".into(),
        project_id: "project-e1".into(),
        repo_id: None,
        workspace_id: Some("task-1".into()),
        agent_id: Some("agent-e1".into()),
        session_id: Some("session-e1".into()),
    }
}

fn context() -> RequestContext {
    RequestContext {
        request_id: "req-e1".into(),
        trace_id: "trace-e1".into(),
        scope: scope(),
        principal_id: "tester".into(),
        scopes: SCOPES.iter().map(|scope| (*scope).to_string()).collect(),
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    }
}

fn evidence(id: &str) -> Evidence {
    Evidence {
        evidence_id: id.to_string(),
        source_ref: format!("artifact:sha256:{id}"),
        confidence: 0.9,
        source_group: "doc-1".to_string(),
    }
}

fn service(outbox: Arc<InMemoryOutbox>) -> MemoryService {
    MemoryService::new().with_outbox(outbox, scope())
}

fn store_episode(service: &MemoryService, ctx: &RequestContext, summary: &str) -> Ref {
    let receipt = service
        .store_episode(
            ctx,
            &StoreEpisode {
                input: EpisodeInput {
                    session_id: "session-e1".into(),
                    agent_id: "agent-e1".into(),
                    agent_depth: 0,
                    episode_type: EpisodeType::ConversationTurn,
                    summary: summary.into(),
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
        .expect("episode stored");
    Ref::new(
        receipt.resource_id,
        MemoryKind::Episodic,
        receipt.etag.clone(),
    )
}

/// The event types currently pending on the outbox.
fn published(outbox: &InMemoryOutbox) -> Vec<String> {
    outbox
        .pending(&scope(), "consumer-e1", 64)
        .expect("the pending events")
        .into_iter()
        .map(|event| event.event_type)
        .collect()
}

/// The payload of the pending event of `event_type`.
fn payload_of(outbox: &InMemoryOutbox, event_type: &str) -> serde_json::Value {
    outbox
        .pending(&scope(), "consumer-e1", 64)
        .expect("the pending events")
        .into_iter()
        .find(|event| event.event_type == event_type)
        .unwrap_or_else(|| panic!("`{event_type}` was never enqueued"))
        .payload
}

/// Positive + negative: `memory.update_revision` publishes
/// `memory.revision.committed`, and the revised summary never travels on it.
#[test]
fn an_update_publishes_the_revision_event_without_the_text() {
    let outbox = Arc::new(InMemoryOutbox::new());
    let service = service(outbox.clone());
    let ctx = context();
    let memory = store_episode(&service, &ctx, "first summary");
    let receipt = service
        .update_revision(
            &ctx,
            &UpdateMemory {
                memory: memory.clone(),
                patch: MemoryPatch {
                    summary: Some("second secret-summary-zqx".into()),
                    ..Default::default()
                },
                expected_etag: memory.revision.clone(),
            },
        )
        .expect("updated");
    assert!(receipt.changed, "the revision is appended");
    assert_eq!(
        receipt.events,
        vec!["memory.revision.committed".to_string()]
    );
    assert!(published(&outbox).contains(&"memory.revision.committed".to_string()));
    let payload = payload_of(&outbox, "memory.revision.committed");
    assert!(
        !payload.to_string().contains("secret-summary-zqx"),
        "the payload must be closed: {payload}"
    );
}

/// Positive: `memory.commit_reconsolidation` publishes
/// `memory.reconsolidation.committed`.
#[test]
fn a_reconsolidation_commit_publishes_its_event() {
    let outbox = Arc::new(InMemoryOutbox::new());
    let service = service(outbox.clone());
    let ctx = context();
    let memory = store_episode(&service, &ctx, "alpha order shipped");
    let window = service
        .begin_reconsolidation(
            &ctx,
            &BeginReconsolidation {
                fact: memory.clone(),
                expected_etag: memory.revision.clone(),
                window_hours: None,
            },
        )
        .expect("window opened");
    let receipt = service
        .commit_reconsolidation(
            &ctx,
            &CommitReconsolidation {
                window_id: window.window_id.clone(),
                patch: MemoryPatch {
                    summary: Some("reconsolidated waterline-zqx".into()),
                    ..Default::default()
                },
                evidence: vec![evidence("e1")],
                expected_etag: memory.revision.clone(),
            },
        )
        .expect("committed");
    assert_eq!(
        receipt.events,
        vec!["memory.reconsolidation.committed".to_string()]
    );
    assert!(published(&outbox).contains(&"memory.reconsolidation.committed".to_string()));
    let payload = payload_of(&outbox, "memory.reconsolidation.committed");
    assert!(
        !payload.to_string().contains("waterline-zqx"),
        "the payload must be closed: {payload}"
    );
}

/// Positive: `memory.verify_fact` publishes `memory.fact.reviewed`.
#[test]
fn a_fact_review_publishes_its_event() {
    let outbox = Arc::new(InMemoryOutbox::new());
    let service = service(outbox.clone());
    let ctx = context();
    let fact = service
        .propose_fact(
            &ctx,
            &ProposeFact {
                input: SemanticFactInput {
                    subject: Ref::new("concept:order", MemoryKind::Semantic, "\"1\""),
                    predicate: "status".to_string(),
                    object: "handled-zqx".to_string(),
                    language: "en".to_string(),
                    evidence: vec![evidence("e0")],
                    confidence: 0.7,
                },
            },
        )
        .expect("proposed");
    let receipt = service
        .verify_fact(
            &ctx,
            &VerifyFact {
                fact: fact.clone(),
                evidence_ids: vec!["e0".into()],
                decision: FactDecision::Verify,
                expected_etag: fact.revision.clone(),
            },
        )
        .expect("reviewed");
    assert_eq!(receipt.events, vec!["memory.fact.reviewed".to_string()]);
    assert!(published(&outbox).contains(&"memory.fact.reviewed".to_string()));
    let payload = payload_of(&outbox, "memory.fact.reviewed");
    assert!(
        !payload.to_string().contains("handled-zqx"),
        "the payload must be closed: {payload}"
    );
    assert_eq!(
        payload.get("decision").and_then(|value| value.as_str()),
        Some("verify"),
        "the review's outcome travels, the claim's text does not: {payload}"
    );
}

/// Positive: `memory.record_procedure_outcome` publishes
/// `memory.procedure.outcome`.
#[test]
fn a_procedure_outcome_publishes_its_event() {
    let outbox = Arc::new(InMemoryOutbox::new());
    let service = service(outbox.clone());
    let ctx = context();
    // A procedure has to exist before an outcome can be recorded against it.
    let _ = service
        .skill_register(
            &ctx,
            &RegisterSkill {
                name: "retry-upload".into(),
                description: "Retry a failed upload".into(),
                body: "# Steps\nretry the upload\n".into(),
                body_ref: None,
                requires: vec!["memory:read".into()],
            },
        )
        .ok();
    let view = service
        .register_procedure_candidate(
            &ctx,
            &RegisterProcedure {
                draft: memory_domain::domain::ProcedureDraft {
                    name: "retry the upload".into(),
                    preconditions: vec!["the upload failed".into()],
                    steps: vec!["open the dashboard".into(), "retry".into()],
                    evidence: vec![evidence("e0")],
                    permissions: vec!["upload".into()],
                    source_episodes: vec![Ref::new("ep:1", MemoryKind::Episodic, "\"1\"")],
                    language: "en".into(),
                },
            },
        )
        .expect("candidate registered");
    // A trial is allowed while the procedure is still a candidate: the
    // consolidation gate needs them (p6_matrix, MAPI-22).
    let receipt = service
        .record_procedure_outcome(
            &ctx,
            &RecordProcedureOutcome {
                procedure: view.reference.clone(),
                success: true,
                evidence: vec![evidence("e0")],
                expected_etag: view.reference.revision.clone(),
            },
        )
        .expect("outcome recorded");
    assert_eq!(receipt.events, vec!["memory.procedure.outcome".to_string()]);
    assert!(published(&outbox).contains(&"memory.procedure.outcome".to_string()));
    let payload = payload_of(&outbox, "memory.procedure.outcome");
    assert!(
        !payload.to_string().contains("open the dashboard"),
        "the payload must be closed: {payload}"
    );
}

/// Failure path (INV-06, pinned in `tests/outbox_failure.rs`): a refused
/// enqueue is recorded in the audit trail and never aborts the mutation that
/// already succeeded — no new failure mode on the operation.
#[test]
fn a_refused_enqueue_is_recorded_and_the_mutation_stands() {
    struct RejectingOutbox;
    impl OutboxPort for RejectingOutbox {
        fn enqueue(
            &self,
            _scope: &ScopeRef,
            _event: storage_ports::OutboxEvent,
        ) -> std::result::Result<(), storage_ports::StorageError> {
            Err(storage_ports::StorageError::CapabilityUnavailable {
                capability: "outbox",
            })
        }
        fn pending(
            &self,
            _scope: &ScopeRef,
            _consumer: &str,
            _limit: usize,
        ) -> std::result::Result<Vec<storage_ports::OutboxEvent>, storage_ports::StorageError>
        {
            Ok(Vec::new())
        }
        fn ack(
            &self,
            _scope: &ScopeRef,
            _consumer: &str,
            _event_id: &str,
        ) -> std::result::Result<(), storage_ports::StorageError> {
            Ok(())
        }
        fn dead_letter(
            &self,
            _scope: &ScopeRef,
            _consumer: &str,
            _event_id: &str,
            _reason: &str,
        ) -> std::result::Result<(), storage_ports::StorageError> {
            Ok(())
        }
        fn dead_letters(
            &self,
            _scope: &ScopeRef,
            _consumer: &str,
        ) -> std::result::Result<Vec<String>, storage_ports::StorageError> {
            Ok(Vec::new())
        }
    }

    let service = MemoryService::new().with_outbox(Arc::new(RejectingOutbox), scope());
    let ctx = context();
    let memory = store_episode(&service, &ctx, "the store still works");
    let receipt = service
        .update_revision(
            &ctx,
            &UpdateMemory {
                memory: memory.clone(),
                patch: MemoryPatch {
                    summary: Some("second".into()),
                    ..Default::default()
                },
                expected_etag: memory.revision.clone(),
            },
        )
        .expect("a refused event never aborts a mutation that succeeded");
    assert!(receipt.changed);
    let failures = service.event_delivery_failures();
    let recorded: Vec<&str> = failures
        .iter()
        .map(|failure| failure.event_type.as_str())
        .collect();
    assert!(
        recorded.contains(&"memory.revision.committed"),
        "the refused enqueue is auditable: {recorded:?}"
    );
}

// ---------------------------------------------------------------------------
// RM-E1b — the twelve memory events the operation registry declares but no
// code path published.
// ---------------------------------------------------------------------------

fn a_working_block(service: &MemoryService, ctx: &RequestContext, content: &str) -> Ref {
    service
        .put_working_block(
            ctx,
            &PutWorkingBlock {
                input: WorkingBlockInput {
                    session_id: "session-e1".into(),
                    agent_id: "agent-e1".into(),
                    block_type: BlockKind::ActiveContext,
                    content: content.into(),
                    language: "en".into(),
                    priority: 0.5,
                    protected: false,
                    expires_after_turns: None,
                },
                automatic: false,
            },
        )
        .expect("working block written")
}

/// `memory.fold` publishes `memory.folded`, and the folded text stays off the
/// event.
#[test]
fn a_fold_publishes_the_folded_event() {
    let outbox = Arc::new(InMemoryOutbox::new());
    let service = service(outbox.clone());
    let ctx = context();
    let memory = store_episode(&service, &ctx, "the foldable secret-text-zqx");
    let _ = service
        .fold(
            &ctx,
            &FoldMemory {
                input: FoldInput {
                    episode_refs: vec![memory],
                    policy_id: "fold-policy".into(),
                    max_tokens: 4_000,
                    target_agent_id: "agent-e1".into(),
                },
                model_score: None,
            },
        )
        .expect("folded");
    assert!(published(&outbox).contains(&"memory.folded".to_string()));
    let payload = payload_of(&outbox, "memory.folded");
    assert!(
        !payload.to_string().contains("secret-text-zqx"),
        "the payload must be closed: {payload}"
    );
}

/// `memory.page_out` and `memory.page_in` publish `memory.paged_out` and
/// `memory.paged_in`, without the paged content.
#[test]
fn paging_out_and_in_publish_both_events() {
    let outbox = Arc::new(InMemoryOutbox::new());
    let service = service(outbox.clone());
    let ctx = context();
    let block = a_working_block(&service, &ctx, "the paged secret-block-zqx");
    let receipt = service
        .page_out(
            &ctx,
            &PageOut {
                block: block.clone(),
                policy_id: "paging-v1".into(),
            },
        )
        .expect("paged out");
    let page = receipt.page_ref.expect("a page reference");
    let _ = service
        .page_in(
            &ctx,
            &PageIn {
                page_ref: page,
                expected_hash: receipt.integrity_hash.clone(),
            },
        )
        .expect("paged in");
    let events = published(&outbox);
    assert!(
        events.contains(&"memory.paged_out".to_string()),
        "{events:?}"
    );
    assert!(
        events.contains(&"memory.paged_in".to_string()),
        "{events:?}"
    );
    for event in ["memory.paged_out", "memory.paged_in"] {
        let payload = payload_of(&outbox, event);
        assert!(
            !payload.to_string().contains("secret-block-zqx"),
            "{event} payload must be closed: {payload}"
        );
    }
}

/// `memory.begin_reconsolidation` publishes `memory.reconsolidation.opened`.
#[test]
fn a_reconsolidation_window_opens_and_publishes() {
    let outbox = Arc::new(InMemoryOutbox::new());
    let service = service(outbox.clone());
    let ctx = context();
    let memory = store_episode(&service, &ctx, "alpha order shipped");
    let _ = service
        .begin_reconsolidation(
            &ctx,
            &BeginReconsolidation {
                fact: memory.clone(),
                expected_etag: memory.revision.clone(),
                window_hours: None,
            },
        )
        .expect("window opened");
    assert!(published(&outbox).contains(&"memory.reconsolidation.opened".to_string()));
}

/// `memory.forget` publishes `memory.deleted` — the tombstone is observable on
/// the event without the record's content.
#[test]
fn a_forget_publishes_the_deleted_event() {
    let outbox = Arc::new(InMemoryOutbox::new());
    let service = service(outbox.clone());
    let ctx = context();
    let memory = store_episode(&service, &ctx, "the forgotten secret-text-zqx");
    let _ = service
        .forget(
            &ctx,
            &ForgetMemory {
                memory: memory.clone(),
                reason: "the user asked secret-reason-zqx".into(),
                expected_etag: memory.revision.clone(),
            },
        )
        .expect("forgotten");
    assert!(published(&outbox).contains(&"memory.deleted".to_string()));
    let payload = payload_of(&outbox, "memory.deleted");
    assert!(
        !payload.to_string().contains("secret-text-zqx")
            && !payload.to_string().contains("secret-reason-zqx"),
        "the payload must be closed: {payload}"
    );
}

/// `memory.evaluate_eviction` publishes `memory.eviction.planned`.
#[test]
fn an_eviction_plan_publishes() {
    let outbox = Arc::new(InMemoryOutbox::new());
    let service = service(outbox.clone());
    let ctx = context();
    let _ = a_working_block(&service, &ctx, "an evictable block");
    let _ = service
        .evaluate_eviction(
            &ctx,
            &EvaluateEviction {
                agent_id: "agent-e1".into(),
                session_id: "session-e1".into(),
                policy_id: "deterministic-v1".into(),
                dry_run: true,
                required_tokens: 1,
            },
        )
        .expect("plan produced");
    assert!(published(&outbox).contains(&"memory.eviction.planned".to_string()));
}

/// `memory.propose_fact` publishes `memory.fact.proposed`.
#[test]
fn a_proposed_fact_publishes() {
    let outbox = Arc::new(InMemoryOutbox::new());
    let service = service(outbox.clone());
    let ctx = context();
    let _ = service
        .propose_fact(
            &ctx,
            &ProposeFact {
                input: SemanticFactInput {
                    subject: Ref::new("concept:order", MemoryKind::Semantic, "\"1\""),
                    predicate: "status".to_string(),
                    object: "pending-zqx".to_string(),
                    language: "en".to_string(),
                    evidence: vec![evidence("e0")],
                    confidence: 0.7,
                },
            },
        )
        .expect("proposed");
    assert!(published(&outbox).contains(&"memory.fact.proposed".to_string()));
    let payload = payload_of(&outbox, "memory.fact.proposed");
    assert!(
        !payload.to_string().contains("pending-zqx"),
        "the payload must be closed: {payload}"
    );
}

/// `memory.consolidate` publishes `memory.consolidation.accepted`.
#[test]
fn a_consolidation_job_publishes_the_accepted_event() {
    let outbox = Arc::new(InMemoryOutbox::new());
    let service = service(outbox.clone());
    let ctx = context();
    let memory = store_episode(&service, &ctx, "an episode to consolidate");
    let _ = service
        .consolidate(
            &ctx,
            &Consolidate {
                episode_refs: vec![memory],
                policy_id: "consolidation-v1".into(),
                asynchronous: true,
            },
        )
        .expect("job accepted");
    assert!(published(&outbox).contains(&"memory.consolidation.accepted".to_string()));
}

/// `memory.register_procedure_candidate` publishes `memory.procedure.candidate`
/// and `memory.review_procedure` publishes `memory.procedure.reviewed`.
#[test]
fn procedure_registration_and_review_publish_their_events() {
    let outbox = Arc::new(InMemoryOutbox::new());
    let service = service(outbox.clone());
    let ctx = context();
    let view = service
        .register_procedure_candidate(
            &ctx,
            &RegisterProcedure {
                draft: memory_domain::domain::ProcedureDraft {
                    name: "retry the upload".into(),
                    preconditions: vec!["the upload failed".into()],
                    steps: vec!["open the dashboard".into(), "retry".into()],
                    evidence: vec![evidence("e0")],
                    permissions: vec!["upload".into()],
                    source_episodes: vec![Ref::new("ep:1", MemoryKind::Episodic, "\"1\"")],
                    language: "en".into(),
                },
            },
        )
        .expect("candidate registered");
    assert!(published(&outbox).contains(&"memory.procedure.candidate".to_string()));

    // A review that does not need the consolidation gate (Disable), so the
    // event can be observed without three trials first.
    let _ = service
        .review_procedure(
            &ctx,
            &ReviewProcedure {
                procedure: view.reference.clone(),
                decision: ProcedureDecision::Disable,
                evidence_ids: vec!["e0".into()],
                expected_etag: view.reference.revision.clone(),
            },
        )
        .expect("reviewed");
    assert!(published(&outbox).contains(&"memory.procedure.reviewed".to_string()));
    for event in ["memory.procedure.candidate", "memory.procedure.reviewed"] {
        let payload = payload_of(&outbox, event);
        assert!(
            !payload.to_string().contains("open the dashboard"),
            "{event} payload must be closed: {payload}"
        );
    }
}

/// `memory.open_agent_scope` and `memory.close_agent_scope` publish
/// `memory.scope.opened` and `memory.scope.closed`.
#[test]
fn opening_and_closing_a_scope_publishes_both_events() {
    let outbox = Arc::new(InMemoryOutbox::new());
    let service = service(outbox.clone());
    let ctx = context();
    let view = service
        .open_agent_scope(
            &ctx,
            &OpenAgentScope {
                grant: AgentScopeGrant {
                    parent_agent_id: "agent-e1".into(),
                    child_agent_id: "agent-child".into(),
                    session_id: "session-e1".into(),
                    task_id: "task-1".into(),
                    depth: 1,
                    allowed_scopes: vec!["memory:read".to_string()],
                    allowed_tools: Vec::new(),
                    expires_at: "2035-01-01T00:00:00Z".into(),
                    max_context_tokens: 4_096,
                },
            },
        )
        .expect("scope opened");
    assert!(published(&outbox).contains(&"memory.scope.opened".to_string()));

    let _ = service
        .close_agent_scope(
            &ctx,
            &memory_domain::domain::CloseAgentScope {
                scope_id: view.scope_id.clone(),
                reason: "the task finished".into(),
                fold_on_close: false,
            },
        )
        .expect("scope closed");
    assert!(published(&outbox).contains(&"memory.scope.closed".to_string()));
}
