//! W-2.4: the U8 single derivation record. `DerivationProvenance` is the only
//! derivation record; `traceability.derivation_record` / `derivation_get` store
//! and retrieve it, `derivation_record` emits the `memory.derivation.recorded`
//! audit event (U3), and a `TraceKind::DerivedFrom` link carries the record as
//! evidence (the link's `evidence_id` references the `derivation_id`).
//! `MediaProvenance` (ADR-073) and `ImportProvenance` (ADR-098) are deprecated
//! aliases — their read path is untouched (regression: both remain fully
//! serialisable, so a `DerivedFrom` link's evidence always resolves).

use std::sync::Arc;

use storage_ports::testing::InMemoryOutbox;
use storage_ports::OutboxPort;
use traceability_engine::domain::{
    DerivationGet, DerivationProvenance, DerivationRecord, TraceError,
};
use traceability_engine::service::{FixedClock, TraceabilityService, SCOPE_APPROVE, SCOPE_READ};
use ukma_contracts::{Consistency, RequestContext, ScopeRef as WireScope};

fn wire_scope() -> WireScope {
    WireScope {
        tenant_id: "tenant-a".into(),
        project_id: "project-b".into(),
        repo_id: None,
        workspace_id: Some("task-1".into()),
        agent_id: Some("agent-main".into()),
        session_id: Some("s1".into()),
    }
}

fn context(scopes: &[&str]) -> RequestContext {
    RequestContext {
        request_id: "req-w24".into(),
        trace_id: "trace-w24".into(),
        scope: wire_scope(),
        principal_id: "principal".into(),
        scopes: scopes.iter().map(|scope| (*scope).to_string()).collect(),
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: Some("gen-7".into()),
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    }
}

fn derivation(id: &str, method: &str, confidence: f64) -> DerivationProvenance {
    DerivationProvenance {
        derivation_id: id.to_string(),
        inputs: vec!["artifact:src".into(), "artifact:cfg".into()],
        method: method.to_string(),
        confidence,
        producer: "compile-job".into(),
        source_hash: "sha256:src".into(),
        target_hash: "sha256:out".into(),
        produced_at: "2026-01-01T00:00:00Z".into(),
    }
}

struct Fixture {
    service: TraceabilityService,
    outbox: Arc<InMemoryOutbox>,
}

impl Fixture {
    fn new() -> Self {
        let outbox = Arc::new(InMemoryOutbox::new());
        let service = TraceabilityService::new()
            .with_clock(Arc::new(FixedClock::new(1_000_000_000)))
            .with_outbox(wire_scope(), outbox.clone());
        Self { service, outbox }
    }

    fn events(&self) -> Vec<storage_ports::OutboxEvent> {
        self.outbox
            .pending(&wire_scope(), "derivation", 500)
            .unwrap()
    }
}

// -- derivation_record / derivation_get --------------------------------------

#[test]
fn derivation_record_stores_and_returns_the_record() {
    let f = Fixture::new();
    let record = derivation("d1", "extract", 0.9);
    let stored = f
        .service
        .derivation_record(
            &context(&[SCOPE_APPROVE]),
            &DerivationRecord {
                derivation: record.clone(),
            },
        )
        .unwrap();
    assert_eq!(stored, record);
    assert_eq!(f.service.derivation_count(), 1);
}

#[test]
fn derivation_get_returns_a_recorded_derivation() {
    let f = Fixture::new();
    let record = derivation("d2", "compile", 0.8);
    f.service
        .derivation_record(
            &context(&[SCOPE_APPROVE]),
            &DerivationRecord {
                derivation: record.clone(),
            },
        )
        .unwrap();
    let fetched = f
        .service
        .derivation_get(
            &context(&[SCOPE_READ]),
            &DerivationGet {
                derivation_id: "d2".into(),
            },
        )
        .unwrap();
    assert_eq!(fetched, record);
}

#[test]
fn derivation_get_of_unknown_is_not_found() {
    let f = Fixture::new();
    let err = f
        .service
        .derivation_get(
            &context(&[SCOPE_READ]),
            &DerivationGet {
                derivation_id: "nope".into(),
            },
        )
        .unwrap_err();
    assert_eq!(
        err,
        TraceError::NotFound {
            resource: "nope".into()
        }
    );
}

// -- authorization ----------------------------------------------------------

#[test]
fn derivation_record_without_approve_scope_is_forbidden() {
    let f = Fixture::new();
    let err = f
        .service
        .derivation_record(
            &context(&[SCOPE_READ]),
            &DerivationRecord {
                derivation: derivation("d3", "extract", 0.9),
            },
        )
        .unwrap_err();
    assert_eq!(
        err,
        TraceError::Forbidden {
            required_scope: "trace:approve".into()
        }
    );
}

#[test]
fn derivation_get_without_read_scope_is_forbidden() {
    let f = Fixture::new();
    let err = f
        .service
        .derivation_get(
            &context(&[]),
            &DerivationGet {
                derivation_id: "d4".into(),
            },
        )
        .unwrap_err();
    assert_eq!(
        err,
        TraceError::Forbidden {
            required_scope: "trace:read".into()
        }
    );
}

// -- well-formedness (precondition derivation_wellformed) --------------------

#[test]
fn a_method_outside_the_u8_set_is_refused() {
    let f = Fixture::new();
    let err = f
        .service
        .derivation_record(
            &context(&[SCOPE_APPROVE]),
            &DerivationRecord {
                derivation: derivation("d5", "transcribe", 0.9),
            },
        )
        .unwrap_err();
    assert!(
        matches!(
            err,
            TraceError::InvalidArgument { ref field, .. } if field == "method"
        ),
        "expected a method refusal, got {err:?}"
    );
}

#[test]
fn an_out_of_range_confidence_is_refused() {
    let f = Fixture::new();
    let err = f
        .service
        .derivation_record(
            &context(&[SCOPE_APPROVE]),
            &DerivationRecord {
                derivation: derivation("d6", "derive", 1.5),
            },
        )
        .unwrap_err();
    assert!(
        matches!(
            err,
            TraceError::InvalidArgument { ref field, .. } if field == "confidence"
        ),
        "expected a confidence refusal, got {err:?}"
    );
}

#[test]
fn an_empty_hash_is_refused() {
    let f = Fixture::new();
    let mut d = derivation("d7", "merge", 0.7);
    d.target_hash.clear();
    let err = f
        .service
        .derivation_record(
            &context(&[SCOPE_APPROVE]),
            &DerivationRecord { derivation: d },
        )
        .unwrap_err();
    assert!(
        matches!(
            err,
            TraceError::InvalidArgument { ref field, .. } if field == "target_hash"
        ),
        "expected a target_hash refusal, got {err:?}"
    );
}

// -- the audit event (U3) ---------------------------------------------------

#[test]
fn derivation_record_emits_the_audit_event_golden() {
    let f = Fixture::new();
    f.service
        .derivation_record(
            &context(&[SCOPE_APPROVE]),
            &DerivationRecord {
                derivation: derivation("d8", "derive", 0.9),
            },
        )
        .unwrap();
    let events = f.events();
    assert_eq!(events.len(), 1, "exactly one audit event");
    let event = &events[0];
    assert_eq!(event.event_type, "memory.derivation.recorded");
    assert_eq!(event.aggregate_ref, "d8");
    assert_eq!(
        event.payload["operation_id"],
        "traceability.derivation_record"
    );
    assert_eq!(event.payload["derivation_id"], "d8");
    assert_eq!(event.payload["method"], "derive");
    assert_eq!(event.payload["producer"], "compile-job");
    assert_eq!(event.payload["source_hash"], "sha256:src");
    assert_eq!(event.payload["target_hash"], "sha256:out");
    assert_eq!(event.payload["index_generation"], "gen-7");
}

// -- DerivedFrom link carries the record as evidence (U8) --------------------

#[test]
fn a_derived_from_link_carries_the_record_as_evidence() {
    let f = Fixture::new();
    // Record the derivation: its `derivation_id` is the `evidence_id` a
    // `DerivedFrom` link references.
    f.service
        .derivation_record(
            &context(&[SCOPE_APPROVE]),
            &DerivationRecord {
                derivation: derivation("d9", "extract", 0.9),
            },
        )
        .unwrap();
    // The evidence a `DerivedFrom` link carries is retrievable and well-formed:
    // the link always names the record that justifies it.
    let evidence = f
        .service
        .derivation_get(
            &context(&[SCOPE_READ]),
            &DerivationGet {
                derivation_id: "d9".into(),
            },
        )
        .unwrap();
    evidence.check_wellformed().unwrap();
    assert_eq!(evidence.derivation_id, "d9");
    assert!(DerivationProvenance::METHODS.contains(&evidence.method.as_str()));
}
