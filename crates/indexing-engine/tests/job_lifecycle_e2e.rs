//! End-to-end functional test of the ingestion lifecycle (§7.5, §40.4, §7.5
//! generation publication).
//!
//! The inline unit tests check each state rule; this suite drives the whole
//! documented flow on one virtual timeline: a job runs through every stage
//! while the three orthogonal phases are recorded, the canonical commit is
//! published as a generation, a watcher hook re-indexes it, the source moves
//! on (stale), and `strict_generation` readers see exactly the legal
//! generations — with the fail-closed refusals at every step.

use indexing_engine::{
    CommitPhase, ExecutionPhase, GenerationPointer, HookKind, JobManager, ProjectionPhase,
    RepoWatcher, Stage, WatchAction,
};

/// Walk a job to `stage` from Queued via legal `advance` calls.
fn advance_to(manager: &mut JobManager, job_id: &str, target: Stage) {
    while manager.get(job_id).unwrap().stage != target {
        manager.advance(job_id).expect("legal advance");
    }
}

#[test]
fn the_happy_path_records_orthogonal_phases_at_every_stage() {
    let mut manager = JobManager::new();
    manager.submit("job-happy", "code.analyze_repository");

    // Queued: nothing runs, nothing committed.
    let job = manager.get("job-happy").unwrap();
    assert_eq!(job.outcome.execution, ExecutionPhase::Queued);
    assert_eq!(job.outcome.commit, CommitPhase::NotStarted);

    // Mid-pipeline: execution runs, still nothing committed, no projection.
    advance_to(&mut manager, "job-happy", Stage::Staging);
    let job = manager.get("job-happy").unwrap();
    assert_eq!(job.outcome.execution, ExecutionPhase::Running);
    assert_eq!(job.outcome.commit, CommitPhase::NotStarted);
    assert_eq!(job.outcome.projection, ProjectionPhase::NotRequired);

    // Committing: the commit point is reached while execution is still running.
    advance_to(&mut manager, "job-happy", Stage::Committing);
    let job = manager.get("job-happy").unwrap();
    assert_eq!(job.outcome.execution, ExecutionPhase::Running);
    assert_eq!(job.outcome.commit, CommitPhase::Committed);
    assert_eq!(job.outcome.projection, ProjectionPhase::Pending);

    // Indexing: committed but not yet published.
    advance_to(&mut manager, "job-happy", Stage::Indexing);
    assert_eq!(
        manager.get("job-happy").unwrap().outcome.commit,
        CommitPhase::Committed
    );

    // Ready: completed + committed + published.
    advance_to(&mut manager, "job-happy", Stage::Ready);
    let job = manager.get("job-happy").unwrap();
    assert_eq!(job.stage, Stage::Ready);
    assert_eq!(job.outcome.execution, ExecutionPhase::Completed);
    assert_eq!(job.outcome.commit, CommitPhase::Committed);
    assert_eq!(job.outcome.projection, ProjectionPhase::Ready);
    assert!(job.stage.is_terminal());

    // `updated_seq` is monotonic across every mutation (audit ordering).
    assert!(job.outcome.updated_seq > 0);
}

#[test]
fn commit_publishes_generations_and_strict_readers_see_exactly_them() {
    let mut manager = JobManager::new();
    let mut generations = GenerationPointer::new();

    // Job 1 commits; its generation becomes current.
    manager.submit("job-1", "code.analyze_repository");
    advance_to(&mut manager, "job-1", Stage::Indexing);
    generations.publish("gen-1");

    // A source move supersedes it: job 1 goes stale, but its commit and its
    // generation stay readable (superseded-but-retained).
    assert!(manager.mark_stale("job-1").is_ok());
    assert_eq!(
        manager.get("job-1").unwrap().outcome.commit,
        CommitPhase::Committed
    );

    // Job 2 re-indexes and publishes gen-2.
    manager.submit("job-2", "code.analyze_repository");
    advance_to(&mut manager, "job-2", Stage::Indexing);
    generations.publish("gen-2");
    assert_eq!(generations.current(), Some("gen-2"));

    // strict_generation readers: current and retained are visible, anything
    // else is INDEX_STALE — never a silent fallback.
    assert!(generations.require("gen-2").is_ok());
    assert!(
        generations.require("gen-1").is_ok(),
        "retained generations stay readable"
    );
    assert_eq!(
        generations.require("gen-3").unwrap_err().code(),
        "INDEX_STALE"
    );
}

#[test]
fn a_watcher_hook_drives_the_reindex_of_a_stale_job_on_one_timeline() {
    let mut manager = JobManager::new();
    let mut generations = GenerationPointer::new();
    let mut watcher = RepoWatcher::new();

    // gen-1 is live and its job is Ready.
    manager.submit("job-1", "code.analyze_repository");
    advance_to(&mut manager, "job-1", Stage::Ready);
    generations.publish("gen-1");

    // The checkout hook fires; the watcher reports the branch-switch diff
    // re-index immediately (hooks do not wait for the debounce).
    watcher.hook(HookKind::Checkout, 1_000);
    let actions = watcher.tick(1_000);
    assert_eq!(
        actions,
        vec![WatchAction::HookReindex {
            kind: HookKind::Checkout
        }]
    );
    assert!(actions[0].is_diff_reindex());

    // The diff re-index supersedes gen-1: job 1 is stale (commit preserved)
    // and a fresh job runs to Ready, publishing gen-2.
    manager.mark_stale("job-1").unwrap();
    manager.submit("job-2", "code.analyze_repository");
    advance_to(&mut manager, "job-2", Stage::Ready);
    generations.publish("gen-2");

    // Readers on the old generation still resolve; the stale job keeps its
    // committed data (PROP-09: a re-index never destroys a commit).
    assert!(generations.require("gen-1").is_ok());
    assert_eq!(
        manager.get("job-1").unwrap().outcome.commit,
        CommitPhase::Committed
    );
    assert_eq!(
        manager.get("job-2").unwrap().outcome.commit,
        CommitPhase::Committed
    );
}

#[test]
fn a_projection_failure_is_sticky_and_never_undoes_the_commit() {
    let mut manager = JobManager::new();
    manager.submit("job-pf", "code.analyze_repository");
    advance_to(&mut manager, "job-pf", Stage::Staging);

    // Pre-commit: a projection failure is not even reportable — there is no
    // commit to protect yet.
    assert!(manager.projection_failed("job-pf", "too early").is_err());
    // The commit point is the Committing stage: from there the failure is
    // recordable because a commit exists to protect.
    advance_to(&mut manager, "job-pf", Stage::Committing);

    // Post-commit: the failure is recorded, the commit stays, and the
    // projection is retryable.
    let job = manager
        .projection_failed("job-pf", "vector index unavailable")
        .unwrap();
    assert_eq!(job.outcome.commit, CommitPhase::Committed);
    assert_eq!(job.outcome.projection, ProjectionPhase::Failed);
    assert!(job.projection_retryable());

    // The failure is sticky: a later stage recomputation must not silently
    // clear it (§40.4).
    let job = manager.advance("job-pf").unwrap();
    assert_eq!(job.stage, Stage::Indexing);
    assert_eq!(
        job.outcome.projection,
        ProjectionPhase::Failed,
        "a recorded projection failure survives the stage advance"
    );
    assert!(job.projection_retryable());
    assert_eq!(job.outcome.commit, CommitPhase::Committed);
}

#[test]
fn every_refusal_reports_its_registered_error_code() {
    let mut manager = JobManager::new();

    // Unknown job.
    assert_eq!(manager.get("nope").unwrap_err().code(), "JOB_NOT_FOUND");
    assert_eq!(manager.advance("nope").unwrap_err().code(), "JOB_NOT_FOUND");

    // Cancel before commit is legal and leaves nothing committed.
    manager.submit("job-cancel", "code.analyze_repository");
    let cancelled = manager.cancel("job-cancel", "user request").unwrap();
    assert_eq!(cancelled.stage, Stage::Cancelled);
    assert_eq!(cancelled.outcome.commit, CommitPhase::NotCommitted);
    assert_eq!(cancelled.outcome.execution, ExecutionPhase::Cancelled);
    // A terminal job cannot advance or be cancelled again.
    assert_eq!(
        manager.advance("job-cancel").unwrap_err().code(),
        "LINK_STATE_CONFLICT"
    );
    assert_eq!(
        manager.cancel("job-cancel", "again").unwrap_err().code(),
        "JOB_NOT_CANCELLABLE"
    );

    // After the commit point, cancellation is refused and the commit stays.
    manager.submit("job-late", "code.analyze_repository");
    advance_to(&mut manager, "job-late", Stage::Indexing);
    assert_eq!(
        manager.cancel("job-late", "too late").unwrap_err().code(),
        "JOB_NOT_CANCELLABLE"
    );
    assert_eq!(
        manager.get("job-late").unwrap().outcome.commit,
        CommitPhase::Committed
    );

    // Stale without a commit is refused.
    manager.submit("job-nocommit", "code.analyze_repository");
    assert_eq!(
        manager.mark_stale("job-nocommit").unwrap_err().code(),
        "LINK_STATE_CONFLICT"
    );

    // A failed job cannot be failed again.
    manager.submit("job-fail", "code.analyze_repository");
    manager.fail("job-fail", "parse error").unwrap();
    assert_eq!(
        manager.fail("job-fail", "again").unwrap_err().code(),
        "LINK_STATE_CONFLICT"
    );
}
