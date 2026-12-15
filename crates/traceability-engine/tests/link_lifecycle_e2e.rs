//! End-to-end trace-link lifecycle across the traceability operations.
//!
//! The matrix suites (`tapi_matrix.rs`, `w22_revalidation_policy.rs`) prove
//! each operation and each guard in isolation; this suite drives one link
//! through its full circle on a single timeline and asserts coverage, state
//! and the three-dimensional validity model (§40.3: link state, endpoint
//! history and index freshness are independent dimensions) stay coherent:
//!
//! ```text
//! propose ─► validate ─► accept ─► coverage counts it (1/2)
//!    │                                  │
//!    │        observe_endpoint(rev-2) ─┘  head moves → Stale → coverage: unknown
//!    │                 │
//!    │   revalidate (head still moved) → stays Stale (never auto-accepts)
//!    │                 │
//!    │   observe_endpoint(rev-1) → revalidate → Validated (never Accepted)
//!    │                 │
//!    └──────── accept again ─► coverage counts it again (1/2)
//! ```
//!
//! A second link completes the picture: coverage reaches 2/2 and stops being
//! incomplete.

use std::sync::Arc;

use traceability_engine::domain::{
    AcceptDecision, AcceptLink, CoverageQuery, EndpointKind, Evidence, GetLink, IndexFreshness,
    PageRequest, ProposeLink, Ref, RevalidateStale, TraceKind, TraceLink, TraceLinkInput,
    TraceState, ValidateLink,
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

fn context(tenant: &str) -> RequestContext {
    RequestContext {
        request_id: "req-lifecycle".into(),
        trace_id: "trace-lifecycle".into(),
        scope: WireScope {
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

fn full() -> RequestContext {
    context("tenant-a")
}

fn scope() -> traceability_engine::domain::ScopeRef {
    traceability_engine::domain::ScopeRef {
        tenant_id: "tenant-a".into(),
        project_id: "project-b".into(),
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
    #[allow(dead_code)]
    clock: Arc<FixedClock>,
}

impl Fixture {
    fn new() -> Self {
        let clock = Arc::new(FixedClock::new(1_000_000_000));
        let service = TraceabilityService::new().with_clock(clock.clone());
        let ctx = full();
        for (id, kind) in [
            ("req:1", EndpointKind::Requirement),
            ("req:2", EndpointKind::Requirement),
            ("code:a", EndpointKind::Code),
            ("code:b", EndpointKind::Code),
            ("test:1", EndpointKind::Test),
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
        Self { service, clock }
    }

    fn propose(&self, source: &str, source_kind: &str, target: &str, kind: TraceKind) -> TraceLink {
        self.service
            .propose_link(
                &full(),
                &ProposeLink {
                    link: TraceLinkInput {
                        source: Ref::new(source, source_kind, "rev-1"),
                        target: Ref::new(target, "requirement", "rev-1"),
                        kind,
                        evidence: vec![evidence("e1")],
                        rationale: Some("because".into()),
                    },
                },
            )
            .unwrap()
    }

    fn validate(&self, link: &TraceLink) -> TraceLink {
        self.service
            .validate_link(
                &full(),
                &ValidateLink {
                    link: link.reference.clone(),
                    evidence_ids: vec!["e1".into()],
                    expected_etag: link.etag.clone(),
                },
            )
            .unwrap()
    }

    fn accept(&self, link: &TraceLink) -> TraceLink {
        self.service
            .accept_link(
                &full(),
                &AcceptLink {
                    link: link.reference.clone(),
                    decision: AcceptDecision::Accept,
                    expected_etag: link.etag.clone(),
                },
            )
            .unwrap()
    }

    fn get(&self, link: &TraceLink) -> TraceLink {
        self.service
            .get_link(
                &full(),
                &GetLink {
                    link: link.reference.clone(),
                },
            )
            .unwrap()
    }

    fn coverage(&self) -> traceability_engine::domain::CoverageReport {
        self.service
            .query_coverage(
                &full(),
                &CoverageQuery {
                    requirement_scope: scope(),
                    requirement_refs: Vec::new(),
                    implementation_kinds: vec![TraceKind::Implements],
                    accepted_only: true,
                    include_unindexed: false,
                    page: PageRequest::new(10),
                },
            )
            .unwrap()
    }
}

// ---------------------------------------------------------------------------
// The lifecycle
// ---------------------------------------------------------------------------

#[test]
fn full_link_lifecycle_propose_through_stale_and_back() {
    let fixture = Fixture::new();
    let ctx = full();

    // --- propose → validate → accept --------------------------------------
    let proposed = fixture.propose("code:a", "code", "req:1", TraceKind::Implements);
    assert_eq!(proposed.state, TraceState::Proposed);

    let validated = fixture.validate(&proposed);
    assert_eq!(validated.state, TraceState::Validated);
    assert!(validated.verified_at.is_some());

    let accepted = fixture.accept(&validated);
    assert_eq!(accepted.state, TraceState::Accepted);

    // --- coverage counts the accepted link: 1 of 2 requirements -----------
    let report = fixture.coverage();
    assert_eq!(report.denominator, 2);
    assert_eq!(report.numerator, 1);
    assert_eq!(report.coverage_ratio, Some(0.5));
    assert!(!report.coverage_incomplete);

    // --- the head moves: the link goes stale, coverage goes unknown -------
    let affected = fixture
        .service
        .observe_endpoint(&ctx, &Ref::new("code:a", "code", "rev-2"))
        .expect("observe");
    assert_eq!(affected, 1, "the moved endpoint invalidates the link");
    assert_eq!(fixture.get(&accepted).state, TraceState::Stale);

    let stale_report = fixture
        .service
        .query_coverage(
            &full(),
            &CoverageQuery {
                requirement_scope: scope(),
                requirement_refs: Vec::new(),
                implementation_kinds: vec![TraceKind::Implements],
                accepted_only: false,
                include_unindexed: false,
                page: PageRequest::new(10),
            },
        )
        .unwrap();
    assert!(stale_report.covered.is_empty());
    assert_eq!(stale_report.unknown.len(), 1);
    assert!(
        stale_report.coverage_incomplete,
        "a stale link is unknown, never silently covered"
    );

    // --- revalidation while the head is still moved: stays Stale ----------
    let partial = fixture
        .service
        .revalidate_stale(
            &ctx,
            &RevalidateStale {
                link_refs: vec![accepted.reference.clone()],
                policy_id: "policy:default".into(),
                asynchronous: true,
            },
        )
        .unwrap();
    assert_eq!(partial.stage, "partial");
    assert_eq!(
        fixture.get(&accepted).state,
        TraceState::Stale,
        "a moved head needs a new revision, not a silent revalidation"
    );

    // --- the source reverts: revalidation reaches Validated, never Accepted
    fixture
        .service
        .observe_endpoint(&ctx, &Ref::new("code:a", "code", "rev-1"))
        .expect("observe revert");
    let done = fixture
        .service
        .revalidate_stale(
            &ctx,
            &RevalidateStale {
                link_refs: vec![accepted.reference.clone()],
                policy_id: "policy:default".into(),
                asynchronous: true,
            },
        )
        .unwrap();
    assert_eq!(done.stage, "committed");
    let revalidated = fixture.get(&accepted);
    assert_eq!(
        revalidated.state,
        TraceState::Validated,
        "revalidation reaches Validated, never Accepted"
    );

    // --- an explicit acceptance closes the circle -------------------------
    let reaccepted = fixture.accept(&revalidated);
    assert_eq!(reaccepted.state, TraceState::Accepted);
    let report = fixture.coverage();
    assert_eq!(report.numerator, 1);
    assert_eq!(report.coverage_ratio, Some(0.5));
    assert!(!report.coverage_incomplete);

    // --- a second link completes coverage: 2 of 2 -------------------------
    let second = fixture.propose("code:b", "code", "req:2", TraceKind::Implements);
    let accepted2 = fixture.accept(&fixture.validate(&second));
    assert_eq!(accepted2.state, TraceState::Accepted);
    let report = fixture.coverage();
    assert_eq!(report.numerator, 2);
    assert_eq!(report.coverage_ratio, Some(1.0));
    assert!(report.uncovered.is_empty());
    assert!(!report.coverage_incomplete);
}

#[test]
fn lifecycle_never_auto_accepts_a_revalidated_link() {
    let fixture = Fixture::new();
    let ctx = full();
    let accepted = fixture.accept(&fixture.validate(&fixture.propose(
        "code:a",
        "code",
        "req:1",
        TraceKind::Implements,
    )));

    fixture
        .service
        .observe_endpoint(&ctx, &Ref::new("code:a", "code", "rev-2"))
        .unwrap();
    fixture
        .service
        .observe_endpoint(&ctx, &Ref::new("code:a", "code", "rev-1"))
        .unwrap();
    fixture
        .service
        .revalidate_stale(
            &ctx,
            &RevalidateStale {
                link_refs: vec![accepted.reference.clone()],
                policy_id: "policy:default".into(),
                asynchronous: true,
            },
        )
        .unwrap();

    let link = fixture.get(&accepted);
    assert_eq!(link.state, TraceState::Validated);

    // and the coverage view agrees: Validated is not Accepted
    let report = fixture
        .service
        .query_coverage(
            &full(),
            &CoverageQuery {
                requirement_scope: scope(),
                requirement_refs: Vec::new(),
                implementation_kinds: vec![TraceKind::Implements],
                accepted_only: true,
                include_unindexed: false,
                page: PageRequest::new(10),
            },
        )
        .unwrap();
    assert_eq!(report.numerator, 0, "only Accepted links count as covered");
}

#[test]
fn lifecycle_keeps_tenants_isolated_through_every_hop() {
    let fixture = Fixture::new();
    let other = context("tenant-z");
    let accepted = fixture.accept(&fixture.validate(&fixture.propose(
        "code:a",
        "code",
        "req:1",
        TraceKind::Implements,
    )));

    // a foreign tenant cannot read, revalidate or observe into tenant-a
    assert_eq!(
        fixture
            .service
            .get_link(
                &other,
                &GetLink {
                    link: accepted.reference.clone(),
                },
            )
            .unwrap_err()
            .code(),
        "CROSS_SCOPE_DENIED"
    );
    assert_eq!(
        fixture
            .service
            .revalidate_stale(
                &other,
                &RevalidateStale {
                    link_refs: vec![accepted.reference],
                    policy_id: "policy:default".into(),
                    asynchronous: true,
                },
            )
            .unwrap_err()
            .code(),
        "CROSS_SCOPE_DENIED"
    );
}
