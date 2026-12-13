//! W-2.5 SemanticProcessor (MAPI-38, ADR-INT-004): `namespace.abstract_generate`
//! and `namespace.abstract_status`. The job runs the deterministic `semantic`
//! core (context budgets, deterministic sampling, freshness decision) and
//! completes synchronously; job identity is a deterministic function of
//! (tenant, namespace_ref), so a repeat submission replays the same job.

use std::sync::Arc;

use context_engine::Reserves;
use memory_domain::domain::{AbstractGenerate, AbstractJobStatus, AbstractStatus};
use memory_domain::service::{
    FixedClock, MemoryService, SCOPE_NAMESPACE_READ, SCOPE_NAMESPACE_WRITE,
};
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

const BASE: i64 = 1_000_000_000;

fn context(scopes: &[&str], idempotency_key: Option<&str>) -> RequestContext {
    RequestContext {
        request_id: "req-1".into(),
        trace_id: "trace-1".into(),
        scope: ScopeRef {
            tenant_id: "tenant-a".into(),
            project_id: "project-b".into(),
            repo_id: None,
            workspace_id: Some("task-1".into()),
            agent_id: Some("agent-main".into()),
            session_id: Some("s1".into()),
        },
        principal_id: "principal".into(),
        scopes: scopes.iter().map(|s| (*s).to_string()).collect(),
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: idempotency_key.map(|s| s.to_string()),
        expected_etag: None,
        delegation_token: None,
    }
}

fn write_ctx() -> RequestContext {
    context(&[SCOPE_NAMESPACE_WRITE], None)
}

fn read_ctx() -> RequestContext {
    context(&[SCOPE_NAMESPACE_READ], None)
}

fn service() -> MemoryService {
    let clock = Arc::new(FixedClock::new(BASE));
    MemoryService::new()
        .with_reserves(Reserves::new(16_384, 4_096, 2_048, 1_024))
        .with_clock(clock)
}

fn generate(service: &MemoryService, ctx: &RequestContext, ref_: &str) -> Result<String, String> {
    service
        .abstract_generate(
            ctx,
            &AbstractGenerate {
                namespace_ref: ref_.into(),
            },
        )
        .map(|r| r.job_id)
        .map_err(|e| format!("{e:?}"))
}

/// A submission returns a job id; the deterministic core marks the job
/// `completed` synchronously.
#[test]
fn generate_then_status_is_completed() {
    let service = service();
    let job_id = generate(&service, &write_ctx(), "ukma://memory/blocks").expect("generate");
    assert!(!job_id.is_empty(), "job id must be non-empty");
    let status = service
        .abstract_status(
            &read_ctx(),
            &AbstractStatus {
                job_id: job_id.clone(),
            },
        )
        .expect("status");
    assert_eq!(status.job_id, job_id);
    assert_eq!(status.status, AbstractJobStatus::Completed);
}

/// Job identity is a deterministic function of (tenant, namespace_ref): a
/// repeat submission (even without an idempotency key) replays the same job.
#[test]
fn repeat_submission_replays_the_same_job() {
    let service = service();
    let first = generate(&service, &write_ctx(), "ukma://memory/blocks").expect("first");
    let second = generate(&service, &write_ctx(), "ukma://memory/blocks").expect("second");
    assert_eq!(first, second, "same (tenant, ref) must yield the same job");
}

/// An unknown job id is a `NOT_FOUND` refusal (the status read never leaks
/// existence of an id that was never submitted).
#[test]
fn unknown_job_is_not_found() {
    let service = service();
    let err = service
        .abstract_status(
            &read_ctx(),
            &AbstractStatus {
                job_id: "no-such-job".into(),
            },
        )
        .expect_err("must refuse");
    assert!(
        matches!(err, memory_domain::domain::MemoryError::NotFound { .. }),
        "expected NotFound, got {err:?}"
    );
}

/// A write without `namespace:write` is refused (the read-only scope does not
/// submit jobs).
#[test]
fn generate_without_write_scope_is_forbidden() {
    let service = service();
    let err = service
        .abstract_generate(
            &read_ctx(),
            &AbstractGenerate {
                namespace_ref: "ukma://memory/blocks".into(),
            },
        )
        .expect_err("must refuse");
    assert!(
        matches!(err, memory_domain::domain::MemoryError::Forbidden { .. }),
        "expected Forbidden, got {err:?}"
    );
}

/// A status read without `namespace:read` is refused (the write scope does not
/// read job state).
#[test]
fn status_without_read_scope_is_forbidden() {
    let service = service();
    let job_id = generate(&service, &write_ctx(), "ukma://memory/blocks").expect("generate");
    let err = service
        .abstract_status(&write_ctx(), &AbstractStatus { job_id })
        .expect_err("must refuse");
    assert!(
        matches!(err, memory_domain::domain::MemoryError::Forbidden { .. }),
        "expected Forbidden, got {err:?}"
    );
}

/// An empty (or blank) `namespace_ref` is an `INVALID_ARGUMENT` refusal — the
/// scope check passes, the argument is what fails.
#[test]
fn empty_namespace_ref_is_invalid_argument() {
    let service = service();
    let err = service
        .abstract_generate(
            &write_ctx(),
            &AbstractGenerate {
                namespace_ref: "   ".into(),
            },
        )
        .expect_err("must refuse");
    assert!(
        matches!(
            err,
            memory_domain::domain::MemoryError::InvalidArgument { .. }
        ),
        "expected InvalidArgument, got {err:?}"
    );
}

/// Idempotency: the same key + the same request replays the stored job; the
/// same key + a different request is a conflict (the key is bound to one
/// fingerprint).
#[test]
fn idempotency_replay_and_conflict() {
    let service = service();
    let ctx_a = context(&[SCOPE_NAMESPACE_WRITE], Some("key-1"));
    let first = service
        .abstract_generate(
            &ctx_a,
            &AbstractGenerate {
                namespace_ref: "ukma://memory/blocks".into(),
            },
        )
        .expect("first")
        .job_id;
    // Same key + same ref → replay the same job.
    let replay = service
        .abstract_generate(
            &ctx_a,
            &AbstractGenerate {
                namespace_ref: "ukma://memory/blocks".into(),
            },
        )
        .expect("replay")
        .job_id;
    assert_eq!(first, replay, "same key + same ref must replay");
    // Same key + different ref → conflict.
    let err = service
        .abstract_generate(
            &ctx_a,
            &AbstractGenerate {
                namespace_ref: "ukma://memory/facts".into(),
            },
        )
        .expect_err("conflict");
    assert!(
        matches!(
            err,
            memory_domain::domain::MemoryError::IdempotencyConflict { .. }
        ),
        "expected IdempotencyConflict, got {err:?}"
    );
}
