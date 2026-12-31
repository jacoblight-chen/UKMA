//! Durable maintenance worker (ADR-066, M9-S05).
//!
//! The memory domain already models the queue faithfully — `Scheduler` carries
//! a tenant partition, an idempotency key, a lease with a fencing token, a retry
//! budget with backoff, a dead-letter state and a checkpoint — but nothing drove
//! it and nothing persisted it. This crate is the driver:
//!
//! - `JobStore` makes the queue durable through a `MetadataPort`;
//! - `Worker` leases due jobs, runs them, and completes or fails them with a
//!   checkpoint, so a restart resumes instead of repeating work;
//! - `Maintenance` maps each of the ten registered `JobKind`s onto the domain.
//!   A kind whose algorithm does not exist yet is reported as
//!   `CAPABILITY_UNAVAILABLE`, never as a successful no-op (INV-06).

pub mod backup;

pub use memory_domain::domain::MemoryError;

use std::sync::{Arc, Mutex};

use memory_domain::domain::Result;
use memory_domain::jobs::{Job, JobKind, JobStatus, Lease, Scheduler, MAX_ATTEMPTS};
use memory_domain::service::MemoryService;
use serde::{Deserialize, Serialize};
use storage_ports::{MetadataPort, OutboxEvent, OutboxPort};
use ukma_contracts::ScopeRef;

/// Key prefix for job records.
const JOB_PREFIX: &str = "job/";

/// What one maintenance run did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MaintenanceOutcome {
    /// Human-readable summary of what happened.
    pub summary: String,
    /// Items touched (purged, rebuilt, scanned).
    pub touched: u64,
    /// Where the next run should resume.
    pub checkpoint: Option<String>,
}

/// The ten maintenance actions.
///
/// `available` is the honesty gate: a kind whose algorithm is not implemented
/// still gets a runner, and that runner fails loudly.
pub struct Maintenance {
    service: Arc<MemoryService>,
    now: Box<dyn Fn() -> i64 + Send + Sync>,
    /// The ADR-084 deployment seam: a `watch_refresh` runner wired to the
    /// deployment's document service. The worker has no document port, so the
    /// wiring is offered by the deployment.
    refresh: Option<Box<dyn Fn(i64) -> Result<MaintenanceOutcome> + Send + Sync>>,
}

impl Maintenance {
    /// Build the runner over a memory service with the real clock.
    pub fn new(service: Arc<MemoryService>) -> Self {
        Self::with_clock(
            service,
            Box::new(|| {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|elapsed| elapsed.as_secs() as i64)
                    .unwrap_or(0)
            }),
        )
    }

    /// Build the runner with an explicit clock (tests, replays).
    pub fn with_clock(
        service: Arc<MemoryService>,
        now: Box<dyn Fn() -> i64 + Send + Sync>,
    ) -> Self {
        Self {
            service,
            now,
            refresh: None,
        }
    }

    /// Offer a `watch_refresh` runner (the ADR-084 deployment seam).
    pub fn with_refresh(
        mut self,
        refresh: impl Fn(i64) -> Result<MaintenanceOutcome> + Send + Sync + 'static,
    ) -> Self {
        self.refresh = Some(Box::new(refresh));
        self
    }

    /// Whether this build can actually run `kind`.
    ///
    /// Delegated to the domain: the algorithms live with the state they read, so
    /// the answer cannot drift from what `run` does. Availability is a fact about
    /// the wired service (its injected ports), not the kind in general (INV-06).
    /// `watch_refresh` is the exception: its runner is offered by the deployment,
    /// so the answer is a fact about this wiring.
    pub fn available(&self, kind: JobKind) -> bool {
        match kind {
            JobKind::WatchRefresh => self.refresh.is_some(),
            _ => self.service.maintenance_available(kind),
        }
    }

    /// Run one job kind.
    ///
    /// The algorithms are idempotent, so a checkpoint records what happened
    /// rather than gating what may happen next: a retry re-runs the same kind
    /// from the same canonical state and reaches the same answer.
    pub fn run(&self, kind: JobKind, _checkpoint: Option<&str>) -> Result<MaintenanceOutcome> {
        if let JobKind::WatchRefresh = kind {
            return match &self.refresh {
                Some(refresh) => refresh((self.now)()),
                None => Err(MemoryError::CapabilityUnavailable {
                    capability: "no watch refresh runner is wired in this build".to_string(),
                }),
            };
        }
        let report = self.service.run_maintenance(kind, (self.now)())?;
        Ok(MaintenanceOutcome {
            summary: report.summary,
            touched: report.touched,
            checkpoint: report.checkpoint,
        })
    }
}

/// Durable job queue over a metadata port.
pub struct JobStore {
    scope: ScopeRef,
    port: Arc<dyn MetadataPort>,
}

impl JobStore {
    /// Create a store for one scope.
    pub fn new(scope: ScopeRef, port: Arc<dyn MetadataPort>) -> Self {
        Self { scope, port }
    }

    /// Persist one job.
    pub fn put(&self, job: &Job) -> Result<()> {
        let value = serde_json::to_value(job).map_err(|error| MemoryError::InvalidArgument {
            field: "job".to_string(),
            reason: format!("cannot serialize: {error}"),
        })?;
        self.port
            .put_cas(&self.scope, &format!("{JOB_PREFIX}{}", job.id), value, None)
            .map_err(|error| MemoryError::InvalidArgument {
                field: "job".to_string(),
                reason: format!("cannot persist: {error}"),
            })?;
        Ok(())
    }

    /// Load every persisted job into a scheduler.
    ///
    /// The queue is the durable record: attempts, checkpoints and dead-letter
    /// state survive a restart exactly as they were written.
    pub fn load_into(&self, scheduler: &mut Scheduler) -> Result<usize> {
        let mut cursor: Option<String> = None;
        let mut loaded = 0usize;
        loop {
            let (batch, next) = self
                .port
                .list(&self.scope, JOB_PREFIX, 200, cursor.as_deref())
                .map_err(|error| MemoryError::InvalidArgument {
                    field: "job".to_string(),
                    reason: format!("cannot list: {error}"),
                })?;
            for entry in batch {
                match serde_json::from_value::<Job>(entry.value) {
                    Ok(job) => {
                        scheduler.restore(job);
                        loaded += 1;
                    }
                    Err(error) => {
                        return Err(MemoryError::InvalidArgument {
                            field: "job".to_string(),
                            reason: format!("{}: {error}", entry.key),
                        })
                    }
                }
            }
            cursor = next;
            if cursor.is_none() {
                break;
            }
        }
        Ok(loaded)
    }
}

/// A job that failed during a pass.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobFailure {
    /// The job that failed.
    pub job_id: String,
    /// Job kind token.
    pub kind: String,
    /// Registered error code.
    pub code: String,
    /// Safe message.
    pub message: String,
}

/// One worker's report for a single pass.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PassReport {
    /// Jobs leased and completed.
    pub completed: usize,
    /// Jobs that failed and were rescheduled.
    pub retried: usize,
    /// Jobs that exhausted their retry budget.
    pub dead_lettered: usize,
    /// Jobs skipped because another worker holds a live lease.
    pub busy: usize,
    /// Ids of the jobs that were touched, in order.
    pub jobs: Vec<String>,
    /// Jobs that failed, with the reason. A failed job never aborts the pass:
    /// one unavailable algorithm must not starve the other nine.
    pub failures: Vec<JobFailure>,
}

/// A bounded worker over the durable queue.
pub struct Worker {
    owner: String,
    scheduler: Mutex<Scheduler>,
    store: JobStore,
    maintenance: Maintenance,
    now: Box<dyn Fn() -> i64 + Send + Sync>,
}

impl Worker {
    /// Create a worker.
    pub fn new(
        owner: impl Into<String>,
        store: JobStore,
        maintenance: Maintenance,
        now: Box<dyn Fn() -> i64 + Send + Sync>,
    ) -> Self {
        Self {
            owner: owner.into(),
            scheduler: Mutex::new(Scheduler::new()),
            store,
            maintenance,
            now,
        }
    }

    /// Load the durable queue. Call once before the first pass.
    pub fn recover(&self) -> Result<usize> {
        let mut scheduler = ukma_types::lock::lock_recover(&self.scheduler);
        let loaded = self.store.load_into(&mut scheduler)?;
        Ok(loaded)
    }

    /// Leased attempts allowed per pass.
    pub const MAX_PER_PASS: usize = 8;

    /// Submit a job and persist it.
    pub fn submit(&self, tenant_id: &str, kind: JobKind, key: &str) -> Result<String> {
        let mut scheduler = ukma_types::lock::lock_recover(&self.scheduler);
        let id = scheduler.submit(tenant_id, kind, key)?.id.clone();
        let job = scheduler.job(&id).expect("just submitted").clone();
        drop(scheduler);
        self.store.put(&job)?;
        Ok(id)
    }

    /// Jobs of one tenant, oldest first.
    pub fn jobs_of(&self, tenant_id: &str) -> Vec<Job> {
        let scheduler = ukma_types::lock::lock_recover(&self.scheduler);
        let mut jobs: Vec<Job> = scheduler
            .tenant_jobs(tenant_id)
            .into_iter()
            .cloned()
            .collect();
        jobs.sort_by(|left, right| left.id.cmp(&right.id));
        jobs
    }

    /// One job by id.
    pub fn job(&self, id: &str) -> Option<Job> {
        let scheduler = ukma_types::lock::lock_recover(&self.scheduler);
        scheduler.job(id).cloned()
    }

    /// Run one pass: lease every runnable job, up to `MAX_PER_PASS`.
    ///
    /// The pass re-reads the durable queue first. Acting on in-memory state
    /// alone would let two workers run the same job after one of them claimed
    /// it, which is exactly what the lease is for.
    pub fn run_once(&self) -> Result<PassReport> {
        self.recover()?;
        let now = (self.now)();
        let candidates: Vec<String> = {
            let scheduler = ukma_types::lock::lock_recover(&self.scheduler);
            let mut jobs: Vec<&Job> = scheduler
                .jobs()
                .filter(|job| Self::runnable(job, now))
                .collect();
            jobs.sort_by(|left, right| left.id.cmp(&right.id));
            jobs.into_iter()
                .take(Self::MAX_PER_PASS)
                .map(|job| job.id.clone())
                .collect()
        };
        let mut report = PassReport::default();
        for id in candidates {
            match self.claim(&id, now) {
                Ok(lease) => {
                    report.jobs.push(id.clone());
                    self.execute(&id, &lease, now, &mut report)?;
                }
                Err(MemoryError::ResourceExhausted { .. }) => report.busy += 1,
                Err(error) => return Err(error),
            }
        }
        Ok(report)
    }

    /// Lease a job and persist the lease immediately.
    ///
    /// Persisting the lease is what makes the exclusion real: a second worker
    /// reads the queue, sees a live lease and backs off. A worker that dies
    /// leaves its lease behind, and it lapses on schedule.
    pub fn claim(&self, job_id: &str, now: i64) -> Result<Lease> {
        let (lease, job) = {
            let mut scheduler = ukma_types::lock::lock_recover(&self.scheduler);
            let lease = scheduler.lease(job_id, &self.owner, now)?;
            let job = scheduler.job(job_id).expect("leased job exists").clone();
            (lease, job)
        };
        self.store.put(&job)?;
        Ok(lease)
    }

    fn execute(&self, id: &str, lease: &Lease, now: i64, report: &mut PassReport) -> Result<()> {
        let (kind, checkpoint) = {
            let scheduler = ukma_types::lock::lock_recover(&self.scheduler);
            let job = scheduler.job(id).expect("leased job exists");
            (job.kind, job.checkpoint.clone())
        };
        match self.maintenance.run(kind, checkpoint.as_deref()) {
            Ok(outcome) => {
                let mut scheduler = ukma_types::lock::lock_recover(&self.scheduler);
                scheduler.complete(id, lease, outcome.checkpoint)?;
                let job = scheduler.job(id).expect("completed job").clone();
                drop(scheduler);
                self.store.put(&job)?;
                report.completed += 1;
                Ok(())
            }
            Err(error) => {
                let mut scheduler = ukma_types::lock::lock_recover(&self.scheduler);
                let status = scheduler.fail(id, lease, &error.to_string(), now)?;
                let job = scheduler.job(id).expect("failed job").clone();
                drop(scheduler);
                self.store.put(&job)?;
                match status {
                    JobStatus::DeadLettered => report.dead_lettered += 1,
                    _ => report.retried += 1,
                }
                // A failed job is reported in the pass, never swallowed, and
                // never aborts the other jobs in the same pass.
                report.failures.push(JobFailure {
                    job_id: id.to_string(),
                    kind: kind.as_str().to_string(),
                    code: error.code().to_string(),
                    message: error.to_string(),
                });
                Ok(())
            }
        }
    }

    /// A job is runnable when it may be attempted now.
    fn runnable(job: &Job, now: i64) -> bool {
        match job.status {
            JobStatus::Succeeded | JobStatus::DeadLettered => false,
            JobStatus::Running => job
                .lease
                .as_ref()
                .map(|lease| lease.expires_at <= now)
                .unwrap_or(true),
            JobStatus::RetryScheduled | JobStatus::Pending => {
                job.next_attempt_at.map(|at| at <= now).unwrap_or(true)
            }
        }
    }

    /// Attempts left for a job before dead-lettering.
    pub fn attempts_left(job: &Job) -> u32 {
        MAX_ATTEMPTS.saturating_sub(job.attempts)
    }

    /// The owner id this worker leases under.
    pub fn owner(&self) -> &str {
        &self.owner
    }
}

/// The durable outbox drain (M9-S05, ADR-066).
///
/// The memory domain records domain events on the durable outbox; this is the
/// consumer side that moves them from *pending* to *projected*. For one pass it
/// reads every pending event for a consumer, hands each to a projector, and
/// either `ack`s (projected) or `dead_letter`s (projector refused). Because the
/// outbox is at-least-once with `(event_id, consumer)` dedup, a crash between
/// projection and `ack` re-delivers the event on the next pass; a projector
/// therefore must be idempotent in `event_id`.
pub struct OutboxDrain {
    scope: ScopeRef,
    consumer: String,
    port: std::sync::Arc<dyn OutboxPort>,
}

/// What one drain pass delivered.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DrainReport {
    /// Events projected and acked.
    pub delivered: usize,
    /// Events the projector refused (dead-lettered).
    pub dead_lettered: usize,
    /// The event ids projected, in order.
    pub event_ids: Vec<String>,
}

impl OutboxDrain {
    /// Build a drain for one scope and consumer name.
    pub fn new(
        scope: ScopeRef,
        consumer: impl Into<String>,
        port: std::sync::Arc<dyn OutboxPort>,
    ) -> Self {
        Self {
            scope,
            consumer: consumer.into(),
            port,
        }
    }

    /// The consumer name this drain projects under.
    pub fn consumer(&self) -> &str {
        &self.consumer
    }

    /// Run one drain pass with the given projector.
    ///
    /// `project` is invoked per pending event; a `Result::Err` dead-letters the
    /// event (with the message as the reason) and does not abort the pass.
    pub fn run_once(&self, project: &dyn Fn(&OutboxEvent) -> Result<()>) -> Result<DrainReport> {
        let fail = |what: &str, error: storage_ports::StorageError| MemoryError::InvalidArgument {
            field: "outbox".to_string(),
            reason: format!("{what}: {error}"),
        };
        let pending = self
            .port
            .pending(&self.scope, &self.consumer, 200)
            .map_err(|error| fail("pending", error))?;
        let mut report = DrainReport::default();
        for event in pending {
            match project(&event) {
                Ok(()) => {
                    self.port
                        .ack(&self.scope, &self.consumer, &event.event_id)
                        .map_err(|error| fail("ack", error))?;
                    report.event_ids.push(event.event_id);
                    report.delivered += 1;
                }
                Err(error) => {
                    self.port
                        .dead_letter(
                            &self.scope,
                            &self.consumer,
                            &event.event_id,
                            &error.to_string(),
                        )
                        .map_err(|error| fail("dead_letter", error))?;
                    report.dead_lettered += 1;
                }
            }
        }
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use memory_domain::service::PackCompleted;
    use std::sync::atomic::{AtomicI64, Ordering};
    use storage_ports::testing::{InMemoryMetadata, InMemoryOutbox};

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

    fn worker(clock: &Clock, owner: &str, port: Arc<dyn MetadataPort>) -> Worker {
        let service = Arc::new(MemoryService::new());
        Worker::new(
            owner,
            JobStore::new(scope(), port),
            Maintenance::new(service),
            clock.reader(),
        )
    }

    #[test]
    fn a_completed_job_records_its_checkpoint() {
        let clock = Clock::new(100);
        let port: Arc<dyn MetadataPort> = Arc::new(InMemoryMetadata::default());
        let worker = worker(&clock, "w1", port);
        let id = worker
            .submit("tenant-w", JobKind::TtlSweep, "nightly")
            .expect("submit");
        let report = worker.run_once().expect("pass");
        assert_eq!(report.completed, 1);
        let job = worker.job(&id).expect("job");
        assert_eq!(job.status, JobStatus::Succeeded);
        assert!(job.checkpoint.is_some());
    }

    #[test]
    fn a_job_whose_algorithm_is_missing_is_reported_not_ignored() {
        let clock = Clock::new(100);
        let port: Arc<dyn MetadataPort> = Arc::new(InMemoryMetadata::default());
        let worker = worker(&clock, "w1", port);
        let id = worker
            .submit("tenant-w", JobKind::TranslationCacheWarm, "nightly")
            .expect("submit");
        let report = worker.run_once().expect("the pass itself succeeds");
        assert_eq!(report.completed, 0);
        assert_eq!(report.retried, 1);
        assert_eq!(report.failures.len(), 1);
        assert_eq!(report.failures[0].job_id, id);
        assert_eq!(report.failures[0].code, "CAPABILITY_UNAVAILABLE");
        let job = worker.job(&id).expect("job");
        assert_eq!(job.status, JobStatus::RetryScheduled);
        assert!(
            job.last_error
                .as_deref()
                .unwrap_or_default()
                .contains("TranslationCachePort"),
            "{:?}",
            job.last_error
        );
    }

    #[test]
    fn retries_back_off_and_then_dead_letter() {
        let clock = Clock::new(100);
        let port: Arc<dyn MetadataPort> = Arc::new(InMemoryMetadata::default());
        let worker = worker(&clock, "w1", port);
        let id = worker
            .submit("tenant-w", JobKind::Consolidation, "loop")
            .expect("submit");
        let mut now = 100;
        for attempt in 1..=MAX_ATTEMPTS {
            clock.set(now);
            let _ = worker.run_once();
            let job = worker.job(&id).expect("job");
            if attempt < MAX_ATTEMPTS {
                assert_eq!(job.status, JobStatus::RetryScheduled, "attempt {attempt}");
                assert_eq!(job.attempts, attempt);
                now = job.next_attempt_at.expect("backoff");
            } else {
                assert_eq!(job.status, JobStatus::DeadLettered);
                assert_eq!(job.attempts, MAX_ATTEMPTS);
            }
        }
        // A dead-lettered job is never leased again.
        clock.set(now + 10_000);
        let report = worker.run_once().expect("pass");
        assert_eq!(report.completed, 0);
        assert_eq!(
            worker.job(&id).expect("job").status,
            JobStatus::DeadLettered
        );
    }

    #[test]
    fn the_queue_survives_a_restart() {
        let clock = Clock::new(100);
        let port: Arc<dyn MetadataPort> = Arc::new(InMemoryMetadata::default());
        let id = {
            let worker = worker(&clock, "w1", port.clone());
            let id = worker
                .submit("tenant-w", JobKind::Consolidation, "loop")
                .expect("submit");
            let _ = worker.run_once();
            id
        };
        let restarted = worker(&clock, "w2", port);
        assert_eq!(restarted.recover().expect("recover"), 1);
        let job = restarted.job(&id).expect("job restored");
        assert_eq!(job.attempts, 1, "attempts survive the restart");
        assert!(job.last_error.is_some());
    }

    #[test]
    fn a_live_lease_excludes_another_worker() {
        let clock = Clock::new(100);
        let port: Arc<dyn MetadataPort> = Arc::new(InMemoryMetadata::default());
        let first = worker(&clock, "w1", port.clone());
        let second = worker(&clock, "w2", port);
        let id = first
            .submit("tenant-w", JobKind::TtlSweep, "nightly")
            .expect("submit");
        second.recover().expect("recover");
        // Give the first worker a live, *persisted* lease without running it.
        first.claim(&id, 100).expect("first worker claims");
        let report = second.run_once().expect("pass");
        assert_eq!(report.completed, 0, "a live lease is not a candidate");
        assert!(report.jobs.is_empty());
        // Once the lease lapses the job is runnable again.
        clock.set(100 + memory_domain::jobs::LEASE_SECONDS + 1);
        let report = second.run_once().expect("pass");
        assert_eq!(report.completed, 1);
    }

    #[test]
    fn jobs_are_partitioned_by_tenant() {
        let clock = Clock::new(100);
        let port: Arc<dyn MetadataPort> = Arc::new(InMemoryMetadata::default());
        let worker = worker(&clock, "w1", port);
        worker
            .submit("tenant-w", JobKind::TtlSweep, "a")
            .expect("submit");
        worker
            .submit("tenant-other", JobKind::TtlSweep, "a")
            .expect("submit");
        assert_eq!(worker.jobs_of("tenant-w").len(), 1);
        assert_eq!(worker.jobs_of("tenant-other").len(), 1);
    }

    #[test]
    fn submitting_the_same_key_twice_reuses_the_job() {
        let clock = Clock::new(100);
        let port: Arc<dyn MetadataPort> = Arc::new(InMemoryMetadata::default());
        let worker = worker(&clock, "w1", port);
        let first = worker
            .submit("tenant-w", JobKind::TtlSweep, "nightly")
            .expect("submit");
        let second = worker
            .submit("tenant-w", JobKind::TtlSweep, "nightly")
            .expect("submit");
        assert_eq!(first, second);
    }

    #[test]
    fn the_index_rebuild_runner_publishes_a_generation() {
        let service = Arc::new(MemoryService::new());
        let maintenance = Maintenance::new(service);
        let outcome = maintenance
            .run(JobKind::IndexRebuild, None)
            .expect("rebuild");
        // `touched` counts records, so an empty store legitimately reports 0;
        // the checkpoint is what proves a generation was published.
        assert_eq!(outcome.touched, 0, "the store is empty: {outcome:?}");
        assert!(outcome
            .checkpoint
            .as_deref()
            .unwrap_or_default()
            .starts_with("index_generation:"));
    }

    #[test]
    fn only_implemented_kinds_are_available() {
        let maintenance = Maintenance::new(Arc::new(MemoryService::new()));
        for kind in JobKind::ALL {
            let available = maintenance.available(kind);
            let result = maintenance.run(kind, None);
            assert_eq!(
                available,
                result.is_ok(),
                "{} availability must match its runner",
                kind.as_str()
            );
        }
    }

    /// Wiring a consolidation port flips the `consolidation` job from
    /// unavailable to runnable (ADR-065); the runner and the gate agree.
    #[test]
    fn wiring_a_consolidation_port_makes_the_job_available() {
        struct Stub;
        impl memory_domain::service::ConsolidationPort for Stub {
            fn consolidate(
                &self,
                _candidates: &[memory_domain::service::ConsolidationCandidate],
                _now: i64,
            ) -> Result<u64> {
                Ok(2)
            }
        }
        let service = Arc::new(MemoryService::new().with_consolidation(Arc::new(Stub)));
        let maintenance = Maintenance::new(service);
        assert!(
            !Maintenance::new(Arc::new(MemoryService::new())).available(JobKind::Consolidation),
            "no port -> unavailable"
        );
        assert!(
            maintenance.available(JobKind::Consolidation),
            "port wired -> available"
        );
        let outcome = maintenance
            .run(JobKind::Consolidation, None)
            .expect("runs when the port is wired");
        assert_eq!(outcome.touched, 2);
    }

    /// A `MemoryService` wired to a durable outbox publishes its events, and an
    /// `OutboxDrain` projects them at-least-once with per-consumer dedup.
    #[test]
    fn a_wired_service_publishes_and_the_drain_projects_it() {
        let scope = scope();
        let concrete = Arc::new(InMemoryOutbox::new());
        let outbox: Arc<dyn OutboxPort> = concrete.clone();
        let service = MemoryService::new().with_outbox(outbox.clone(), scope.clone());
        assert!(service.is_evented());
        let digest = "a".repeat(64);
        service
            .emit_pack_completed(&PackCompleted {
                pack_id: "pack-1",
                kind: "full",
                direction: "export",
                entries: 3,
                digest: &digest,
                encrypted: false,
                revision: 7,
            })
            .expect("the wired outbox enqueues the event");
        assert_eq!(concrete.len(&scope), 1, "the mutation is published");

        let drain = OutboxDrain::new(scope.clone(), "audit-test", outbox.clone());
        let report = drain.run_once(&|_event| Ok(())).expect("drain");
        assert_eq!(report.delivered, 1, "the event is projected");
        assert_eq!(report.dead_lettered, 0);
        // A second pass for the same consumer re-delivers nothing.
        let again = drain.run_once(&|_event| Ok(())).expect("drain");
        assert_eq!(again.delivered, 0, "acked events are deduplicated");
    }

    /// A projector that refuses an event dead-letters it rather than dropping it.
    #[test]
    fn a_refusing_projector_dead_letters_the_event() {
        let scope = scope();
        let concrete = Arc::new(InMemoryOutbox::new());
        let outbox: Arc<dyn OutboxPort> = concrete.clone();
        let service = MemoryService::new().with_outbox(outbox.clone(), scope.clone());
        let digest = "b".repeat(64);
        service
            .emit_pack_completed(&PackCompleted {
                pack_id: "pack-2",
                kind: "full",
                direction: "import",
                entries: 1,
                digest: &digest,
                encrypted: true,
                revision: 8,
            })
            .expect("the wired outbox enqueues the event");
        let drain = OutboxDrain::new(scope.clone(), "audit-test", outbox.clone());
        let report = drain
            .run_once(&|_event| {
                Err(MemoryError::InvalidArgument {
                    field: "payload".to_string(),
                    reason: "refused".to_string(),
                })
            })
            .expect("drain");
        assert_eq!(report.delivered, 0);
        assert_eq!(report.dead_lettered, 1);
        let dead = outbox
            .dead_letters(&scope, "audit-test")
            .expect("dead letters");
        assert_eq!(dead.len(), 1);
    }
}
