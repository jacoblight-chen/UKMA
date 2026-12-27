//! W-2.6 memory_diff audit (U3, ADR-INT-003 / §4.13): `memory.diff` is a
//! read-only projection (registry `events: []`); the *audit* of the applied
//! diff is a single source — the durable outbox (`memory.extraction.reviewed`).
//! There is no domain-private audit structure: what was applied is read back
//! from the outbox, never from a second in-domain ledger.
//!
//! The golden pins the canonical `ExtractionDiff` wire shape (the UKMA
//! equivalent of `memory_diff.json`): `operations` maps to
//! `ExtractionDiff.entries` with `change ∈ {create, update, noop, decided}`
//! (adds / updates / skipped-noop), and the audit event payload is the closed
//! `{accepted, rejected}` count set.

use std::sync::Arc;

use memory_domain::domain::{
    ExtractionDiffRequest, ExtractionProposal, ExtractionReviewDecision, ReviewExtraction,
    StoreExtraction,
};
use memory_domain::service::MemoryService;
use serde_json::json;
use storage_ports::ports::OutboxPort;
use storage_ports::testing::InMemoryOutbox;
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

const TENANT: &str = "tenant-x";
const PROJECT: &str = "project-x";
const AGENT: &str = "agent-x";

fn scope() -> ScopeRef {
    ScopeRef {
        tenant_id: TENANT.into(),
        project_id: PROJECT.into(),
        repo_id: None,
        workspace_id: None,
        agent_id: Some(AGENT.into()),
        session_id: Some("session-x".into()),
    }
}

fn context() -> RequestContext {
    RequestContext {
        request_id: "req-x".into(),
        trace_id: "trace-x".into(),
        scope: scope(),
        principal_id: "tester".into(),
        scopes: vec!["memory:read".into(), "memory:write".into()],
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    }
}

fn proposal(key: &str, content: &str) -> ExtractionProposal {
    ExtractionProposal {
        kind: "semantic".into(),
        key: key.into(),
        payload: match json!({ "content": content }) {
            serde_json::Value::Object(map) => map,
            _ => unreachable!("object literal"),
        },
        confidence: 0.9,
        translation: None,
    }
}

fn store(service: &MemoryService, proposals: Vec<ExtractionProposal>) -> String {
    service
        .store_extraction(
            &context(),
            &StoreExtraction {
                source: "session".into(),
                session_id: Some("session-x".into()),
                proposals,
            },
        )
        .expect("extraction recorded")
        .extraction_id
}

/// The `memory.diff` response serialises to exactly the canonical wire shape:
/// top-level `{extraction_id, state, entries[]}` and each entry
/// `{proposal_id, kind, key, change, before_etag, after_digest}` — no extra
/// fields, nothing missing.
#[test]
fn memory_diff_golden_shape() {
    let service = MemoryService::new();
    let extraction = store(&service, vec![proposal("sky", "the sky is blue")]);
    let diff = service
        .extraction_diff(
            &context(),
            &ExtractionDiffRequest {
                extraction_id: extraction,
            },
        )
        .expect("diff");
    let value = serde_json::to_value(&diff).expect("serialise");
    // Top-level: exactly the three canonical keys.
    assert_eq!(
        value
            .as_object()
            .expect("object")
            .keys()
            .collect::<Vec<_>>(),
        vec!["entries", "extraction_id", "state"],
        "top-level shape drifted"
    );
    let entries = value["entries"].as_array().expect("entries array");
    assert_eq!(entries.len(), 1);
    let entry = entries[0].as_object().expect("entry object");
    let keys: Vec<&String> = entry.keys().collect();
    let mut expected = vec![
        "after_digest",
        "before_etag",
        "change",
        "key",
        "kind",
        "proposal_id",
    ];
    expected.sort();
    let mut got: Vec<&String> = keys;
    got.sort();
    assert_eq!(got, expected, "entry shape drifted");
    // `change` is the closed operation set (adds / updates / skipped-noop).
    let change = entry["change"].as_str().expect("change str");
    assert!(
        matches!(change, "create" | "update" | "noop" | "decided"),
        "change {change} outside the closed set"
    );
}

/// U3: the audit of the applied diff is queryable on the outbox (the single
/// audit source) and carries the closed `{accepted, rejected}` payload — never
/// the promoted content.
#[test]
fn applied_diff_audit_is_queryable_on_the_outbox() {
    let outbox = Arc::new(InMemoryOutbox::new());
    let service = MemoryService::new().with_outbox(outbox.clone(), scope());
    let extraction = store(&service, vec![proposal("sky", "the sky is blue")]);
    service
        .review_extraction(
            &context(),
            &ReviewExtraction {
                extraction_id: extraction.clone(),
                decisions: vec![ExtractionReviewDecision {
                    proposal_id: format!("{extraction}:0"),
                    accept: true,
                    reason: None,
                }],
            },
        )
        .expect("review");
    let events = outbox
        .pending(&scope(), "audit-consumer", 100)
        .expect("pending");
    let reviewed = events
        .iter()
        .find(|e| e.event_type == "memory.extraction.reviewed")
        .expect("the review audit event is on the outbox");
    assert_eq!(reviewed.aggregate_ref, extraction);
    // Closed payload: counts only.
    assert_eq!(
        reviewed.payload,
        json!({ "accepted": 1, "rejected": 0 }),
        "the audit payload is the closed count set"
    );
}

/// `memory.diff` is a read-only projection (registry `events: []`): reading the
/// diff enqueues nothing — the audit trail comes only from the applied
/// (reviewed) diff, never from the read itself.
#[test]
fn reading_the_diff_enqueues_nothing() {
    let outbox = Arc::new(InMemoryOutbox::new());
    let service = MemoryService::new().with_outbox(outbox.clone(), scope());
    let extraction = store(&service, vec![proposal("sky", "the sky is blue")]);
    // `store` enqueues `memory.extraction.proposed`; the diff read itself must
    // add nothing on top of it (read_only, `events: []`).
    let after_store = outbox.len(&scope());
    service
        .extraction_diff(
            &context(),
            &ExtractionDiffRequest {
                extraction_id: extraction.clone(),
            },
        )
        .expect("diff");
    assert_eq!(
        outbox.len(&scope()),
        after_store,
        "a diff read must not enqueue a new event"
    );
    // A second read (still prospective) enqueues nothing either.
    service
        .extraction_diff(
            &context(),
            &ExtractionDiffRequest {
                extraction_id: extraction.clone(),
            },
        )
        .expect("diff");
    assert_eq!(
        outbox.len(&scope()),
        after_store,
        "repeated diff reads enqueue nothing"
    );
}
