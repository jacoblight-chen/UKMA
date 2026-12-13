//! TAPI-17 `traceability.design_verify` golden tests (§35.2, ADR-INT-011).
//!
//! `design_verify` is the single implementation over GapReport (TAPI-09) +
//! coverage (TAPI-07): the code dimension is `forward` / `reverse` / `both`,
//! and the determination is proposed as a `TraceLink` (SPECIFIES, Document→
//! Code) so the result is coverable, revalidatable and auditable.

use std::sync::Arc;

use traceability_engine::domain::{
    DesignVerdict, DesignVerify, DesignVerifyDirection, EndpointKind, Evidence, GetLink,
    IndexFreshness, ProposeLink, Ref, TraceKind, TraceLinkInput, TraceState,
};
use traceability_engine::service::{FixedClock, TraceabilityService, SCOPE_READ, SCOPE_WRITE};
use ukma_contracts::{Consistency, RequestContext, ScopeRef as WireScope};

fn context(tenant: &str, scopes: &[&str]) -> RequestContext {
    RequestContext {
        request_id: "req-tapi17".into(),
        trace_id: "trace-tapi17".into(),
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

/// Context that may register endpoints.
fn admin() -> RequestContext {
    context("tenant-a", &["trace:admin"])
}

/// Context that may read and write (the `design_verify` + internal propose).
fn rw() -> RequestContext {
    context("tenant-a", &[SCOPE_READ, SCOPE_WRITE])
}

/// Reader-only context (no write scope).
fn reader() -> RequestContext {
    context("tenant-a", &[SCOPE_READ])
}

fn evidence(id: &str) -> Evidence {
    Evidence {
        evidence_id: id.to_string(),
        source_ref: format!("artifact:sha256:{id}"),
        confidence: 0.9,
    }
}

/// A fresh service with a fixed clock, plus endpoint / link helpers.
struct Svc {
    service: TraceabilityService,
}

impl Svc {
    fn new() -> Self {
        let clock = Arc::new(FixedClock::new(1_000_000_000));
        let service = TraceabilityService::new().with_clock(clock);
        Self { service }
    }

    fn reg(&self, id: &str, kind: EndpointKind, name: &str, revision: &str, authorised: bool) {
        self.service
            .register_endpoint(
                &admin(),
                &Ref::new(id, name, revision),
                kind,
                authorised,
                true,
                IndexFreshness::Current,
            )
            .unwrap();
    }

    /// A Document→Code link (the design specifies the code). The asserted
    /// revisions drive `Applicable` after reindex.
    fn propose_doc_code(&self, doc: &str, code: &str, doc_rev: &str, code_rev: &str) {
        self.service
            .propose_link(
                &rw(),
                &ProposeLink {
                    link: TraceLinkInput {
                        source: Ref::new(doc, "document", doc_rev),
                        target: Ref::new(code, "code", code_rev),
                        kind: TraceKind::Specifies,
                        evidence: vec![evidence("e1")],
                        rationale: Some("design_verify:code".into()),
                    },
                },
            )
            .unwrap();
    }

    fn verify(
        &self,
        direction: DesignVerifyDirection,
    ) -> traceability_engine::domain::DesignVerifyResult {
        self.service
            .design_verify(
                &rw(),
                &DesignVerify {
                    design_ref: "doc:design".into(),
                    dimension: "code".into(),
                    direction,
                    code_refs: Vec::new(),
                },
            )
            .unwrap()
    }
}

// -- golden: forward --------------------------------------------------------

#[test]
fn tapi17_forward_consistent_when_every_doc_link_is_applicable() {
    let s = Svc::new();
    s.reg(
        "doc:design",
        EndpointKind::Document,
        "document",
        "rev-1",
        true,
    );
    s.reg("code:a", EndpointKind::Code, "code", "rev-1", true);
    s.propose_doc_code("doc:design", "code:a", "rev-1", "rev-1");
    let result = s.verify(DesignVerifyDirection::Forward);
    assert_eq!(result.verdict, DesignVerdict::Consistent);
    assert!(result.gaps.is_empty());
}

#[test]
fn tapi17_forward_is_unknown_when_the_design_has_no_code_links() {
    let s = Svc::new();
    s.reg(
        "doc:design",
        EndpointKind::Document,
        "document",
        "rev-1",
        true,
    );
    s.reg("code:a", EndpointKind::Code, "code", "rev-1", true);
    let result = s.verify(DesignVerifyDirection::Forward);
    assert_eq!(result.verdict, DesignVerdict::Unknown);
}

#[test]
fn tapi17_forward_divergent_when_a_doc_link_is_not_applicable() {
    let s = Svc::new();
    s.reg(
        "doc:design",
        EndpointKind::Document,
        "document",
        "rev-1",
        true,
    );
    s.reg("code:a", EndpointKind::Code, "code", "rev-1", true);
    s.reg("code:b", EndpointKind::Code, "code", "rev-1", true);
    s.propose_doc_code("doc:design", "code:a", "rev-1", "rev-1");
    // Asserted head `rev-2` != observed head `rev-1` -> RequiresRevalidation.
    s.propose_doc_code("doc:design", "code:b", "rev-1", "rev-2");
    let result = s.verify(DesignVerifyDirection::Forward);
    assert_eq!(result.verdict, DesignVerdict::Divergent);
    assert_eq!(result.gaps, vec!["code:b".to_string()]);
}

// -- golden: reverse --------------------------------------------------------

#[test]
fn tapi17_reverse_consistent_when_every_code_endpoint_is_covered() {
    let s = Svc::new();
    s.reg(
        "doc:design",
        EndpointKind::Document,
        "document",
        "rev-1",
        true,
    );
    s.reg("code:a", EndpointKind::Code, "code", "rev-1", true);
    s.reg("code:b", EndpointKind::Code, "code", "rev-1", true);
    s.propose_doc_code("doc:design", "code:a", "rev-1", "rev-1");
    s.propose_doc_code("doc:design", "code:b", "rev-1", "rev-1");
    let result = s.verify(DesignVerifyDirection::Reverse);
    assert_eq!(result.verdict, DesignVerdict::Consistent);
    assert!(result.gaps.is_empty());
}

#[test]
fn tapi17_reverse_divergent_when_a_code_endpoint_has_no_doc_coverage() {
    let s = Svc::new();
    s.reg(
        "doc:design",
        EndpointKind::Document,
        "document",
        "rev-1",
        true,
    );
    s.reg("code:a", EndpointKind::Code, "code", "rev-1", true);
    s.reg("code:b", EndpointKind::Code, "code", "rev-1", true);
    s.propose_doc_code("doc:design", "code:a", "rev-1", "rev-1");
    let result = s.verify(DesignVerifyDirection::Reverse);
    assert_eq!(result.verdict, DesignVerdict::Divergent);
    assert_eq!(result.gaps, vec!["code:b".to_string()]);
}

// -- golden: both -----------------------------------------------------------

#[test]
fn tapi17_both_reports_divergent_when_either_direction_diverges() {
    let s = Svc::new();
    s.reg(
        "doc:design",
        EndpointKind::Document,
        "document",
        "rev-1",
        true,
    );
    s.reg("code:a", EndpointKind::Code, "code", "rev-1", true);
    s.reg("code:b", EndpointKind::Code, "code", "rev-1", true);
    s.propose_doc_code("doc:design", "code:a", "rev-1", "rev-1");
    // `code:b` diverges in both directions (not applicable + uncovered).
    s.propose_doc_code("doc:design", "code:b", "rev-1", "rev-2");
    let result = s.verify(DesignVerifyDirection::Both);
    assert_eq!(result.verdict, DesignVerdict::Divergent);
    assert_eq!(result.gaps, vec!["code:b".to_string()]);
}

#[test]
fn tapi17_both_is_unknown_when_there_are_no_links_and_no_code_endpoints() {
    let s = Svc::new();
    s.reg(
        "doc:design",
        EndpointKind::Document,
        "document",
        "rev-1",
        true,
    );
    let result = s.verify(DesignVerifyDirection::Both);
    assert_eq!(result.verdict, DesignVerdict::Unknown);
}

// -- the determination is a persisted, auditable TraceLink -------------------

#[test]
fn tapi17_the_determination_is_proposed_as_a_persisted_trace_link() {
    let s = Svc::new();
    s.reg(
        "doc:design",
        EndpointKind::Document,
        "document",
        "rev-1",
        true,
    );
    s.reg("code:a", EndpointKind::Code, "code", "rev-1", true);
    s.propose_doc_code("doc:design", "code:a", "rev-1", "rev-1");
    let before = s.service.link_count();
    let result = s
        .service
        .design_verify(
            &rw(),
            &DesignVerify {
                design_ref: "doc:design".into(),
                dimension: "code".into(),
                direction: DesignVerifyDirection::Both,
                code_refs: Vec::new(),
            },
        )
        .unwrap();
    assert!(
        result.proposed_link.is_some(),
        "the determination must be persisted as a TraceLink"
    );
    assert_eq!(s.service.link_count(), before + 1);
    let proposed = s
        .service
        .get_link(
            &reader(),
            &GetLink {
                link: result.proposed_link.clone().unwrap(),
            },
        )
        .unwrap();
    assert_eq!(proposed.state, TraceState::Proposed);
    assert_eq!(proposed.kind, TraceKind::Specifies);
    assert_eq!(proposed.source.id, "doc:design");
    assert_eq!(proposed.target.id, "code:a");
}

// -- TAPI-07 coverage semantics are preserved --------------------------------

#[test]
fn tapi17_an_unauthorised_requirement_makes_coverage_incomplete() {
    let s = Svc::new();
    s.reg(
        "doc:design",
        EndpointKind::Document,
        "document",
        "rev-1",
        true,
    );
    s.reg("code:a", EndpointKind::Code, "code", "rev-1", true);
    s.reg(
        "req:1",
        EndpointKind::Requirement,
        "requirement",
        "rev-1",
        true,
    );
    s.reg(
        "req:2",
        EndpointKind::Requirement,
        "requirement",
        "rev-1",
        false,
    );
    let result = s.verify(DesignVerifyDirection::Forward);
    assert_eq!(result.coverage_denominator, 1);
    assert!(
        result.coverage_incomplete,
        "an excluded requirement must mark the set incomplete"
    );
    assert_ne!(
        result.coverage_ratio,
        Some(1.0),
        "an incomplete set must never read as full coverage"
    );
}

#[test]
fn tapi17_zero_requirements_yield_no_coverage_ratio() {
    let s = Svc::new();
    s.reg(
        "doc:design",
        EndpointKind::Document,
        "document",
        "rev-1",
        true,
    );
    s.reg("code:a", EndpointKind::Code, "code", "rev-1", true);
    let result = s.verify(DesignVerifyDirection::Forward);
    assert_eq!(result.coverage_denominator, 0);
    assert_eq!(
        result.coverage_ratio, None,
        "a zero denominator must never report a ratio"
    );
}

// -- guards -----------------------------------------------------------------

#[test]
fn tapi17_requires_the_write_scope() {
    let s = Svc::new();
    s.reg(
        "doc:design",
        EndpointKind::Document,
        "document",
        "rev-1",
        true,
    );
    let err = s
        .service
        .design_verify(
            &reader(),
            &DesignVerify {
                design_ref: "doc:design".into(),
                dimension: "code".into(),
                direction: DesignVerifyDirection::Forward,
                code_refs: Vec::new(),
            },
        )
        .unwrap_err();
    assert_eq!(err.code(), "FORBIDDEN");
}

#[test]
fn tapi17_rejects_an_empty_design_ref() {
    let s = Svc::new();
    let err = s
        .service
        .design_verify(
            &rw(),
            &DesignVerify {
                design_ref: String::new(),
                dimension: "code".into(),
                direction: DesignVerifyDirection::Forward,
                code_refs: Vec::new(),
            },
        )
        .unwrap_err();
    assert_eq!(err.code(), "INVALID_ARGUMENT");
}
