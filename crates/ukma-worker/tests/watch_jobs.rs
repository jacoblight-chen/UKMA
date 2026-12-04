//! The `watch_refresh` maintenance job (ADR-084, S11) through the durable
//! queue: it reuses the ADR-066 job machinery (lease / retry / checkpoint /
//! resume) and fails loud — never a silent no-op — when no refresh runner is
//! wired.

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;

use memory_domain::jobs::{JobKind, JobStatus};
use storage_ports::testing::InMemoryMetadata;
use storage_ports::MetadataPort;
use ukma_contracts::ScopeRef;
use ukma_worker::{JobStore, Maintenance, MaintenanceOutcome, MemoryError, Worker};

/// A shared clock the tests can move.
#[derive(Clone)]
struct Clock(Arc<AtomicI64>);

impl Clock {
    fn new(at: i64) -> Self {
        Self(Arc::new(AtomicI64::new(at)))
    }

    fn set(&self, at: i64) {
        self.0.store(at, Ordering::SeqCst);
    }

    fn reader(&self) -> Box<dyn Fn() -> i64 + Send + Sync> {
        let inner = self.0.clone();
        Box::new(move || inner.load(Ordering::SeqCst))
    }
}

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

/// A worker whose `watch_refresh` is driven by `refresh`.
fn worker(
    clock: &Clock,
    owner: &str,
    port: Arc<dyn MetadataPort>,
    service: std::sync::Arc<memory_domain::service::MemoryService>,
    refresh: impl Fn(i64) -> Result<MaintenanceOutcome, MemoryError> + Send + Sync + 'static,
) -> Worker {
    Worker::new(
        owner,
        JobStore::new(scope(), port),
        Maintenance::with_clock(service, clock.reader()).with_refresh(refresh),
        clock.reader(),
    )
}

/// (a) The schedule trigger: a submitted `watch_refresh` runs, completes, and
/// records its checkpoint so a restart resumes instead of repeating work.
#[test]
fn a_schedule_trigger_completes_and_records_its_checkpoint() {
    let clock = Clock::new(100);
    let port: Arc<dyn MetadataPort> = Arc::new(InMemoryMetadata::default());
    let service = std::sync::Arc::new(memory_domain::service::MemoryService::new());
    let worker = worker(&clock, "w1", port, service, |now| {
        Ok(MaintenanceOutcome {
            summary: format!("refreshed at {now}"),
            touched: 1,
            checkpoint: Some(now.to_string()),
        })
    });
    let id = worker
        .submit("tenant-w", JobKind::WatchRefresh, "nightly")
        .expect("submit");
    let report = worker.run_once().expect("pass");
    assert_eq!(report.completed, 1);
    assert_eq!(report.retried, 0);
    let job = worker.job(&id).expect("job");
    assert_eq!(job.status, JobStatus::Succeeded);
    assert!(job.checkpoint.is_some());
}

/// (b) A failed refresh is rescheduled with a backoff and reported with its
/// error code — never swallowed, never a silent no-op.
#[test]
fn a_failed_refresh_is_rescheduled_and_reported() {
    let clock = Clock::new(100);
    let port: Arc<dyn MetadataPort> = Arc::new(InMemoryMetadata::default());
    let service = std::sync::Arc::new(memory_domain::service::MemoryService::new());
    let worker = worker(&clock, "w1", port, service, |_now| {
        Err(MemoryError::CapabilityUnavailable {
            capability: "source unavailable".to_string(),
        })
    });
    let id = worker
        .submit("tenant-w", JobKind::WatchRefresh, "nightly")
        .expect("submit");
    let report = worker.run_once().expect("the pass itself succeeds");
    assert_eq!(report.completed, 0);
    assert_eq!(report.retried, 1);
    assert_eq!(report.failures.len(), 1);
    assert_eq!(report.failures[0].code, "CAPABILITY_UNAVAILABLE");
    let job = worker.job(&id).expect("job");
    assert_eq!(job.status, JobStatus::RetryScheduled);
    assert!(
        job.next_attempt_at.is_some(),
        "a backoff instant is scheduled"
    );
}

/// (c) Durable resume: a worker that claims a `watch_refresh` and dies leaves
/// its lease behind; when the lease lapses a second worker takes it over and
/// completes the job without losing it.
#[test]
fn a_dying_worker_lease_lapses_and_a_second_worker_resumes() {
    let clock = Clock::new(100);
    let port: Arc<dyn MetadataPort> = Arc::new(InMemoryMetadata::default());
    let service = std::sync::Arc::new(memory_domain::service::MemoryService::new());

    // The first worker claims the job and then dies before executing it.
    let worker1 = worker(&clock, "w1", port.clone(), service.clone(), |_now| {
        Ok(MaintenanceOutcome {
            summary: "ok".into(),
            touched: 1,
            checkpoint: Some("cp".into()),
        })
    });
    let id = worker1
        .submit("tenant-w", JobKind::WatchRefresh, "nightly")
        .expect("submit");
    let lease = worker1.claim(&id, 100).expect("lease");
    assert_eq!(lease.owner, "w1");
    drop(worker1);

    // The lease lapses (60s) and a second worker resumes.
    clock.set(200);
    let worker2 = worker(&clock, "w2", port.clone(), service.clone(), |_now| {
        Ok(MaintenanceOutcome {
            summary: "ok".into(),
            touched: 1,
            checkpoint: Some("cp".into()),
        })
    });
    let loaded = worker2.recover().expect("recover");
    assert_eq!(loaded, 1);
    let job = worker2.job(&id).expect("job");
    assert_eq!(job.status, JobStatus::Running);
    assert_eq!(job.lease.as_ref().map(|l| l.owner.as_str()), Some("w1"));

    let report = worker2.run_once().expect("pass");
    assert_eq!(report.completed, 1);
    let job = worker2.job(&id).expect("job");
    assert_eq!(job.status, JobStatus::Succeeded);
    // The lease was released on completion; the fact that the job went from a
    // live `w1` lease to `Succeeded` (with `w1` already dropped) is the proof
    // a second worker took the lapsed lease and resumed the work.
    assert_eq!(job.lease, None);
    assert_eq!(job.checkpoint.as_deref(), Some("cp"));
}

/// (d) A `watch_refresh` offered by a worker whose runner is not wired is a
/// loud `CAPABILITY_UNAVAILABLE` refusal — the availability gate is honest.
#[test]
fn an_unwired_watch_refresh_is_a_loud_refusal() {
    let clock = Clock::new(100);
    let port: Arc<dyn MetadataPort> = Arc::new(InMemoryMetadata::default());
    let service = std::sync::Arc::new(memory_domain::service::MemoryService::new());
    // No `with_refresh`: the capability is not offered.
    let maintenance = Maintenance::with_clock(service, clock.reader());
    assert!(!maintenance.available(JobKind::WatchRefresh));
    let worker = Worker::new(
        "w1",
        JobStore::new(scope(), port),
        maintenance,
        clock.reader(),
    );
    let id = worker
        .submit("tenant-w", JobKind::WatchRefresh, "nightly")
        .expect("submit");
    let report = worker.run_once().expect("the pass itself succeeds");
    assert_eq!(report.completed, 0);
    assert_eq!(report.retried, 1);
    assert_eq!(report.failures.len(), 1);
    assert_eq!(report.failures[0].code, "CAPABILITY_UNAVAILABLE");
    let job = worker.job(&id).expect("job");
    assert_eq!(job.status, JobStatus::RetryScheduled);
}
