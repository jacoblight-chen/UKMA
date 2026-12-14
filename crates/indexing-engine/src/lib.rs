//! Ingestion job state machine with orthogonal commit/projection phases.
//!
//! Two invariants drive this module:
//! - **§7.5**: the legal stage path is
//!   `QUEUED → PARSING → EXTRACTING → RESOLVING → STAGING → COMMITTING →
//!   INDEXING → READY`, branching to `FAILED`, `CANCELLED` or `STALE`.
//! - **§40.4 / ADR-037**: execution, commit and projection are *separate*
//!   phases. A cancel or a projection failure MUST NOT undo a commit, and
//!   `JobView.status` must never be used to infer `canonical_committed`.

use std::collections::{BTreeMap, BTreeSet};

/// Lifecycle stage of an ingestion job (§7.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    /// Accepted, no work started.
    Queued,
    /// Parsing source artifacts.
    Parsing,
    /// Extracting entities/edges.
    Extracting,
    /// Resolving references.
    Resolving,
    /// Writing staged output.
    Staging,
    /// Committing canonical data.
    Committing,
    /// Building projections.
    Indexing,
    /// Everything published.
    Ready,
    /// Terminal failure.
    Failed,
    /// Cancelled before commit.
    Cancelled,
    /// Source moved on; output superseded.
    Stale,
}

impl Stage {
    /// Canonical name (audit/telemetry).
    pub fn as_str(self) -> &'static str {
        match self {
            Stage::Queued => "queued",
            Stage::Parsing => "parsing",
            Stage::Extracting => "extracting",
            Stage::Resolving => "resolving",
            Stage::Staging => "staging",
            Stage::Committing => "committing",
            Stage::Indexing => "indexing",
            Stage::Ready => "ready",
            Stage::Failed => "failed",
            Stage::Cancelled => "cancelled",
            Stage::Stale => "stale",
        }
    }

    /// Whether the stage is terminal.
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Stage::Ready | Stage::Failed | Stage::Cancelled | Stage::Stale
        )
    }

    /// Next stage on the happy path.
    fn next(self) -> Option<Stage> {
        match self {
            Stage::Queued => Some(Stage::Parsing),
            Stage::Parsing => Some(Stage::Extracting),
            Stage::Extracting => Some(Stage::Resolving),
            Stage::Resolving => Some(Stage::Staging),
            Stage::Staging => Some(Stage::Committing),
            Stage::Committing => Some(Stage::Indexing),
            Stage::Indexing => Some(Stage::Ready),
            _ => None,
        }
    }

    /// Whether cancellation is still allowed (before the canonical commit).
    pub fn cancellable(self) -> bool {
        !matches!(
            self,
            Stage::Committing
                | Stage::Indexing
                | Stage::Ready
                | Stage::Failed
                | Stage::Cancelled
                | Stage::Stale
        )
    }

    /// Whether the canonical data is already committed at this stage.
    pub fn canonical_committed(self) -> bool {
        matches!(self, Stage::Indexing | Stage::Ready | Stage::Stale)
    }
}

/// Execution phase (§40.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionPhase {
    /// Waiting to run.
    Queued,
    /// Running.
    Running,
    /// Finished (success or failure).
    Completed,
    /// Failed.
    Failed,
    /// Cancelled.
    Cancelled,
}

/// Commit phase (§40.4) — independent of execution.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommitPhase {
    /// Nothing to commit yet.
    NotStarted,
    /// Cancelled/aborted before the commit point.
    NotCommitted,
    /// Canonical data is durable.
    Committed,
    /// Commit outcome unknown; resolve via operation id, never blind retry.
    Unknown,
}

/// Projection phase (§40.4) — independent of commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectionPhase {
    /// No projection needed.
    NotRequired,
    /// Pending.
    Pending,
    /// Published.
    Ready,
    /// Failed; replayable.
    Failed,
    /// Rebuilding.
    Rebuilding,
}

/// Orthogonal outcome of an operation (§40.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperationOutcome {
    /// Operation identity (idempotency receipt key).
    pub operation_id: String,
    /// Execution phase.
    pub execution: ExecutionPhase,
    /// Commit phase.
    pub commit: CommitPhase,
    /// Projection phase.
    pub projection: ProjectionPhase,
    /// Canonical revision written, when committed.
    pub canonical_revision: Option<u64>,
    /// Diagnostics (safe messages only).
    pub diagnostics: Vec<String>,
    /// Monotonic update counter used as `updated_at` ordering.
    pub updated_seq: u64,
}

impl OperationOutcome {
    /// New outcome for a submitted operation.
    pub fn submitted(operation_id: &str) -> Self {
        Self {
            operation_id: operation_id.to_string(),
            execution: ExecutionPhase::Queued,
            commit: CommitPhase::NotStarted,
            projection: ProjectionPhase::NotRequired,
            canonical_revision: None,
            diagnostics: Vec::new(),
            updated_seq: 0,
        }
    }
}

/// Job errors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobError {
    /// Unknown job.
    JobNotFound {
        /// Job id.
        job_id: String,
    },
    /// Illegal stage transition.
    InvalidTransition {
        /// Current stage.
        from: Stage,
        /// Requested stage.
        to: Stage,
    },
    /// Cancellation arrived too late; the commit is preserved.
    JobNotCancellable {
        /// Job id.
        job_id: String,
        /// Stage that blocked cancellation.
        stage: Stage,
    },
    /// The requested source revision is older than the current generation.
    StaleGeneration {
        /// Requested revision.
        requested: String,
    },
}

impl JobError {
    /// Registered v1.2.3 error code.
    pub fn code(&self) -> &'static str {
        match self {
            JobError::JobNotFound { .. } => "JOB_NOT_FOUND",
            JobError::InvalidTransition { .. } => "LINK_STATE_CONFLICT",
            JobError::JobNotCancellable { .. } => "JOB_NOT_CANCELLABLE",
            JobError::StaleGeneration { .. } => "INDEX_STALE",
        }
    }
}

impl std::fmt::Display for JobError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            JobError::JobNotFound { job_id } => write!(f, "job {job_id} not found"),
            JobError::InvalidTransition { from, to } => {
                write!(f, "illegal transition {} -> {}", from.as_str(), to.as_str())
            }
            JobError::JobNotCancellable { job_id, stage } => {
                write!(
                    f,
                    "job {job_id} not cancellable at stage {}",
                    stage.as_str()
                )
            }
            JobError::StaleGeneration { requested } => {
                write!(f, "generation {requested} is not published")
            }
        }
    }
}

impl std::error::Error for JobError {}

fn outcome_for(stage: Stage) -> (ExecutionPhase, CommitPhase, ProjectionPhase) {
    match stage {
        Stage::Queued => (
            ExecutionPhase::Queued,
            CommitPhase::NotStarted,
            ProjectionPhase::NotRequired,
        ),
        Stage::Parsing | Stage::Extracting | Stage::Resolving | Stage::Staging => (
            ExecutionPhase::Running,
            CommitPhase::NotStarted,
            ProjectionPhase::NotRequired,
        ),
        Stage::Committing => (
            ExecutionPhase::Running,
            CommitPhase::Committed,
            ProjectionPhase::Pending,
        ),
        Stage::Indexing => (
            ExecutionPhase::Running,
            CommitPhase::Committed,
            ProjectionPhase::Pending,
        ),
        Stage::Ready => (
            ExecutionPhase::Completed,
            CommitPhase::Committed,
            ProjectionPhase::Ready,
        ),
        Stage::Failed => (
            ExecutionPhase::Failed,
            CommitPhase::NotStarted,
            ProjectionPhase::NotRequired,
        ),
        Stage::Cancelled => (
            ExecutionPhase::Cancelled,
            CommitPhase::NotCommitted,
            ProjectionPhase::NotRequired,
        ),
        Stage::Stale => (
            ExecutionPhase::Completed,
            CommitPhase::Committed,
            ProjectionPhase::Rebuilding,
        ),
    }
}

/// One ingestion job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    /// Job identity.
    pub job_id: String,
    /// Job kind (e.g. `code.analyze_repository`).
    pub kind: String,
    /// Current stage.
    pub stage: Stage,
    /// Orthogonal outcome.
    pub outcome: OperationOutcome,
}

impl Job {
    /// Whether projection may be retried (it failed after a commit).
    pub fn projection_retryable(&self) -> bool {
        self.outcome.commit == CommitPhase::Committed
            && matches!(
                self.outcome.projection,
                ProjectionPhase::Failed | ProjectionPhase::Pending | ProjectionPhase::Rebuilding
            )
    }
}

/// In-memory job registry.
#[derive(Debug, Default)]
pub struct JobManager {
    jobs: BTreeMap<String, Job>,
    sequence: u64,
}

impl JobManager {
    /// New empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    fn next_seq(&mut self) -> u64 {
        self.sequence += 1;
        self.sequence
    }

    /// Submit a job at `Queued`.
    pub fn submit(&mut self, job_id: &str, kind: &str) -> Job {
        let mut outcome = OperationOutcome::submitted(job_id);
        outcome.updated_seq = self.next_seq();
        let job = Job {
            job_id: job_id.to_string(),
            kind: kind.to_string(),
            stage: Stage::Queued,
            outcome,
        };
        self.jobs.insert(job_id.to_string(), job.clone());
        job
    }

    /// Look up a job.
    pub fn get(&self, job_id: &str) -> Result<&Job, JobError> {
        self.jobs.get(job_id).ok_or_else(|| JobError::JobNotFound {
            job_id: job_id.to_string(),
        })
    }

    fn store(&mut self, mut job: Job) -> Job {
        job.outcome.updated_seq = self.next_seq();
        let projection_before = job.outcome.projection;
        let (execution, commit, projection) = outcome_for(job.stage);
        job.outcome.execution = execution;
        job.outcome.commit = commit;
        // A recorded projection failure is sticky until projection is retried;
        // recomputing from the stage must not silently clear it (§40.4).
        job.outcome.projection = if projection_before == ProjectionPhase::Failed
            && projection == ProjectionPhase::Pending
        {
            ProjectionPhase::Failed
        } else {
            projection
        };
        self.jobs.insert(job.job_id.clone(), job.clone());
        job
    }

    /// Advance to the next legal stage.
    pub fn advance(&mut self, job_id: &str) -> Result<Job, JobError> {
        let current = self.get(job_id)?.clone();
        let next = current.stage.next().ok_or(JobError::InvalidTransition {
            from: current.stage,
            to: current.stage,
        })?;
        let mut job = current;
        job.stage = next;
        Ok(self.store(job))
    }

    /// Mark the job failed, recording a safe diagnostic.
    pub fn fail(&mut self, job_id: &str, diagnostic: &str) -> Result<Job, JobError> {
        let mut job = self.get(job_id)?.clone();
        if job.stage.is_terminal() {
            return Err(JobError::InvalidTransition {
                from: job.stage,
                to: Stage::Failed,
            });
        }
        job.stage = Stage::Failed;
        job.outcome.diagnostics.push(diagnostic.to_string());
        Ok(self.store(job))
    }

    /// Cancel a job. Only legal before the canonical commit; afterwards the
    /// commit is preserved and the caller gets `JOB_NOT_CANCELLABLE` (§40.4).
    pub fn cancel(&mut self, job_id: &str, reason: &str) -> Result<Job, JobError> {
        let mut job = self.get(job_id)?.clone();
        if !job.stage.cancellable() {
            return Err(JobError::JobNotCancellable {
                job_id: job_id.to_string(),
                stage: job.stage,
            });
        }
        job.stage = Stage::Cancelled;
        job.outcome.diagnostics.push(format!("cancelled: {reason}"));
        Ok(self.store(job))
    }

    /// Record a projection failure **after** a successful commit: the commit
    /// stays, projection becomes retryable (§40.4).
    pub fn projection_failed(&mut self, job_id: &str, diagnostic: &str) -> Result<Job, JobError> {
        let mut job = self.get(job_id)?.clone();
        if job.outcome.commit != CommitPhase::Committed {
            return Err(JobError::InvalidTransition {
                from: job.stage,
                to: Stage::Failed,
            });
        }
        job.outcome.projection = ProjectionPhase::Failed;
        job.outcome.diagnostics.push(diagnostic.to_string());
        Ok(self.store(job))
    }

    /// Mark a job stale after its source moved on (commit preserved).
    pub fn mark_stale(&mut self, job_id: &str) -> Result<Job, JobError> {
        let mut job = self.get(job_id)?.clone();
        if job.outcome.commit != CommitPhase::Committed {
            return Err(JobError::InvalidTransition {
                from: job.stage,
                to: Stage::Stale,
            });
        }
        job.stage = Stage::Stale;
        Ok(self.store(job))
    }
}

/// Published-generation pointer with retention of superseded generations
/// (§7.5: readers only ever see a legal published generation).
#[derive(Debug, Default)]
pub struct GenerationPointer {
    current: Option<String>,
    retained: Vec<String>,
}

impl GenerationPointer {
    /// New empty pointer.
    pub fn new() -> Self {
        Self::default()
    }

    /// Currently published generation.
    pub fn current(&self) -> Option<&str> {
        self.current.as_deref()
    }

    /// Generations still readable (superseded but retained).
    pub fn retained(&self) -> &[String] {
        &self.retained
    }

    /// Publish a new generation, retaining the previous one.
    pub fn publish(&mut self, generation: &str) {
        if let Some(previous) = self.current.replace(generation.to_string()) {
            if !self.retained.contains(&previous) {
                self.retained.push(previous);
            }
        }
    }

    /// Verify that a caller-requested generation is visible
    /// (`strict_generation` semantics, `INDEX_NOT_READY` otherwise).
    pub fn require(&self, generation: &str) -> Result<(), JobError> {
        if self.current.as_deref() == Some(generation)
            || self.retained.contains(&generation.to_string())
        {
            Ok(())
        } else {
            Err(JobError::StaleGeneration {
                requested: generation.to_string(),
            })
        }
    }
}

// -- U4 single watcher (W-3.4) -----------------------------------------------

/// Git hook events the watcher consumes (post-commit/merge/checkout).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookKind {
    /// The `post-commit` hook fired.
    PostCommit,
    /// A merge was performed.
    Merge,
    /// A branch or commit was checked out (branch switch → diff re-index).
    Checkout,
}

/// An action the single watcher fires into the indexing engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatchAction {
    /// Tier 1 fast path: ≤2 distinct files, one debounce.
    ScopedReindex { files: Vec<String> },
    /// Tier 2: a burst window collapsed into one re-index.
    BurstReindex { files: Vec<String> },
    /// Tier 3: >500 distinct files — self-healing full scan-diff.
    FullScanDiff,
    /// `.git/HEAD` changed (2s debounce, deliberately longer than the file 300ms).
    HeadReindex,
    /// A git hook fired; `Checkout` is the branch-switch diff re-index.
    HookReindex { kind: HookKind },
}

impl WatchAction {
    /// The branch-switch diff re-index (U4: the checkout hook).
    pub fn is_diff_reindex(&self) -> bool {
        matches!(
            self,
            WatchAction::HookReindex {
                kind: HookKind::Checkout
            }
        )
    }
}

/// Tier 1 debounce: ≤2 files → scoped re-index after 300ms.
pub const TIER1_DEBOUNCE_MS: u64 = 300;
/// Tier 1 applies to at most this many distinct files.
pub const TIER1_MAX_FILES: usize = 2;
/// Tier 2 burst window: events inside 2000ms collapse to one action.
pub const BURST_WINDOW_MS: u64 = 2000;
/// Tier 3: more than this many distinct files → full scan-diff.
pub const FULL_SCAN_THRESHOLD: usize = 500;
/// `.git/HEAD` debounce — deliberately longer than the file 300ms
/// (an interactive rebase rewrites HEAD repeatedly).
pub const HEAD_DEBOUNCE_MS: u64 = 2000;
/// Backoff cap: the debounce doubles per fired cycle, capped here (30s).
pub const BACKOFF_MAX_MS: u64 = 30_000;

/// The single U4 watcher: file events + `.git/HEAD` + git hooks all funnel
/// into this one state machine, which fires [`WatchAction`]s into the
/// indexing engine. Time is caller-supplied (virtual clock) so the debounce
/// timing is fully deterministic in tests.
#[derive(Debug)]
pub struct RepoWatcher {
    pending_files: BTreeSet<String>,
    first_file_ms: Option<u64>,
    last_file_ms: Option<u64>,
    head_last_ms: Option<u64>,
    hooks: Vec<HookKind>,
    debounce_ms: u64,
    last_fire_ms: Option<u64>,
}

impl Default for RepoWatcher {
    fn default() -> Self {
        Self {
            pending_files: BTreeSet::new(),
            first_file_ms: None,
            last_file_ms: None,
            head_last_ms: None,
            hooks: Vec::new(),
            debounce_ms: TIER1_DEBOUNCE_MS,
            last_fire_ms: None,
        }
    }
}

impl RepoWatcher {
    /// New watcher with the base 300ms debounce.
    pub fn new() -> Self {
        Self::default()
    }

    /// The debounce applied to the next file cycle (backoff ×2, capped).
    pub fn debounce_ms(&self) -> u64 {
        self.debounce_ms
    }

    /// Feed a batch of file-change events (fs watcher or any other source).
    pub fn file_changed(&mut self, files: &[String], at_ms: u64) {
        for file in files {
            self.pending_files.insert(file.clone());
        }
        if self.first_file_ms.is_none() {
            self.first_file_ms = Some(at_ms);
        }
        self.last_file_ms = Some(at_ms);
    }

    /// Feed a `.git/HEAD` change; coalesced over the 2s window.
    pub fn head_changed(&mut self, at_ms: u64) {
        self.head_last_ms = Some(at_ms);
    }

    /// Feed a git hook event; hooks fire immediately.
    pub fn hook(&mut self, kind: HookKind, at_ms: u64) {
        let _ = at_ms;
        self.hooks.push(kind);
    }

    /// Advance the virtual clock and fire every action that is due.
    pub fn tick(&mut self, at_ms: u64) -> Vec<WatchAction> {
        let mut actions = Vec::new();

        // 1. hooks fire immediately, in feed order
        for kind in self.hooks.drain(..) {
            actions.push(WatchAction::HookReindex { kind });
        }

        // 2. head: one action 2s after the last write (rebase coalescing)
        if let Some(last) = self.head_last_ms {
            if at_ms >= last + HEAD_DEBOUNCE_MS {
                actions.push(WatchAction::HeadReindex);
                self.head_last_ms = None;
            }
        }

        // 3. files: tier 3 (self-healing) → tier 1 (≤2) → tier 2 (burst)
        if !self.pending_files.is_empty() {
            if self.pending_files.len() > FULL_SCAN_THRESHOLD {
                actions.push(WatchAction::FullScanDiff);
                self.clear_files();
                self.debounce_ms = TIER1_DEBOUNCE_MS;
            } else if let (Some(first), Some(last)) = (self.first_file_ms, self.last_file_ms) {
                let quiet = at_ms >= last + self.debounce_ms;
                let tier1 = self.pending_files.len() <= TIER1_MAX_FILES && quiet;
                let burst = self.pending_files.len() > TIER1_MAX_FILES
                    && quiet
                    && at_ms >= first + BURST_WINDOW_MS;
                if tier1 || burst {
                    let files = self.pending_files.iter().cloned().collect();
                    let action = if tier1 {
                        WatchAction::ScopedReindex { files }
                    } else {
                        WatchAction::BurstReindex { files }
                    };
                    actions.push(action);
                    self.clear_files();
                    self.debounce_ms = (self.debounce_ms * 2).min(BACKOFF_MAX_MS);
                    self.last_fire_ms = Some(at_ms);
                }
            }
        }

        // 4. backoff reset after a quiet period
        if self.pending_files.is_empty() && self.head_last_ms.is_none() && self.hooks.is_empty() {
            if let Some(fire) = self.last_fire_ms {
                if at_ms >= fire + self.debounce_ms * 2 {
                    self.debounce_ms = TIER1_DEBOUNCE_MS;
                    self.last_fire_ms = None;
                }
            }
        }

        actions
    }

    fn clear_files(&mut self) {
        self.pending_files.clear();
        self.first_file_ms = None;
        self.last_file_ms = None;
    }
}

/// Parse a worktree `.git` entry: a linked worktree's `.git` is a *file*
/// whose content is `gitdir: <path>`; a regular repository's `.git` is a
/// directory (no content) and yields `None`.
pub fn resolve_worktree_git_dir(git_entry: &str) -> Option<String> {
    let rest = git_entry.trim().strip_prefix("gitdir:")?;
    Some(rest.trim().to_string())
}

/// Detect a worktree mismatch: the worktree's `.git` file resolves to a
/// git dir that does not belong to the expected repository (the session is
/// pointing at the wrong worktree). A regular repository never mismatches.
pub fn worktree_mismatch(git_entry: Option<&str>, expected_common_dir: &str) -> bool {
    match git_entry.and_then(resolve_worktree_git_dir) {
        None => false,
        Some(dir) => !dir.starts_with(expected_common_dir),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn happy_path_reaches_ready_with_committed_canonical_data() {
        let mut manager = JobManager::new();
        manager.submit("job-1", "code.analyze_repository");
        for _ in 0..7 {
            manager.advance("job-1").unwrap();
        }
        let job = manager.get("job-1").unwrap();
        assert_eq!(job.stage, Stage::Ready);
        assert_eq!(job.outcome.execution, ExecutionPhase::Completed);
        assert_eq!(job.outcome.commit, CommitPhase::Committed);
        assert_eq!(job.outcome.projection, ProjectionPhase::Ready);
    }

    #[test]
    fn cancel_is_allowed_before_commit_and_forbidden_after() {
        let mut manager = JobManager::new();
        manager.submit("job-1", "code.analyze_repository");
        manager.advance("job-1").unwrap(); // parsing
        let cancelled = manager.cancel("job-1", "user request").unwrap();
        assert_eq!(cancelled.stage, Stage::Cancelled);
        assert_eq!(cancelled.outcome.commit, CommitPhase::NotCommitted);

        // a committed job cannot be cancelled (PROP-09: never destroy committed data)
        let mut manager = JobManager::new();
        manager.submit("job-2", "code.analyze_repository");
        for _ in 0..5 {
            manager.advance("job-2").unwrap(); // reaches Committing
        }
        let error = manager.cancel("job-2", "too late").unwrap_err();
        assert_eq!(error.code(), "JOB_NOT_CANCELLABLE");
        assert_eq!(
            manager.get("job-2").unwrap().outcome.commit,
            CommitPhase::Committed
        );
    }

    #[test]
    fn projection_failure_preserves_the_commit() {
        let mut manager = JobManager::new();
        manager.submit("job-1", "code.analyze_repository");
        for _ in 0..5 {
            manager.advance("job-1").unwrap();
        }
        let job = manager
            .projection_failed("job-1", "vector index unavailable")
            .unwrap();
        assert_eq!(job.outcome.commit, CommitPhase::Committed);
        assert_eq!(job.outcome.projection, ProjectionPhase::Failed);
        assert!(job.projection_retryable());
    }

    #[test]
    fn stale_requires_a_prior_commit() {
        let mut manager = JobManager::new();
        manager.submit("job-1", "code.analyze_repository");
        assert!(manager.mark_stale("job-1").is_err());

        for _ in 0..5 {
            manager.advance("job-1").unwrap();
        }
        let job = manager.mark_stale("job-1").unwrap();
        assert_eq!(job.stage, Stage::Stale);
        assert_eq!(job.outcome.commit, CommitPhase::Committed);
    }

    #[test]
    fn illegal_transition_is_reported() {
        let mut manager = JobManager::new();
        manager.submit("job-1", "code.analyze_repository");
        manager.fail("job-1", "parse error").unwrap();
        let error = manager.advance("job-1").unwrap_err();
        assert_eq!(error.code(), "LINK_STATE_CONFLICT");
    }

    #[test]
    fn unknown_job_is_a_typed_error() {
        let manager = JobManager::new();
        assert_eq!(manager.get("nope").unwrap_err().code(), "JOB_NOT_FOUND");
    }

    #[test]
    fn generation_pointer_retains_superseded_generations() {
        let mut pointer = GenerationPointer::new();
        assert!(pointer.require("gen-1").is_err());
        pointer.publish("gen-1");
        assert_eq!(pointer.current(), Some("gen-1"));
        pointer.publish("gen-2");
        assert_eq!(pointer.current(), Some("gen-2"));
        assert_eq!(pointer.retained(), &["gen-1".to_string()]);
        // both remain readable, an unpublished one does not
        assert!(pointer.require("gen-1").is_ok());
        assert!(pointer.require("gen-2").is_ok());
        assert_eq!(pointer.require("gen-3").unwrap_err().code(), "INDEX_STALE");
    }

    #[test]
    fn outcome_phases_stay_orthogonal() {
        // committing: execution running, commit committed, projection pending
        let (execution, commit, projection) = outcome_for(Stage::Committing);
        assert_eq!(execution, ExecutionPhase::Running);
        assert_eq!(commit, CommitPhase::Committed);
        assert_eq!(projection, ProjectionPhase::Pending);
        // cancelled: nothing committed
        let (_, commit, _) = outcome_for(Stage::Cancelled);
        assert_eq!(commit, CommitPhase::NotCommitted);
    }

    // -- U4 single watcher (W-3.4) --------------------------------------------

    fn f(name: &str) -> String {
        name.to_string()
    }

    #[test]
    fn two_file_events_fire_one_scoped_reindex_after_the_debounce() {
        let mut watcher = RepoWatcher::new();
        watcher.file_changed(&[f("a.rs"), f("b.rs")], 0);
        assert!(watcher.tick(100).is_empty());
        assert_eq!(
            watcher.tick(300),
            vec![WatchAction::ScopedReindex {
                files: vec![f("a.rs"), f("b.rs")]
            }]
        );
        assert!(watcher.tick(301).is_empty());
    }

    #[test]
    fn burst_events_collapse_to_a_single_action_at_window_end() {
        let mut watcher = RepoWatcher::new();
        watcher.file_changed(&[f("a.rs")], 0);
        watcher.file_changed(&[f("b.rs")], 500);
        watcher.file_changed(&[f("c.rs")], 1500);
        assert!(watcher.tick(1800).is_empty());
        assert!(watcher.tick(1999).is_empty());
        assert_eq!(
            watcher.tick(2000),
            vec![WatchAction::BurstReindex {
                files: vec![f("a.rs"), f("b.rs"), f("c.rs")]
            }]
        );
        assert!(watcher.tick(2500).is_empty());
    }

    #[test]
    fn more_than_500_files_fire_a_full_scan_diff_immediately() {
        let mut watcher = RepoWatcher::new();
        let files: Vec<String> = (0..501).map(|index| format!("f{index}.rs")).collect();
        watcher.file_changed(&files, 0);
        assert_eq!(watcher.tick(1), vec![WatchAction::FullScanDiff]);
        // the self-healing path resets the backoff
        assert_eq!(watcher.debounce_ms(), TIER1_DEBOUNCE_MS);
    }

    #[test]
    fn double_head_write_within_2s_fires_a_single_head_reindex() {
        let mut watcher = RepoWatcher::new();
        watcher.head_changed(0);
        watcher.head_changed(1000); // interactive rebase rewriting HEAD
        assert!(watcher.tick(1500).is_empty());
        assert!(watcher.tick(2999).is_empty());
        assert_eq!(watcher.tick(3000), vec![WatchAction::HeadReindex]);
        assert!(watcher.tick(4000).is_empty());
    }

    #[test]
    fn the_three_git_hooks_fire_their_actions() {
        let mut watcher = RepoWatcher::new();
        watcher.hook(HookKind::PostCommit, 0);
        assert_eq!(
            watcher.tick(0),
            vec![WatchAction::HookReindex {
                kind: HookKind::PostCommit
            }]
        );
        watcher.hook(HookKind::Merge, 100);
        assert_eq!(
            watcher.tick(100),
            vec![WatchAction::HookReindex {
                kind: HookKind::Merge
            }]
        );
        watcher.hook(HookKind::Checkout, 200);
        assert_eq!(
            watcher.tick(200),
            vec![WatchAction::HookReindex {
                kind: HookKind::Checkout
            }]
        );
    }

    #[test]
    fn branch_switch_fires_a_diff_reindex() {
        let mut watcher = RepoWatcher::new();
        watcher.hook(HookKind::Checkout, 0);
        let actions = watcher.tick(0);
        assert_eq!(
            actions,
            vec![WatchAction::HookReindex {
                kind: HookKind::Checkout
            }]
        );
        assert!(actions[0].is_diff_reindex());
    }

    #[test]
    fn backoff_doubles_per_fired_cycle_and_caps_at_30s() {
        let mut watcher = RepoWatcher::new();
        // cycle 1: base 300ms
        watcher.file_changed(&[f("a.rs")], 0);
        assert!(watcher.tick(100).is_empty());
        assert_eq!(
            watcher.tick(300),
            vec![WatchAction::ScopedReindex {
                files: vec![f("a.rs")]
            }]
        );
        assert_eq!(watcher.debounce_ms(), 600);
        // cycle 2: 600ms
        watcher.file_changed(&[f("a.rs")], 300);
        assert!(watcher.tick(899).is_empty());
        assert_eq!(
            watcher.tick(900),
            vec![WatchAction::ScopedReindex {
                files: vec![f("a.rs")]
            }]
        );
        assert_eq!(watcher.debounce_ms(), 1200);
        // cycle 3: 1200ms
        watcher.file_changed(&[f("a.rs")], 900);
        assert!(watcher.tick(2099).is_empty());
        assert_eq!(
            watcher.tick(2100),
            vec![WatchAction::ScopedReindex {
                files: vec![f("a.rs")]
            }]
        );

        // the cap: back-to-back cycles never exceed the 30s ceiling
        let mut capped = RepoWatcher::new();
        let mut at = 0u64;
        for _ in 0..8 {
            let delay = capped.debounce_ms();
            at += delay;
            capped.file_changed(&[f("a.rs")], at - delay);
            assert_eq!(capped.tick(at).len(), 1, "the cycle must fire at t={at}");
        }
        assert_eq!(capped.debounce_ms(), BACKOFF_MAX_MS);
    }

    #[test]
    fn the_debounce_resets_after_a_quiet_period() {
        let mut watcher = RepoWatcher::new();
        watcher.file_changed(&[f("a.rs")], 0);
        assert_eq!(
            watcher.tick(300),
            vec![WatchAction::ScopedReindex {
                files: vec![f("a.rs")]
            }]
        );
        assert_eq!(watcher.debounce_ms(), 600);
        // quiet well past fire + 2 * 600
        assert!(watcher.tick(1500).is_empty());
        assert_eq!(watcher.debounce_ms(), 300);
        // the next cycle runs on the base debounce again
        watcher.file_changed(&[f("b.rs")], 1500);
        assert_eq!(
            watcher.tick(1800),
            vec![WatchAction::ScopedReindex {
                files: vec![f("b.rs")]
            }]
        );
    }

    #[test]
    fn worktree_mismatch_is_detected_from_the_git_entry() {
        assert_eq!(
            resolve_worktree_git_dir("gitdir: /repo/.git/worktrees/feature"),
            Some("/repo/.git/worktrees/feature".to_string())
        );
        // a regular repository's .git is a directory, not a worktree entry
        assert_eq!(resolve_worktree_git_dir("/repo/.git"), None);
        assert!(!worktree_mismatch(
            Some("gitdir: /repo/.git/worktrees/feature"),
            "/repo/.git"
        ));
        assert!(worktree_mismatch(
            Some("gitdir: /other/.git/worktrees/feature"),
            "/repo/.git"
        ));
        assert!(!worktree_mismatch(None, "/repo/.git"));
    }
}
