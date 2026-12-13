//! W-2.2: the auto-invalidation → revalidation closed loop and the
//! `revalidation_policy_set` policy. A policy maps each of the four endpoint
//! change triggers to an action and a confidence weight; it **never
//! auto-accepts** (a stale link only returns to `Validated` via an explicit
//! revalidation job, and never straight to `Accepted`).

use std::sync::Arc;

use storage_ports::testing::InMemoryOutbox;
use storage_ports::OutboxPort;
use traceability_engine::domain::{
    AcceptDecision, AcceptLink, EndpointKind, Evidence, GetLink, IndexFreshness, ProposeLink, Ref,
    RevalidateStale, RevalidationAction, RevalidationPolicySet, RevalidationRule,
    RevalidationTrigger, TraceKind, TraceLinkInput, TraceState, ValidateLink,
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

fn context(tenant: &str, scopes: &[&str]) -> RequestContext {
    RequestContext {
        request_id: "req-w22".into(),
        trace_id: "trace-w22".into(),
        scope: WireScope {
            tenant_id: tenant.to_string(),
            project_id: "project-b".into(),
            repo_id: None,
            workspace_id: Some("task-1".into()),
            agent_id: Some("agent-main".into()),
            session_id: Some("s1".into()),
        },
        principal_id: "principal".into(),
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

fn full() -> RequestContext {
    context("tenant-a", &ALL_SCOPES)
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
        let ctx = full();
        for (id, kind) in [
            ("req:1", EndpointKind::Requirement),
            ("code:a", EndpointKind::Code),
        ] {
            service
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
        Self { service, outbox }
    }

    fn events(&self) -> Vec<storage_ports::OutboxEvent> {
        self.outbox
            .pending(&wire_scope(), "traceability", 500)
            .unwrap()
    }

    fn accept(&self) -> traceability_engine::domain::TraceLink {
        let ctx = full();
        let link = self
            .service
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
        let validated = self
            .service
            .validate_link(
                &ctx,
                &ValidateLink {
                    link: link.reference.clone(),
                    evidence_ids: vec!["e1".into()],
                    expected_etag: link.etag.clone(),
                },
            )
            .unwrap();
        self.service
            .accept_link(
                &ctx,
                &AcceptLink {
                    link: validated.reference.clone(),
                    decision: AcceptDecision::Accept,
                    expected_etag: validated.etag.clone(),
                },
            )
            .unwrap()
    }
}

/// The four triggers, each mapped to an action + confidence. This is the
/// policy the plan names (`Deleted→Invalidate/1.0`, `SignatureChanged→
/// Review/0.9`) plus two more (`Moved→Review/0.8`, `RevisionBumped→
/// Review/0.7`) — a defensible complete coverage of the four endpoint change
/// classes.
fn sample_policy() -> RevalidationPolicySet {
    RevalidationPolicySet {
        policy_id: "policy:w22".into(),
        triggers: vec![
            RevalidationRule {
                trigger: RevalidationTrigger::Deleted,
                action: RevalidationAction::Invalidate,
                confidence: Some(1.0),
            },
            RevalidationRule {
                trigger: RevalidationTrigger::SignatureChanged,
                action: RevalidationAction::Review,
                confidence: Some(0.9),
            },
            RevalidationRule {
                trigger: RevalidationTrigger::Moved,
                action: RevalidationAction::Review,
                confidence: Some(0.8),
            },
            RevalidationRule {
                trigger: RevalidationTrigger::RevisionBumped,
                action: RevalidationAction::Review,
                confidence: Some(0.7),
            },
        ],
    }
}

#[test]
fn policy_is_installed_and_read_back() {
    let fixture = Fixture::new();
    let ctx = full();
    let installed = fixture
        .service
        .set_revalidation_policy(&ctx, &sample_policy())
        .unwrap();
    assert_eq!(installed.policy_id, "policy:w22");
    assert_eq!(installed.version, 1);
    // A second install bumps the version (the upsert_versioned state machine).
    let installed2 = fixture
        .service
        .set_revalidation_policy(&ctx, &sample_policy())
        .unwrap();
    assert_eq!(installed2.version, 2);
    let read_back = fixture
        .service
        .revalidation_policy(&ctx)
        .unwrap()
        .expect("policy was installed");
    assert_eq!(read_back.policy_id, "policy:w22");
    assert_eq!(read_back.triggers.len(), 4);
}

#[test]
fn the_four_triggers_map_to_their_actions_and_confidences() {
    let policy = sample_policy();
    assert_eq!(
        policy.action_for(RevalidationTrigger::Deleted),
        Some(RevalidationAction::Invalidate)
    );
    assert_eq!(
        policy.confidence_for(RevalidationTrigger::Deleted),
        Some(1.0)
    );
    assert_eq!(
        policy.action_for(RevalidationTrigger::SignatureChanged),
        Some(RevalidationAction::Review)
    );
    assert_eq!(
        policy.confidence_for(RevalidationTrigger::SignatureChanged),
        Some(0.9)
    );
    assert_eq!(
        policy.action_for(RevalidationTrigger::Moved),
        Some(RevalidationAction::Review)
    );
    assert_eq!(
        policy.action_for(RevalidationTrigger::RevisionBumped),
        Some(RevalidationAction::Review)
    );
}

#[test]
fn each_trigger_invalidates_the_link_when_the_head_moves() {
    // All four triggers reduce to "the endpoint head moved" at the
    // traceability seam: `observe_endpoint` with a new revision marks the link
    // stale. The policy decides the follow-up action; the invalidation itself
    // is trigger-agnostic.
    for trigger in RevalidationTrigger::ALL {
        let fixture = Fixture::new();
        let ctx = full();
        let _ = fixture
            .service
            .set_revalidation_policy(&ctx, &sample_policy())
            .unwrap();
        let accepted = fixture.accept();
        // The trigger fires: the endpoint head moves on (rev-1 → rev-2).
        let affected = fixture
            .service
            .observe_endpoint(&ctx, &Ref::new("code:a", "code", "rev-2"))
            .unwrap();
        assert_eq!(affected, 1, "trigger {trigger:?} must invalidate the link");
        let link = fixture
            .service
            .get_link(
                &ctx,
                &GetLink {
                    link: accepted.reference.clone(),
                },
            )
            .unwrap();
        assert_eq!(
            link.state,
            TraceState::Stale,
            "trigger {trigger:?} leaves the link stale"
        );
    }
}

#[test]
fn a_stale_link_never_auto_accepts_revalidation_reaches_only_validated() {
    let fixture = Fixture::new();
    let ctx = full();
    let _ = fixture
        .service
        .set_revalidation_policy(&ctx, &sample_policy())
        .unwrap();
    let accepted = fixture.accept();
    fixture
        .service
        .observe_endpoint(&ctx, &Ref::new("code:a", "code", "rev-2"))
        .unwrap();

    // Moved source: stays stale (a revalidation never auto-accepts, and a moved
    // head needs a new revision, not a silent revalidation).
    let partial = fixture
        .service
        .revalidate_stale(
            &ctx,
            &RevalidateStale {
                link_refs: vec![accepted.reference.clone()],
                policy_id: "policy:w22".into(),
                asynchronous: true,
            },
        )
        .unwrap();
    assert_eq!(partial.stage, "partial");
    let still_stale = fixture
        .service
        .get_link(
            &ctx,
            &GetLink {
                link: accepted.reference.clone(),
            },
        )
        .unwrap();
    assert_eq!(still_stale.state, TraceState::Stale, "never auto-accepts");

    // Reverted source: revalidates — but only to `Validated`, never to
    // `Accepted`.
    fixture
        .service
        .observe_endpoint(&ctx, &Ref::new("code:a", "code", "rev-1"))
        .unwrap();
    let done = fixture
        .service
        .revalidate_stale(
            &ctx,
            &RevalidateStale {
                link_refs: vec![accepted.reference.clone()],
                policy_id: "policy:w22".into(),
                asynchronous: true,
            },
        )
        .unwrap();
    assert_eq!(done.stage, "committed");
    let revalidated = fixture
        .service
        .get_link(
            &ctx,
            &GetLink {
                link: accepted.reference,
            },
        )
        .unwrap();
    assert_eq!(
        revalidated.state,
        TraceState::Validated,
        "revalidation reaches Validated, never Accepted"
    );
}

#[test]
fn an_unavailable_source_stays_stale_with_a_diagnostic() {
    let fixture = Fixture::new();
    let ctx = full();
    let _ = fixture
        .service
        .set_revalidation_policy(&ctx, &sample_policy())
        .unwrap();
    // A revalidation of an unknown link id: the source is unavailable and the
    // link stays stale, with a diagnostic naming it.
    let partial = fixture
        .service
        .revalidate_stale(
            &ctx,
            &RevalidateStale {
                link_refs: vec![Ref::new("link:does-not-exist", "code", "rev-1")],
                policy_id: "policy:w22".into(),
                asynchronous: true,
            },
        )
        .unwrap();
    assert_eq!(partial.stage, "partial");
    let job = fixture
        .service
        .get_revalidation_job(
            &ctx,
            &traceability_engine::domain::GetTraceJob {
                job_id: partial.job_id.clone(),
            },
        )
        .unwrap();
    assert!(
        job.diagnostics
            .iter()
            .any(|line| line.contains("unavailable")),
        "an unavailable source must be diagnosed"
    );
}

#[test]
fn the_policy_rejects_an_out_of_range_confidence_and_an_empty_id() {
    let fixture = Fixture::new();
    let ctx = full();
    let bad = RevalidationPolicySet {
        policy_id: "policy:bad".into(),
        triggers: vec![RevalidationRule {
            trigger: RevalidationTrigger::Deleted,
            action: RevalidationAction::Invalidate,
            confidence: Some(1.5),
        }],
    };
    let err = fixture
        .service
        .set_revalidation_policy(&ctx, &bad)
        .unwrap_err();
    assert_eq!(err.code(), "INVALID_ARGUMENT");

    let empty = RevalidationPolicySet {
        policy_id: "   ".into(),
        triggers: vec![RevalidationRule {
            trigger: RevalidationTrigger::Deleted,
            action: RevalidationAction::Invalidate,
            confidence: Some(1.0),
        }],
    };
    let err = fixture
        .service
        .set_revalidation_policy(&ctx, &empty)
        .unwrap_err();
    assert_eq!(err.code(), "INVALID_ARGUMENT");
}

#[test]
fn a_triggered_head_move_emits_the_stale_event_with_the_move() {
    let fixture = Fixture::new();
    let ctx = full();
    let _ = fixture
        .service
        .set_revalidation_policy(&ctx, &sample_policy())
        .unwrap();
    let accepted = fixture.accept();
    let affected = fixture
        .service
        .observe_endpoint(&ctx, &Ref::new("code:a", "code", "rev-2"))
        .unwrap();
    assert_eq!(affected, 1);
    let stale = fixture
        .events()
        .into_iter()
        .find(|event| event.event_type == "trace.link.stale")
        .expect("a triggered head move must emit trace.link.stale");
    let payload = &stale.payload;
    assert_eq!(payload["endpoint_id"], "code:a");
    assert_eq!(payload["asserted_revision"], "rev-1");
    assert_eq!(payload["observed_head_revision"], "rev-2");
    assert!(
        payload["link_id"]
            .as_str()
            .is_some_and(|id| id == accepted.reference.id),
        "the stale event must name the invalidated link"
    );
}
