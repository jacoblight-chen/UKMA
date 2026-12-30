//! Regression tests for the 2026-12 second-pass audit findings in
//! `traceability-engine`: the revalidate_stale scope pre-pass (no partial
//! mutation on CrossScopeDenied), the tenant+project-scoped revalidation job
//! ids, the `(tenant, project)`-scoped revalidation policy, the target
//! endpoint scope check on validate/accept/revoke, and the recorded (never
//! dropped) event publication failures.

use std::sync::Arc;

use storage_ports::{OutboxEvent, OutboxPort, PortResult, StorageError};
use traceability_engine::domain::{
    AcceptDecision, AcceptLink, EndpointKind, Evidence, GetLink, GetTraceJob, IndexFreshness,
    ProposeLink, Ref, RevalidateStale, RevalidationPolicySet, RevalidationRule, RevokeLink,
    TraceError, TraceKind, TraceLink, TraceLinkInput, TraceState, ValidateLink,
};
use traceability_engine::service::TraceabilityService;
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

const ALL_SCOPES: [&str; 5] = [
    "trace:read",
    "trace:write",
    "trace:verify",
    "trace:approve",
    "trace:admin",
];

fn ctx(tenant: &str, project: &str) -> RequestContext {
    RequestContext {
        request_id: "req-audit".into(),
        trace_id: "trace-audit".into(),
        scope: ScopeRef {
            tenant_id: tenant.into(),
            project_id: project.into(),
            repo_id: None,
            workspace_id: None,
            agent_id: None,
            session_id: None,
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

fn kind_name(kind: EndpointKind) -> &'static str {
    match kind {
        EndpointKind::Requirement => "requirement",
        EndpointKind::Code => "code",
        EndpointKind::Test => "test",
        EndpointKind::Document => "document",
        EndpointKind::Other => "other",
    }
}

fn register(service: &TraceabilityService, ctx: &RequestContext, id: &str, kind: EndpointKind) {
    service
        .register_endpoint(
            ctx,
            &Ref::new(id, kind_name(kind), "r1"),
            kind,
            true,
            true,
            IndexFreshness::Current,
        )
        .expect("endpoint registers");
}

/// Propose + validate + accept one link inside one scope, so it can go stale.
fn accepted_link(
    service: &TraceabilityService,
    ctx: &RequestContext,
    src: &str,
    tgt: &str,
) -> TraceLink {
    let link = service
        .propose_link(
            ctx,
            &ProposeLink {
                link: TraceLinkInput {
                    source: Ref::new(src, "code", "r1"),
                    target: Ref::new(tgt, "requirement", "r1"),
                    kind: TraceKind::Implements,
                    evidence: vec![Evidence {
                        evidence_id: "e1".into(),
                        source_ref: "artifact:sha256:e1".into(),
                        confidence: 0.9,
                    }],
                    rationale: None,
                },
            },
        )
        .expect("propose");
    let validated = service
        .validate_link(
            ctx,
            &ValidateLink {
                link: link.reference.clone(),
                evidence_ids: vec!["e1".into()],
                expected_etag: link.etag.clone(),
            },
        )
        .expect("validate");
    service
        .accept_link(
            ctx,
            &AcceptLink {
                link: validated.reference.clone(),
                decision: AcceptDecision::Accept,
                expected_etag: validated.etag.clone(),
            },
        )
        .expect("accept")
}

/// Make an accepted link stale (the head moves) and then revert it, so a
/// revalidation can reach `Validated` again.
fn stale_then_reverted(service: &TraceabilityService, ctx: &RequestContext, link: &TraceLink) {
    service
        .observe_endpoint(ctx, &Ref::new(&link.source.id, "code", "r2"))
        .expect("head moves");
    service
        .observe_endpoint(ctx, &Ref::new(&link.source.id, "code", "r1"))
        .expect("head reverts");
}

fn get_state(service: &TraceabilityService, ctx: &RequestContext, link: &Ref) -> TraceState {
    service
        .get_link(ctx, &GetLink { link: link.clone() })
        .expect("get link")
        .state
}

/// An outbox that refuses every enqueue (the failure-recording arm).
struct FailingOutbox;

impl OutboxPort for FailingOutbox {
    fn enqueue(&self, _scope: &ScopeRef, _event: OutboxEvent) -> PortResult<()> {
        Err(StorageError::CapabilityUnavailable {
            capability: "outbox_enqueue",
        })
    }
    fn pending(
        &self,
        _scope: &ScopeRef,
        _consumer: &str,
        _limit: usize,
    ) -> PortResult<Vec<OutboxEvent>> {
        Err(StorageError::CapabilityUnavailable {
            capability: "outbox_pending",
        })
    }
    fn ack(&self, _scope: &ScopeRef, _consumer: &str, _event_id: &str) -> PortResult<()> {
        Err(StorageError::CapabilityUnavailable {
            capability: "outbox_ack",
        })
    }
    fn dead_letter(
        &self,
        _scope: &ScopeRef,
        _consumer: &str,
        _event_id: &str,
        _reason: &str,
    ) -> PortResult<()> {
        Err(StorageError::CapabilityUnavailable {
            capability: "outbox_dead_letter",
        })
    }
    fn dead_letters(&self, _scope: &ScopeRef, _consumer: &str) -> PortResult<Vec<String>> {
        Err(StorageError::CapabilityUnavailable {
            capability: "outbox_dead_letters",
        })
    }
}

/// Negative: a CrossScopeDenied on a later link must not leave an earlier
/// link half-revalidated (the audit finding: mutations happened inside the
/// loop before the scope check refused).
#[test]
fn negative_revalidate_denies_before_any_mutation() {
    let service = TraceabilityService::new();
    let one = ctx("tenant-a", "project-1");
    let two = ctx("tenant-a", "project-2");
    register(&service, &one, "src-1", EndpointKind::Code);
    register(&service, &one, "req-1", EndpointKind::Requirement);
    register(&service, &two, "src-2", EndpointKind::Code);
    register(&service, &two, "req-2", EndpointKind::Requirement);
    let link_one = accepted_link(&service, &one, "src-1", "req-1");
    let link_two = accepted_link(&service, &two, "src-2", "req-2");
    stale_then_reverted(&service, &one, &link_one);
    stale_then_reverted(&service, &two, &link_two);
    assert_eq!(
        get_state(&service, &one, &link_one.reference),
        TraceState::Stale
    );

    // Project-1 asks for its own link plus project-2's link: the second is
    // off-scope, so the whole job is refused — and project-1's link stays
    // Stale (no partial mutation, no job recorded).
    let error = service
        .revalidate_stale(
            &one,
            &RevalidateStale {
                link_refs: vec![link_one.reference.clone(), link_two.reference.clone()],
                policy_id: "policy:default".into(),
                asynchronous: true,
            },
        )
        .expect_err("the off-scope link must be refused");
    assert!(
        matches!(error, TraceError::CrossScopeDenied { .. }),
        "got {error:?}"
    );
    assert_eq!(
        get_state(&service, &one, &link_one.reference),
        TraceState::Stale,
        "the in-scope link must not have been mutated before the refusal"
    );
}

/// Negative: a sibling project cannot read another project's revalidation job
/// by guessing the sequential id (the job id now carries tenant+project).
#[test]
fn negative_revalidation_job_is_project_scoped() {
    let service = TraceabilityService::new();
    let one = ctx("tenant-a", "project-1");
    let two = ctx("tenant-a", "project-2");
    register(&service, &one, "src-1", EndpointKind::Code);
    register(&service, &one, "req-1", EndpointKind::Requirement);
    let link = accepted_link(&service, &one, "src-1", "req-1");
    stale_then_reverted(&service, &one, &link);
    let handle = service
        .revalidate_stale(
            &one,
            &RevalidateStale {
                link_refs: vec![link.reference.clone()],
                policy_id: "policy:default".into(),
                asynchronous: true,
            },
        )
        .expect("revalidate");
    // The owning project reads it.
    let view = service
        .get_revalidation_job(
            &one,
            &GetTraceJob {
                job_id: handle.job_id.clone(),
            },
        )
        .expect("the owning project reads the job");
    assert_eq!(view.job_id, handle.job_id);
    // The sibling project does not.
    let error = service
        .get_revalidation_job(
            &two,
            &GetTraceJob {
                job_id: handle.job_id,
            },
        )
        .expect_err("a sibling project must not read the job");
    assert!(
        matches!(error, TraceError::JobNotFound { .. }),
        "got {error:?}"
    );
}

/// Positive: the revalidation policy is scoped by `(tenant, project)` — one
/// project's admin neither overwrites nor reads another's (the audit finding:
/// a single global slot).
#[test]
fn positive_revalidation_policy_is_scoped() {
    let service = TraceabilityService::new();
    let one = ctx("tenant-a", "project-1");
    let two = ctx("tenant-a", "project-2");
    let policy = |id: &str| RevalidationPolicySet {
        policy_id: id.into(),
        triggers: Vec::<RevalidationRule>::new(),
    };
    let first = service
        .set_revalidation_policy(&one, &policy("policy:one"))
        .expect("set in project-1");
    assert_eq!(first.version, 1);
    // Project-2 sees nothing of project-1's policy.
    assert!(service.revalidation_policy(&two).expect("read").is_none());
    // Project-2's own first policy starts at version 1 (independent counter).
    let second = service
        .set_revalidation_policy(&two, &policy("policy:two"))
        .expect("set in project-2");
    assert_eq!(second.version, 1);
    // Project-1 re-setting advances its own counter only.
    let third = service
        .set_revalidation_policy(&one, &policy("policy:one-b"))
        .expect("re-set in project-1");
    assert_eq!(third.version, 2);
    assert_eq!(
        service
            .revalidation_policy(&one)
            .expect("read")
            .expect("project-1 policy exists")
            .policy_id,
        "policy:one-b"
    );
    assert_eq!(
        service
            .revalidation_policy(&two)
            .expect("read")
            .expect("project-2 policy exists")
            .policy_id,
        "policy:two"
    );
}

/// Negative: validate/revoke check the target endpoint's scope too — an
/// endpoint re-registered under another scope makes the link unmutable by the
/// old scope (the audit finding: only the source was checked).
#[test]
fn negative_transitions_check_the_target_endpoint_scope() {
    let service = TraceabilityService::new();
    let one = ctx("tenant-a", "project-1");
    let two = ctx("tenant-a", "project-2");
    register(&service, &one, "src-1", EndpointKind::Code);
    register(&service, &one, "req-1", EndpointKind::Requirement);
    let link = service
        .propose_link(
            &one,
            &ProposeLink {
                link: TraceLinkInput {
                    source: Ref::new("src-1", "code", "r1"),
                    target: Ref::new("req-1", "requirement", "r1"),
                    kind: TraceKind::Implements,
                    evidence: vec![Evidence {
                        evidence_id: "e1".into(),
                        source_ref: "artifact:sha256:e1".into(),
                        confidence: 0.9,
                    }],
                    rationale: None,
                },
            },
        )
        .expect("propose");
    // The target endpoint is re-registered under project-2: the link now
    // spans scopes, and project-1 may no longer mutate it.
    register(&service, &two, "req-1", EndpointKind::Requirement);
    let refused = service
        .validate_link(
            &one,
            &ValidateLink {
                link: link.reference.clone(),
                evidence_ids: vec!["e1".into()],
                expected_etag: link.etag.clone(),
            },
        )
        .expect_err("validate must refuse: the target endpoint left the scope");
    assert!(
        matches!(refused, TraceError::CrossScopeDenied { .. }),
        "got {refused:?}"
    );

    // The same for revoke, on a second link: propose + validate inside
    // project-1, then move only the target out — revoke by project-1 is now
    // refused (the target check).
    register(&service, &one, "src-2", EndpointKind::Code);
    register(&service, &one, "req-2", EndpointKind::Requirement);
    let second = service
        .propose_link(
            &one,
            &ProposeLink {
                link: TraceLinkInput {
                    source: Ref::new("src-2", "code", "r1"),
                    target: Ref::new("req-2", "requirement", "r1"),
                    kind: TraceKind::Implements,
                    evidence: vec![Evidence {
                        evidence_id: "e1".into(),
                        source_ref: "artifact:sha256:e1".into(),
                        confidence: 0.9,
                    }],
                    rationale: None,
                },
            },
        )
        .expect("propose second");
    let validated = service
        .validate_link(
            &one,
            &ValidateLink {
                link: second.reference.clone(),
                evidence_ids: vec!["e1".into()],
                expected_etag: second.etag.clone(),
            },
        )
        .expect("validate inside project-1");
    register(&service, &two, "req-2", EndpointKind::Requirement);
    let refused = service
        .revoke_link(
            &one,
            &RevokeLink {
                link: validated.reference.clone(),
                reason: "no longer applies".into(),
                expected_etag: validated.etag.clone(),
            },
        )
        .expect_err("revoke must refuse: the target endpoint left the scope");
    assert!(
        matches!(refused, TraceError::CrossScopeDenied { .. }),
        "got {refused:?}"
    );
}

/// Positive: a failed event enqueue is recorded, never dropped silently —
/// the link mutation stands (fail-closed) and the audit trail shows the loss.
#[test]
fn positive_event_publication_failures_are_recorded() {
    let service = TraceabilityService::new().with_outbox(
        ctx("tenant-a", "project-1").scope.clone(),
        Arc::new(FailingOutbox),
    );
    let ctx = ctx("tenant-a", "project-1");
    register(&service, &ctx, "src-1", EndpointKind::Code);
    register(&service, &ctx, "req-1", EndpointKind::Requirement);
    let link = service
        .propose_link(
            &ctx,
            &ProposeLink {
                link: TraceLinkInput {
                    source: Ref::new("src-1", "code", "r1"),
                    target: Ref::new("req-1", "requirement", "r1"),
                    kind: TraceKind::Implements,
                    evidence: vec![Evidence {
                        evidence_id: "e1".into(),
                        source_ref: "artifact:sha256:e1".into(),
                        confidence: 0.9,
                    }],
                    rationale: None,
                },
            },
        )
        .expect("the mutation stands despite the outbox failure");
    let failures = service.event_failures();
    assert_eq!(
        failures.len(),
        1,
        "the failed enqueue is recorded: {failures:?}"
    );
    assert_eq!(failures[0].event_type, "trace.link.proposed");
    assert!(
        failures[0].reason.contains("outbox_enqueue"),
        "the failure names the cause: {:?}",
        failures[0]
    );
    // And the link is readable (the state is not corrupted by the failure).
    assert_eq!(
        get_state(&service, &ctx, &link.reference),
        TraceState::Proposed
    );
}
