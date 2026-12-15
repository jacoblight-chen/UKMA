//! The durable-queue resume contract (ADR-066, M9-S05) at the worker boundary.
//!
//! The domain models the queue; these tests drive the *driver* and pin the
//! guarantees an operator relies on when a worker process dies:
//!
//! 1. A completed job's checkpoint is the durable record of what happened, and
//!    a restarted worker never repeats a completed job.
//! 2. A worker that dies between lease and completion leaves a persisted lease;
//!    when it lapses, the next worker finishes the job exactly once.
//! 3. An outbox projection that crashes between *projection* and *ack* is
//!    re-delivered on the next pass (at-least-once), and the projector's
//!    `(event_id)` idempotency is what makes the redelivery safe.

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use memory_domain::jobs::{JobKind, JobStatus};
use storage_ports::testing::InMemoryOutbox;
use storage_ports::{MetadataPort, OutboxEvent, OutboxPort, StorageError};
use ukma_contracts::ScopeRef;
use ukma_worker::{JobStore, Maintenance, MemoryError, OutboxDrain, Worker};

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
    let service = Arc::new(memory_domain::service::MemoryService::new());
    Worker::new(
        owner,
        JobStore::new(scope(), port),
        Maintenance::with_clock(service, clock.reader()),
        clock.reader(),
    )
}

/// (1) A completed job's checkpoint is durable, and a restarted worker does not
/// repeat the work: `Succeeded` is never a candidate, before or after restart.
#[test]
fn a_completed_job_is_never_repeated_after_a_restart() {
    let clock = Clock::new(100);
    let port: Arc<dyn MetadataPort> = Arc::new(storage_ports::testing::InMemoryMetadata::default());
    let id = {
        let worker = worker(&clock, "w1", port.clone());
        let id = worker
            .submit("tenant-w", JobKind::IndexRebuild, "rebuild")
            .expect("submit");
        let report = worker.run_once().expect("pass");
        assert_eq!(report.completed, 1);
        id
    };

    // The restart: a fresh worker over the same durable queue.
    let restarted = worker(&clock, "w2", port.clone());
    assert_eq!(restarted.recover().expect("recover"), 1);
    let job = restarted.job(&id).expect("job restored");
    assert_eq!(job.status, JobStatus::Succeeded);
    let checkpoint = job.checkpoint.clone().expect("the checkpoint is durable");
    assert!(
        checkpoint.starts_with("index_generation:"),
        "the checkpoint names what the run published: {checkpoint}"
    );

    // Even a day later, the completed job is not a candidate again.
    clock.set(100 + 86_400);
    let report = restarted.run_once().expect("pass");
    assert_eq!(
        report.completed, 0,
        "a completed job is never repeated: {:?}",
        report
    );
    assert_eq!(
        restarted.job(&id).expect("job").checkpoint.as_deref(),
        Some(checkpoint.as_str()),
        "the restart did not rewrite the checkpoint"
    );
}

/// (2) A worker that claims a job and dies (before executing it) leaves its
/// lease on durable storage; while the lease is live nobody else runs the job,
/// and once it lapses the next worker finishes it exactly once.
#[test]
fn a_crash_before_completion_resumes_exactly_once() {
    let clock = Clock::new(100);
    let port: Arc<dyn MetadataPort> = Arc::new(storage_ports::testing::InMemoryMetadata::default());

    // w1 claims the job and the process dies before `execute` runs.
    let id = {
        let worker = worker(&clock, "w1", port.clone());
        let id = worker
            .submit("tenant-w", JobKind::TtlSweep, "nightly")
            .expect("submit");
        let lease = worker.claim(&id, 100).expect("lease");
        assert_eq!(lease.owner, "w1");
        drop(worker);
        id
    };

    // The lease was persisted with the job: a restart reads `Running` under a
    // live `w1` lease and does not run it.
    clock.set(150);
    let w2 = worker(&clock, "w2", port.clone());
    assert_eq!(w2.recover().expect("recover"), 1);
    let report = w2.run_once().expect("pass");
    assert_eq!(
        report.completed, 0,
        "a live lease from the dead worker is not a candidate"
    );

    // The lease lapses; w2 takes the lapsed lease and finishes the work.
    clock.set(100 + memory_domain::jobs::LEASE_SECONDS + 1);
    let report = w2.run_once().expect("pass");
    assert_eq!(report.completed, 1, "the lapsed job runs exactly once");
    let job = w2.job(&id).expect("job");
    assert_eq!(job.status, JobStatus::Succeeded);
    assert!(
        job.checkpoint.is_some(),
        "the resumed run recorded its checkpoint"
    );
    assert_eq!(job.lease, None, "completion released the lease");

    // And the work is never repeated after the resume.
    let report = w2.run_once().expect("pass");
    assert_eq!(report.completed, 0, "the resumed job does not run twice");
}

/// An outbox whose first `ack` fails — the crash-window simulator. The event
/// was already *projected* (the projector ran) but never *acked*: the exact
/// window the at-least-once contract describes.
struct FlakyAckOutbox {
    inner: Arc<InMemoryOutbox>,
    state: Arc<Mutex<FlakyState>>,
}

#[derive(Default)]
struct FlakyState {
    ack_attempts: usize,
    fail_first_ack: bool,
}

impl FlakyAckOutbox {
    fn new(fail_first_ack: bool) -> (Arc<Self>, Arc<Mutex<FlakyState>>) {
        let state = Arc::new(Mutex::new(FlakyState {
            ack_attempts: 0,
            fail_first_ack,
        }));
        let wrapper = Arc::new(Self {
            inner: Arc::new(InMemoryOutbox::new()),
            state: state.clone(),
        });
        (wrapper, state)
    }
}

impl OutboxPort for FlakyAckOutbox {
    fn enqueue(&self, scope: &ScopeRef, event: OutboxEvent) -> storage_ports::PortResult<()> {
        self.inner.enqueue(scope, event)
    }

    fn pending(
        &self,
        scope: &ScopeRef,
        consumer: &str,
        limit: usize,
    ) -> storage_ports::PortResult<Vec<OutboxEvent>> {
        self.inner.pending(scope, consumer, limit)
    }

    fn ack(
        &self,
        scope: &ScopeRef,
        consumer: &str,
        event_id: &str,
    ) -> storage_ports::PortResult<()> {
        let mut state = self.state.lock().expect("state");
        state.ack_attempts += 1;
        if state.fail_first_ack && state.ack_attempts == 1 {
            return Err(StorageError::Internal(
                "simulated crash before the ack landed".into(),
            ));
        }
        self.inner.ack(scope, consumer, event_id)
    }

    fn dead_letter(
        &self,
        scope: &ScopeRef,
        consumer: &str,
        event_id: &str,
        reason: &str,
    ) -> storage_ports::PortResult<()> {
        self.inner.dead_letter(scope, consumer, event_id, reason)
    }

    fn dead_letters(
        &self,
        scope: &ScopeRef,
        consumer: &str,
    ) -> storage_ports::PortResult<Vec<String>> {
        self.inner.dead_letters(scope, consumer)
    }
}

/// (3) The resume contract of the outbox drain: a crash between projection and
/// ack re-delivers the event on the next pass — the projector sees the same
/// event id twice, and only the successful ack ends the redelivery.
#[test]
fn a_crash_between_projection_and_ack_redelivers_the_event() {
    use memory_domain::service::PackCompleted;

    let scope = scope();
    let (outbox, state) = FlakyAckOutbox::new(true);
    let outbox: Arc<dyn OutboxPort> = outbox;

    // Publish one domain event into the durable outbox.
    let service =
        memory_domain::service::MemoryService::new().with_outbox(outbox.clone(), scope.clone());
    service
        .emit_pack_completed(&PackCompleted {
            pack_id: "pack-c",
            kind: "full",
            direction: "export",
            entries: 2,
            digest: &"c".repeat(64),
            encrypted: false,
            revision: 3,
        })
        .expect("the event is published");

    // The projector records every delivery by event id (idempotent by design).
    let seen: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let projector = |event: &OutboxEvent| {
        seen.lock().expect("seen").push(event.event_id.clone());
        Ok::<(), MemoryError>(())
    };

    // Pass 1: the projector runs, the ack "crashes" — the drain reports the
    // failure and the event stays pending.
    let drain = OutboxDrain::new(scope.clone(), "audit", outbox.clone());
    let error = drain
        .run_once(&projector)
        .expect_err("the failed ack surfaces");
    assert!(error.to_string().contains("simulated crash"), "{error}");
    assert_eq!(seen.lock().expect("seen").len(), 1, "projected once");

    // Pass 2 (the restart): the event is re-delivered — at-least-once — the
    // projector sees the same event id again, and the ack lands this time.
    let report = drain.run_once(&projector).expect("the resumed pass");
    assert_eq!(report.delivered, 1, "the redelivery is projected and acked");
    let ids = seen.lock().expect("seen").clone();
    assert_eq!(ids.len(), 2, "the projector ran twice for one event");
    assert_eq!(ids[0], ids[1], "and it was the *same* event id");

    // The ack ended the redelivery: nothing is pending any more.
    let report = drain.run_once(&projector).expect("the quiet pass");
    assert_eq!(
        report.delivered, 0,
        "the event is not delivered a third time"
    );
    assert_eq!(
        state.lock().expect("state").ack_attempts,
        2,
        "exactly two ack attempts: the crash and the success"
    );
}
