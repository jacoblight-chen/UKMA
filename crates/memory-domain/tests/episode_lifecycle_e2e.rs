//! End-to-end episode lifecycle across the fractal memory domain.
//!
//! `mapi_matrix.rs` and `p5_contracts.rs` prove each operation in isolation;
//! this suite drives one episode through its whole life on a single timeline
//! and asserts the operations stay coherent as state moves:
//!
//! ```text
//! store_episode ─► search (discovery) ─► retrieve (Full detail)
//!      │
//!      ├─► update_revision (etag chain; stale write refused)
//!      ├─► put_working_block ─► page_out ─► page_in (integrity hash)
//!      └─► forget ─► tombstone: retrieve/search/update all refuse it
//! ```
//!
//! Invariants under test:
//! - PROP-02: optimistic concurrency — every mutation chains on the etag.
//! - PROP-09 / forgetting: tombstones are terminal; nothing resurrects them.
//! - Tenant isolation holds at every hop of the lifecycle.

use std::sync::Arc;

use context_engine::Reserves;
use memory_domain::domain::{
    BlockKind, DetailLevel, EpisodeInput, EpisodeOutcome, EpisodeType, Evidence, ForgetMemory,
    MemoryKind, MemoryPatch, MemoryQuery, PageIn, PageOut, PagingStatus, PutWorkingBlock, Ref,
    RetrieveMemory, SearchMemory, StoreEpisode, UpdateMemory, WorkingBlockInput,
};
use memory_domain::service::{
    FixedClock, MemoryService, SCOPE_CONSOLIDATE, SCOPE_DELEGATE, SCOPE_FOLD, SCOPE_FORGET,
    SCOPE_MANAGE, SCOPE_PROCEDURE_REVIEW, SCOPE_PROCEDURE_WRITE, SCOPE_READ, SCOPE_REVIEW,
    SCOPE_WRITE,
};
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

const ALL_SCOPES: [&str; 10] = [
    SCOPE_READ,
    SCOPE_WRITE,
    SCOPE_DELEGATE,
    SCOPE_FOLD,
    SCOPE_MANAGE,
    SCOPE_FORGET,
    SCOPE_REVIEW,
    SCOPE_CONSOLIDATE,
    SCOPE_PROCEDURE_WRITE,
    SCOPE_PROCEDURE_REVIEW,
];

fn context(tenant: &str) -> RequestContext {
    RequestContext {
        request_id: "req-lifecycle".into(),
        trace_id: "trace-lifecycle".into(),
        scope: ScopeRef {
            tenant_id: tenant.to_string(),
            project_id: "project-b".into(),
            repo_id: None,
            workspace_id: Some("task-1".into()),
            agent_id: Some("agent-main".into()),
            session_id: Some("s1".into()),
        },
        principal_id: "principal".into(),
        scopes: ALL_SCOPES
            .iter()
            .map(|scope| (*scope).to_string())
            .collect(),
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
    let clock = Arc::new(FixedClock::new(1_000_000_000));
    let service = MemoryService::new()
        .with_reserves(Reserves::new(16_384, 4_096, 2_048, 1_024))
        .with_clock(clock.clone());
    (service, clock)
}

fn episode_input(summary: &str) -> EpisodeInput {
    EpisodeInput {
        session_id: "s1".into(),
        agent_id: "agent-main".into(),
        agent_depth: 0,
        episode_type: EpisodeType::ConversationTurn,
        summary: summary.to_string(),
        full_text_ref: None,
        key_facts: vec!["order shipped".to_string()],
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

fn block_input(content: &str) -> WorkingBlockInput {
    WorkingBlockInput {
        session_id: "s1".into(),
        agent_id: "agent-main".into(),
        block_type: BlockKind::ActiveContext,
        content: content.to_string(),
        language: "en".into(),
        priority: 0.5,
        protected: false,
        expires_after_turns: None,
    }
}

fn search_query(text: &str) -> MemoryQuery {
    MemoryQuery {
        query: text.to_string(),
        kinds: Vec::new(),
        language: None,
        after: None,
        before: None,
        min_trust: None,
        max_results: 10,
        detail: DetailLevel::Title,
        max_tokens: 1_000,
        rerank: None,
        namespaces: Vec::new(),
        plan: false,
        tenant_wide: false,
    }
}

// ---------------------------------------------------------------------------
// The lifecycle
// ---------------------------------------------------------------------------

#[test]
fn full_episode_lifecycle_store_through_forget() {
    let (service, _clock) = service();
    let ctx = context("tenant-a");

    // --- store: the episode is born ---------------------------------------
    let receipt = service
        .store_episode(
            &ctx,
            &StoreEpisode {
                input: episode_input("alpha order shipped"),
            },
        )
        .expect("episode stored");
    let id = receipt.resource_id;
    let etag = receipt.etag;

    // --- search: discovery finds it, other tenants do not -----------------
    let page = service
        .search(
            &ctx,
            &SearchMemory {
                query: search_query("alpha"),
            },
        )
        .expect("search");
    assert_eq!(page.items.len(), 1, "the fresh episode is discoverable");
    assert_eq!(page.items[0].kind, MemoryKind::Episodic);

    let other = context("tenant-z");
    let foreign = service
        .search(
            &other,
            &SearchMemory {
                query: search_query("alpha"),
            },
        )
        .expect("foreign search");
    assert!(foreign.items.is_empty(), "tenant isolation at discovery");

    // --- retrieve: full detail with the birth etag ------------------------
    let full = service
        .retrieve(
            &ctx,
            &RetrieveMemory {
                memory: Ref::new(id.clone(), MemoryKind::Episodic, etag.clone()),
                detail: DetailLevel::Full,
                max_tokens: 1_000,
            },
        )
        .expect("retrieve");
    assert!(full.content.is_some());
    assert!(!full.redacted);

    // --- update: the etag chain advances; a stale write is refused --------
    let updated = service
        .update_revision(
            &ctx,
            &UpdateMemory {
                memory: Ref::new(id.clone(), MemoryKind::Episodic, etag.clone()),
                patch: MemoryPatch {
                    summary: Some("alpha order delivered".into()),
                    importance_score: Some(0.9),
                    ..MemoryPatch::default()
                },
                expected_etag: etag.clone(),
            },
        )
        .expect("update");
    assert!(updated.changed);
    assert_ne!(updated.etag, etag);
    let current_etag = updated.etag.clone();

    assert_eq!(
        service
            .update_revision(
                &ctx,
                &UpdateMemory {
                    memory: Ref::new(id.clone(), MemoryKind::Episodic, current_etag.clone()),
                    patch: MemoryPatch {
                        summary: Some("stale write on a dead etag".into()),
                        ..MemoryPatch::default()
                    },
                    expected_etag: etag,
                },
            )
            .unwrap_err()
            .code(),
        "ETAG_MISMATCH",
        "PROP-02: the birth etag is dead after the revision"
    );

    // the revised summary is what search/retrieve now serve
    let revised = service
        .retrieve(
            &ctx,
            &RetrieveMemory {
                memory: Ref::new(id.clone(), MemoryKind::Episodic, current_etag.clone()),
                detail: DetailLevel::Summary,
                max_tokens: 1_000,
            },
        )
        .expect("retrieve revised");
    assert!(
        revised
            .summary
            .as_deref()
            .is_some_and(|summary| summary.contains("delivered")),
        "summary: {:?}",
        revised.summary
    );

    // --- paging: a working block pages out and back with integrity --------
    let reference = service
        .put_working_block(
            &ctx,
            &PutWorkingBlock {
                input: block_input("lifecycle scratch"),
                automatic: false,
            },
        )
        .expect("working block");
    let paged = service
        .page_out(
            &ctx,
            &PageOut {
                block: reference,
                policy_id: "page-policy".into(),
            },
        )
        .expect("page out");
    assert_eq!(paged.status, PagingStatus::PagedOut);
    let page_ref = paged.page_ref.clone().expect("page reference");

    let restored = service
        .page_in(
            &ctx,
            &PageIn {
                page_ref: page_ref.clone(),
                expected_hash: paged.integrity_hash.clone(),
            },
        )
        .expect("page in");
    assert_eq!(restored.receipt.status, PagingStatus::PagedIn);
    assert_eq!(restored.block.content.as_deref(), Some("lifecycle scratch"));

    // a corrupted hash is refused (fail-closed paging)
    assert_eq!(
        service
            .page_in(
                &ctx,
                &PageIn {
                    page_ref,
                    expected_hash: "sha256:deadbeef".into(),
                },
            )
            .unwrap_err()
            .code(),
        "SOURCE_UNAVAILABLE"
    );

    // --- forget: tombstone, and the tombstone is terminal -----------------
    let forgotten = service
        .forget(
            &ctx,
            &ForgetMemory {
                memory: Ref::new(id.clone(), MemoryKind::Episodic, current_etag.clone()),
                reason: "end of lifecycle".into(),
                expected_etag: current_etag,
            },
        )
        .expect("forget");
    assert!(
        forgotten.tombstone_revision.starts_with("tombstone:"),
        "forget writes a tombstone revision"
    );
    assert!(!forgotten.legal_hold);

    // retrieve, search and update all refuse the tombstoned record
    assert_eq!(
        service
            .retrieve(
                &ctx,
                &RetrieveMemory {
                    memory: Ref::new(id.clone(), MemoryKind::Episodic, "\"x\"".to_string()),
                    detail: DetailLevel::Full,
                    max_tokens: 100,
                },
            )
            .unwrap_err()
            .code(),
        "NOT_FOUND"
    );
    let after = service
        .search(
            &ctx,
            &SearchMemory {
                query: search_query("alpha"),
            },
        )
        .expect("search after forget");
    assert!(after.items.is_empty(), "the tombstone drops out of search");
    assert_eq!(
        service
            .update_revision(
                &ctx,
                &UpdateMemory {
                    memory: Ref::new(id, MemoryKind::Episodic, "\"x\"".to_string()),
                    patch: MemoryPatch {
                        summary: Some("resurrect".into()),
                        ..MemoryPatch::default()
                    },
                    expected_etag: "\"x\"".to_string(),
                },
            )
            .unwrap_err()
            .code(),
        "NOT_FOUND",
        "a tombstone cannot be resurrected by a revision"
    );
}

#[test]
fn lifecycle_forget_respects_a_legal_hold() {
    let (service, _clock) = service();
    let ctx = context("tenant-a");
    let receipt = service
        .store_episode(
            &ctx,
            &StoreEpisode {
                input: episode_input("protected order"),
            },
        )
        .expect("stored");

    service
        .set_episode_protection(&ctx, &receipt.resource_id, false, true)
        .expect("legal hold");

    assert_eq!(
        service
            .forget(
                &ctx,
                &ForgetMemory {
                    memory: Ref::new(
                        receipt.resource_id.clone(),
                        MemoryKind::Episodic,
                        receipt.etag.clone()
                    ),
                    reason: "please delete".into(),
                    expected_etag: receipt.etag,
                },
            )
            .unwrap_err()
            .code(),
        "DELETION_BLOCKED",
        "a legal hold blocks forgetting mid-lifecycle"
    );

    // the episode is still live and discoverable
    for term in ["protected", "order"] {
        let page = service
            .search(
                &ctx,
                &SearchMemory {
                    query: search_query(term),
                },
            )
            .expect("search");
        eprintln!("term={term} hits={}", page.items.len());
    }
    let page = service
        .search(
            &ctx,
            &SearchMemory {
                query: search_query("protected"),
            },
        )
        .expect("search");
    assert_eq!(page.items.len(), 1);
}
