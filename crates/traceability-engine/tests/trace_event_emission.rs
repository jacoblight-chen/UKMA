//! W-0.7 golden tests: every registered trace event is emitted to the outbox
//! with a closed payload, and the stale lifecycle (a moved head stays stale
//! with a diagnostic; a reverted head revalidates) is preserved.
//!
//! The five pre-registered events (`trace.link.proposed/validated/accepted/
//! revoked` and `trace.revalidation.accepted`) each carry `operation_id`; the
//! newly registered `trace.link.stale` carries the endpoint move. Event ids
//! are unique (the outbox dedup key).

use std::collections::BTreeSet;
use std::sync::Arc;

use storage_ports::testing::InMemoryOutbox;
use storage_ports::OutboxPort;
use traceability_engine::domain::{
    AcceptDecision, AcceptLink, EndpointKind, Evidence, IndexFreshness, ProposeLink, Ref,
    RevalidateStale, RevokeLink, TraceKind, TraceLinkInput, ValidateLink,
};
use traceability_engine::service::{
    FixedClock, TraceabilityService, SCOPE_APPROVE, SCOPE_READ, SCOPE_VERIFY, SCOPE_WRITE,
};
use ukma_contracts::{Consistency, RequestContext, ScopeRef as WireScope};

const ALL_SCOPES: [&str; 5] = [
    SCOPE_READ,
    SCOPE_WRITE,
    SCOPE_VERIFY,
    SCOPE_APPROVE,
    "trace:admin",
];

fn context() -> RequestContext {
    RequestContext {
        request_id: "req-ev".into(),
        trace_id: "trace-ev".into(),
        scope: WireScope {
            tenant_id: "tenant-a".into(),
            project_id: "project-b".into(),
            repo_id: None,
            workspace_id: Some("task-1".into()),
            agent_id: Some("agent-main".into()),
            session_id: Some("s1".into()),
        },
        principal_id: "principal".into(),
        scopes: ALL_SCOPES.iter().map(|scope| scope.to_string()).collect(),
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    }
}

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

fn evidence(id: &str) -> Evidence {
    Evidence {
        evidence_id: id.to_string(),
        source_ref: format!("artifact:sha256:{id}"),
        confidence: 0.9,
    }
}

fn kind_name(kind: EndpointKind) -> &'static str {
    match kind {
        EndpointKind::Requirement => "requirement",
        EndpointKind::Code => "code",
        EndpointKind::Test => "test",
        EndpointKind::Document => "document",
        EndpointKind::Other => "other",
    }
}

struct Fixture {
    service: TraceabilityService,
    outbox: Arc<InMemoryOutbox>,
}

impl Fixture {
    fn new() -> Self {
        let clock = Arc::new(FixedClock::new(1_000_000_000));
        let outbox = Arc::new(InMemoryOutbox::new());
        let service = TraceabilityService::new()
            .with_clock(clock)
            .with_outbox(wire_scope(), outbox.clone());
        Self { service, outbox }
    }

    fn register(&self, id: &str, kind: EndpointKind) {
        let ctx = context();
        self.service
            .register_endpoint(
                &ctx,
                &Ref::new(id, kind_name(kind), "rev-1"),
                kind,
                true,
                true,
                IndexFreshness::Current,
            )
            .unwrap();
    }

    fn propose(&self, source: &str, target: &str) -> traceability_engine::domain::TraceLink {
        self.service
            .propose_link(
                &context(),
                &ProposeLink {
                    link: TraceLinkInput {
                        source: Ref::new(source, "code", "rev-1"),
                        target: Ref::new(target, "requirement", "rev-1"),
                        kind: TraceKind::Implements,
                        evidence: vec![evidence("e1")],
                        rationale: Some("because".into()),
                    },
                },
            )
            .unwrap()
    }

    fn validate(
        &self,
        link: &traceability_engine::domain::TraceLink,
    ) -> traceability_engine::domain::TraceLink {
        self.service
            .validate_link(
                &context(),
                &ValidateLink {
                    link: link.reference.clone(),
                    evidence_ids: vec!["e1".into()],
                    expected_etag: link.etag.clone(),
                },
            )
            .unwrap()
    }

    fn accept(
        &self,
        link: &traceability_engine::domain::TraceLink,
    ) -> traceability_engine::domain::TraceLink {
        self.service
            .accept_link(
                &context(),
                &AcceptLink {
                    link: link.reference.clone(),
                    decision: AcceptDecision::Accept,
                    expected_etag: link.etag.clone(),
                },
            )
            .unwrap()
    }

    /// All events recorded so far, in enqueue order.
    fn events(&self) -> Vec<storage_ports::OutboxEvent> {
        self.outbox
            .pending(&wire_scope(), "traceability", 500)
            .unwrap()
    }

    fn by_type(&self, event_type: &str) -> Option<serde_json::Value> {
        self.events()
            .into_iter()
            .find(|event| event.event_type == event_type)
            .map(|event| event.payload)
    }
}

/// A service with no outbox connected (the default) emits nothing: the
/// existing in-memory behaviour stays intact.
#[test]
fn no_outbox_emits_nothing() {
    let service = TraceabilityService::new().with_clock(Arc::new(FixedClock::new(1_000_000_000)));
    let ctx = context();
    for (id, kind, name) in [
        ("req:1", EndpointKind::Requirement, "requirement"),
        ("code:a", EndpointKind::Code, "code"),
    ] {
        service
            .register_endpoint(
                &ctx,
                &Ref::new(id, name, "rev-1"),
                kind,
                true,
                true,
                IndexFreshness::Current,
            )
            .unwrap();
    }
    let proposed = service
        .propose_link(
            &ctx,
            &ProposeLink {
                link: TraceLinkInput {
                    source: Ref::new("code:a", "code", "rev-1"),
                    target: Ref::new("req:1", "requirement", "rev-1"),
                    kind: TraceKind::Implements,
                    evidence: vec![evidence("e1")],
                    rationale: Some("because".into()),
                },
            },
        )
        .unwrap();
    assert_eq!(
        proposed.state,
        traceability_engine::domain::TraceState::Proposed
    );
}

/// All six registered trace events are emitted with their closed payloads and
/// unique event ids (the outbox dedup key).
#[test]
fn all_six_trace_events_emit_with_closed_payloads() {
    let fixture = Fixture::new();
    fixture.register("req:1", EndpointKind::Requirement);
    fixture.register("req:2", EndpointKind::Requirement);
    fixture.register("code:a", EndpointKind::Code);
    fixture.register("code:b", EndpointKind::Code);

    // Link one: propose -> validate -> accept -> observe (stale) -> revalidate.
    let link_one = fixture.propose("code:a", "req:1");
    let validated_one = fixture.validate(&link_one);
    fixture.accept(&validated_one);
    fixture
        .service
        .observe_endpoint(&context(), &Ref::new("code:a", "code", "rev-2"))
        .unwrap();
    fixture
        .service
        .revalidate_stale(
            &context(),
            &RevalidateStale {
                link_refs: vec![link_one.reference.clone()],
                policy_id: "policy-1".into(),
                asynchronous: true,
            },
        )
        .unwrap();

    // Link two: propose -> validate -> accept -> revoke.
    let link_two = fixture.propose("code:b", "req:2");
    let validated_two = fixture.validate(&link_two);
    let accepted_two = fixture.accept(&validated_two);
    fixture
        .service
        .revoke_link(
            &context(),
            &RevokeLink {
                link: accepted_two.reference.clone(),
                reason: "superseded".into(),
                expected_etag: accepted_two.etag.clone(),
            },
        )
        .unwrap();

    let events = fixture.events();
    let types: Vec<&str> = events
        .iter()
        .map(|event| event.event_type.as_str())
        .collect();
    for expected in [
        "trace.link.proposed",
        "trace.link.validated",
        "trace.link.accepted",
        "trace.link.revoked",
        "trace.link.stale",
        "trace.revalidation.accepted",
    ] {
        assert!(
            types.contains(&expected),
            "missing {expected}; got {types:?}"
        );
    }

    // Unique event ids (the outbox dedup key).
    let ids: BTreeSet<String> = events.iter().map(|event| event.event_id.clone()).collect();
    assert_eq!(ids.len(), events.len(), "event ids must be unique");

    // The five operation events carry `operation_id` and no other keys.
    for (event_type, operation) in [
        ("trace.link.proposed", "traceability.propose_link"),
        ("trace.link.validated", "traceability.validate_link"),
        ("trace.link.accepted", "traceability.accept_link"),
        ("trace.link.revoked", "traceability.revoke_link"),
        (
            "trace.revalidation.accepted",
            "traceability.revalidate_stale",
        ),
    ] {
        let payload = fixture.by_type(event_type).expect(event_type);
        assert_eq!(
            payload.get("operation_id").and_then(|value| value.as_str()),
            Some(operation)
        );
        let keys: BTreeSet<&str> = payload
            .as_object()
            .expect("object payload")
            .keys()
            .map(|key| key.as_str())
            .collect();
        assert_eq!(
            keys,
            ["operation_id", "projection_type"]
                .into_iter()
                .collect::<BTreeSet<_>>(),
            "{event_type} payload keys drifted: {keys:?}"
        );
    }

    // The stale event carries the endpoint move and no other keys.
    let stale = fixture
        .by_type("trace.link.stale")
        .expect("trace.link.stale");
    assert_eq!(
        stale.get("link_id").and_then(|value| value.as_str()),
        Some(link_one.reference.id.as_str())
    );
    assert_eq!(
        stale.get("endpoint_id").and_then(|value| value.as_str()),
        Some("code:a")
    );
    assert_eq!(
        stale
            .get("asserted_revision")
            .and_then(|value| value.as_str()),
        Some("rev-1")
    );
    assert_eq!(
        stale
            .get("observed_head_revision")
            .and_then(|value| value.as_str()),
        Some("rev-2")
    );
    let keys: BTreeSet<&str> = stale
        .as_object()
        .expect("object payload")
        .keys()
        .map(|key| key.as_str())
        .collect();
    assert_eq!(
        keys,
        [
            "link_id",
            "endpoint_id",
            "asserted_revision",
            "observed_head_revision"
        ]
        .into_iter()
        .collect::<BTreeSet<_>>(),
        "trace.link.stale payload keys drifted: {keys:?}"
    );
}

/// A moved head keeps a link `stale` (the job never auto-accepts, §35.2);
/// reverting the head and revalidating moves the link back to `validated`.
#[test]
fn stale_lifecycle_head_moves_and_reverts() {
    let fixture = Fixture::new();
    fixture.register("req:1", EndpointKind::Requirement);
    fixture.register("code:a", EndpointKind::Code);

    let link = fixture.propose("code:a", "req:1");
    let validated = fixture.validate(&link);
    fixture.accept(&validated);

    // Move the head: the accepted link becomes stale.
    fixture
        .service
        .observe_endpoint(&context(), &Ref::new("code:a", "code", "rev-2"))
        .unwrap();
    let stale = fixture
        .service
        .get_link(
            &context(),
            &traceability_engine::domain::GetLink {
                link: link.reference.clone(),
            },
        )
        .unwrap();
    assert_eq!(stale.state, traceability_engine::domain::TraceState::Stale);

    // Revalidate while the head is still moved: it stays stale with a diagnostic.
    let moved = fixture
        .service
        .revalidate_stale(
            &context(),
            &RevalidateStale {
                link_refs: vec![link.reference.clone()],
                policy_id: "policy-1".into(),
                asynchronous: true,
            },
        )
        .unwrap();
    assert_eq!(moved.stage, "partial");
    let moved_view = fixture
        .service
        .get_revalidation_job(
            &context(),
            &traceability_engine::domain::GetTraceJob {
                job_id: moved.job_id.clone(),
            },
        )
        .unwrap();
    assert!(
        !moved_view.diagnostics.is_empty(),
        "a moved head must record a diagnostic"
    );

    // Revert the head and revalidate: the link returns to validated.
    fixture
        .service
        .observe_endpoint(&context(), &Ref::new("code:a", "code", "rev-1"))
        .unwrap();
    let reverted = fixture
        .service
        .revalidate_stale(
            &context(),
            &RevalidateStale {
                link_refs: vec![link.reference.clone()],
                policy_id: "policy-1".into(),
                asynchronous: true,
            },
        )
        .unwrap();
    assert_eq!(reverted.stage, "committed");
    let revalidated = fixture
        .service
        .get_link(
            &context(),
            &traceability_engine::domain::GetLink {
                link: link.reference.clone(),
            },
        )
        .unwrap();
    assert_eq!(
        revalidated.state,
        traceability_engine::domain::TraceState::Validated
    );
}
