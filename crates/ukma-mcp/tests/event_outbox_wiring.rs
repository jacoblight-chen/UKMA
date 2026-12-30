//! The production event-outbox wiring (ADR-066 / ADR-084): `Services::
//! with_event_outbox` connects the composition root's durable outbox to the
//! traceability and document domains, so their registered events reach the
//! same queue the memory domain writes to and the worker drains.

use std::sync::Arc;

use storage_ports::testing::InMemoryOutbox;
use storage_ports::OutboxPort;
use traceability_engine::domain::{
    EndpointKind, Evidence, IndexFreshness, ProposeLink, Ref, TraceKind, TraceLinkInput,
};
use ukma_contracts::{Consistency, RequestContext, ScopeRef};
use ukma_mcp::Services;

fn scope() -> ScopeRef {
    ScopeRef {
        tenant_id: "tenant-w".into(),
        project_id: "project-w".into(),
        repo_id: None,
        workspace_id: None,
        agent_id: None,
        session_id: None,
    }
}

fn ctx(scopes: &[&str]) -> RequestContext {
    RequestContext {
        request_id: "req-outbox".into(),
        trace_id: "trace-outbox".into(),
        scope: scope(),
        principal_id: "principal".into(),
        scopes: scopes.iter().map(|scope| scope.to_string()).collect(),
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    }
}

/// One registered endpoint pair plus a proposed link: the smallest state
/// change that emits a registered trace event (`trace.link.proposed`).
fn propose_one_link(services: &Services) {
    let write = ctx(&["trace:read", "trace:write", "trace:admin"]);
    services
        .trace
        .register_endpoint(
            &write,
            &Ref::new("req-1", "requirement", "rev-1"),
            EndpointKind::Requirement,
            true,
            true,
            IndexFreshness::Current,
        )
        .expect("the requirement endpoint registers");
    services
        .trace
        .register_endpoint(
            &write,
            &Ref::new("sym-1", "code", "rev-1"),
            EndpointKind::Code,
            true,
            true,
            IndexFreshness::Current,
        )
        .expect("the code endpoint registers");
    services
        .trace
        .propose_link(
            &write,
            &ProposeLink {
                link: TraceLinkInput {
                    source: Ref::new("sym-1", "code", "rev-1"),
                    target: Ref::new("req-1", "requirement", "rev-1"),
                    kind: TraceKind::Implements,
                    evidence: vec![Evidence {
                        evidence_id: "e1".into(),
                        source_ref: "artifact:sha256:e1".into(),
                        confidence: 0.9,
                    }],
                    rationale: Some("the symbol implements the requirement".into()),
                },
            },
        )
        .expect("the link proposes");
}

/// Positive: with the outbox attached, the link-state change is recorded —
/// the worker's drain can project it.
#[test]
fn positive_event_outbox_records_trace_events() {
    let outbox = Arc::new(InMemoryOutbox::new());
    let services = Services::in_memory()
        .with_event_outbox(Arc::clone(&outbox) as Arc<dyn OutboxPort>, scope());
    propose_one_link(&services);
    let pending = outbox
        .pending(&scope(), "domain-events", 10)
        .expect("pending reads");
    assert!(
        pending
            .iter()
            .any(|event| event.event_type == "trace.link.proposed"),
        "the registered trace event must reach the attached outbox, got: {:?}",
        pending
            .iter()
            .map(|event| &event.event_type)
            .collect::<Vec<_>>()
    );
}

/// Posture: without the attachment the same mutation succeeds and records
/// nothing — the honest in-memory development profile.
#[test]
fn without_the_attachment_no_event_is_recorded() {
    let outbox = Arc::new(InMemoryOutbox::new());
    let services = Services::in_memory();
    propose_one_link(&services);
    let pending = outbox
        .pending(&scope(), "domain-events", 10)
        .expect("pending reads");
    assert!(
        pending.is_empty(),
        "an unattached deployment must not claim event durability"
    );
}
