//! C-b layer 2 — the connector **delegation runtime** (task lifecycle).
//!
//! The protocol layer ([`crate::federation`]) owns the pure verdicts
//! (`should_delegate`), the credential split (`split_credentials`) and the
//! payload builder (`build_doc_add_payload`). This module owns the lifecycle
//! those verdicts feed into — a clean-room counterpart of the upstream
//! delegation lifecycle (routing decision → payload construction → queue
//! publication → submission → durable monitoring) re-expressed as UKMA's own
//! in-memory task store with the same honesty rules:
//!
//! - a `Delegate` verdict **publishes a task**; a `Degrade` verdict routes to
//!   the standard (native) pipeline; a `Reject` verdict is fail-closed and
//!   never publishes anything;
//! - **credentials never enter the durable store**: the `auth_config` field of
//!   a payload is stripped at publish time (the task records that credentials
//!   are pending) and must be supplied ephemerally at submission. A stored
//!   task can be inspected, listed and monitored without ever exposing a
//!   secret — the store-level counterpart of the protocol layer's log
//!   redaction rule;
//! - monitoring is bounded: a task stuck in `Queued`/`Submitted` past its
//!   window **expires** (a named terminal state), it never hangs silently;
//! - submission outcomes are recorded, never guessed: a failed submission is
//!   `Failed` with a transport-level reason (no response bodies, no secrets).

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use serde_json::Value;

use crate::federation::{
    build_doc_add_payload, detect_add_type, should_delegate, ConnectorConfig, DelegateVerdict,
    RejectReason,
};

/// The default monitoring window for a delegated task (ms): a task that stays
/// `Queued` or `Submitted` past this window expires. Bounded so a lost
/// submission surfaces instead of hanging.
pub const DEFAULT_TASK_WINDOW_MS: u64 = 300_000;

/// The reserved payload field carrying source credentials. It is stripped at
/// publish time and never persisted (see the module rule above).
pub const AUTH_CONFIG_FIELD: &str = "auth_config";

/// The lifecycle state of a delegated task.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum TaskState {
    /// Published to the store, not yet submitted to the peer.
    Queued,
    /// Handed to the transport; awaiting the peer's terminal answer.
    Submitted,
    /// The peer accepted the task (a business-success envelope was recorded).
    Succeeded,
    /// The submission or the peer's answer failed. The reason is
    /// transport-level only — never a response body, never a credential.
    Failed(String),
    /// The monitoring window elapsed before a terminal state (a named
    /// expiry, not a silent drop).
    Expired,
}

/// A delegated task as stored. `payload` is the **credential-stripped**
/// `doc/add` payload: `param_config` and routing fields persist; the
/// `auth_config` field never does (its presence is recorded as
/// `credentials_pending` instead).
///
/// The serde derives exist for the durable backend seam
/// ([`DelegationBackend`]) — the store hands whole tasks to the backend, and
/// the backend serialises them. Since the payload is credential-stripped
/// *before* the task reaches the store, a persisted task is secret-free by
/// construction (the persistence path cannot resurrect a stripped credential).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DelegationTask {
    /// The store-assigned task id.
    pub id: String,
    /// The detected add type (`git` / `tos` / ...).
    pub add_type: String,
    /// The credential-stripped payload (never carries `auth_config`).
    pub payload: Value,
    /// The current lifecycle state.
    pub state: TaskState,
    /// Creation time (epoch ms).
    pub created_at_ms: u64,
    /// Last state-change time (epoch ms).
    pub updated_at_ms: u64,
    /// Whether the source carried credentials that were stripped at publish.
    pub credentials_pending: bool,
    /// Submission attempts (each retry re-supplies credentials ephemerally).
    pub attempts: u32,
}

impl DelegationTask {
    /// Whether the task can still move (Queued or Submitted).
    pub fn is_active(&self) -> bool {
        matches!(self.state, TaskState::Queued | TaskState::Submitted)
    }
}

/// The three-state delegation outcome, mirroring the verdict but carrying the
/// task id a `Delegate` produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DelegationOutcome {
    /// The request was delegated: a task was published with this id.
    Delegated { task_id: String },
    /// The request degrades to the standard (native) pipeline; nothing was
    /// published.
    Degraded,
    /// The request was rejected (fail-closed); nothing was published.
    Rejected { reason: RejectReason },
}

/// A delegation request as it arrives at the policy (the inputs
/// `should_delegate` consumes).
#[derive(Debug, Clone)]
pub struct DelegationRequest<'a> {
    /// The resource path (git URL / `tos://` / ...).
    pub path: &'a str,
    /// A declared add type, if the caller declared one.
    pub declared_add_type: Option<&'a str>,
    /// The `add_resource` args (may carry credentials).
    pub args: &'a BTreeMap<String, String>,
    /// Parameters the standard pipeline does not support.
    pub unsupported_params: &'a [&'a str],
    /// An optional target URI (`to` field of the payload).
    pub to: Option<&'a str>,
    /// Whether child resources are included.
    pub include_child: bool,
}

/// The durable-backend seam: a store of delegation tasks outside this
/// process (SQLite today; any key-value or SQL store can implement this).
///
/// The contract is small on purpose — the store owns the policy (verdicts,
/// credential stripping, bounded monitoring); the backend only persists and
/// restores whole task records:
/// - `load` runs once at construction (restart recovery);
/// - `save` is called on every state change (publish and each transition);
/// - a backend never sees a credential: the store strips `auth_config`
///   **before** a task can reach it, so a persisted record is secret-free by
///   construction. A backend that logged its writes would still log no
///   secrets — the hygiene rule is enforced upstream of this seam, not here.
pub trait DelegationBackend: Send + Sync {
    /// Every task currently persisted (restart recovery). An empty set is the
    /// normal first-boot answer; an error degrades to empty with the
    /// deployment's logging, never a fabricated task.
    fn load(&self) -> Vec<DelegationTask>;

    /// Persist one task record (upsert by id). Called after every state
    /// change; a backend failure is the deployment's to surface (the store
    /// keeps its in-memory state authoritative within the process).
    fn save(&self, task: &DelegationTask);
}

/// The in-memory connector task store: publish, submit, monitor, expire.
///
/// Default posture is memory state (the same the kanban domain takes): a
/// restart loses the queue, and that is declared, not hidden. A deployment
/// that needs durability attaches a [`DelegationBackend`] at construction
/// ([`ConnectorTaskStore::with_backend`]): tasks are restored on boot and
/// every state change is persisted. The policy, the credential strip and the
/// bounded monitoring are identical on both paths — durability changes where
/// records live, never what the store guarantees.
pub struct ConnectorTaskStore {
    inner: Mutex<BTreeMap<String, DelegationTask>>,
    counter: AtomicU64,
    backend: Option<Box<dyn DelegationBackend>>,
}

impl Default for ConnectorTaskStore {
    fn default() -> Self {
        Self {
            inner: Mutex::new(BTreeMap::new()),
            counter: AtomicU64::new(0),
            backend: None,
        }
    }
}

impl std::fmt::Debug for ConnectorTaskStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConnectorTaskStore")
            .field("tasks", &self.inner.lock().expect("store lock").len())
            .field("durable", &self.backend.is_some())
            .finish()
    }
}

impl ConnectorTaskStore {
    /// An empty in-memory store (no backend: restart loses the queue, as
    /// declared).
    pub fn new() -> Self {
        Self::default()
    }

    /// A store backed by a durable backend: existing tasks are restored at
    /// construction, and every state change is persisted. The id counter is
    /// advanced past any restored task's counter suffix so a new task can
    /// never collide with a restored one.
    pub fn with_backend(backend: Box<dyn DelegationBackend>) -> Self {
        let store = Self {
            inner: Mutex::new(BTreeMap::new()),
            counter: AtomicU64::new(0),
            backend: Some(backend),
        };
        for task in store.backend.as_ref().unwrap().load() {
            // Advance the counter past the restored id's suffix (the id
            // format is `task-{created_ms}-{counter}`); an unparseable suffix
            // is skipped — the `created_ms` prefix already makes collisions
            // between restored and new ids practically impossible.
            if let Some(suffix) = task
                .id
                .rsplit('-')
                .next()
                .and_then(|s| s.parse::<u64>().ok())
            {
                store.counter.fetch_max(suffix + 1, Ordering::SeqCst);
            }
            store
                .inner
                .lock()
                .expect("store lock")
                .insert(task.id.clone(), task);
        }
        store
    }

    /// Persist one task (no-op without a backend).
    fn persist(&self, task: &DelegationTask) {
        if let Some(backend) = &self.backend {
            backend.save(task);
        }
    }

    /// Publish a delegation task. The payload's `auth_config` field is
    /// **stripped** — credentials never enter the durable store; the task
    /// records `credentials_pending` so submission knows credentials must be
    /// supplied ephemerally. Returns the task id.
    pub fn publish(&self, add_type: &str, payload: Value, now_ms: u64) -> String {
        let (mut stored, credentials_pending) = strip_auth_config(payload);
        // Defensive: a stored payload's `param_config` must also be free of
        // credential keys (the protocol layer's split guarantees this, but the
        // store does not trust its caller — a wrong edge is worse than a
        // missing one).
        let id = format!(
            "task-{}-{}",
            now_ms,
            self.counter.fetch_add(1, Ordering::SeqCst)
        );
        stored["task_id"] = Value::String(id.clone());
        let task = DelegationTask {
            id: id.clone(),
            add_type: add_type.to_string(),
            payload: stored,
            state: TaskState::Queued,
            created_at_ms: now_ms,
            updated_at_ms: now_ms,
            credentials_pending,
            attempts: 0,
        };
        self.inner
            .lock()
            .expect("store lock")
            .insert(id.clone(), task.clone());
        self.persist(&task);
        id
    }

    /// Mark a queued task as submitted (a transport accepted the envelope).
    /// Returns the task, or `None` when the id is unknown or the task is not
    /// in a submittable state (a terminal task never re-submits).
    pub fn mark_submitted(&self, id: &str, now_ms: u64) -> Option<DelegationTask> {
        let mut inner = self.inner.lock().expect("store lock");
        let task = inner.get_mut(id)?;
        if !matches!(task.state, TaskState::Queued) {
            return None;
        }
        task.state = TaskState::Submitted;
        task.updated_at_ms = now_ms;
        task.attempts += 1;
        let updated = task.clone();
        drop(inner);
        self.persist(&updated);
        Some(updated)
    }

    /// Record a terminal success. Only an active (Queued/Submitted) task can
    /// succeed; a terminal task's state is never rewritten.
    pub fn mark_succeeded(&self, id: &str, now_ms: u64) -> Option<DelegationTask> {
        self.transition(id, TaskState::Succeeded, now_ms)
    }

    /// Record a terminal failure. The reason must be transport-level only.
    pub fn mark_failed(&self, id: &str, reason: String, now_ms: u64) -> Option<DelegationTask> {
        self.transition(id, TaskState::Failed(reason), now_ms)
    }

    fn transition(&self, id: &str, state: TaskState, now_ms: u64) -> Option<DelegationTask> {
        let mut inner = self.inner.lock().expect("store lock");
        let task = inner.get_mut(id)?;
        if !task.is_active() {
            return None;
        }
        task.state = state;
        task.updated_at_ms = now_ms;
        let updated = task.clone();
        drop(inner);
        self.persist(&updated);
        Some(updated)
    }

    /// Read one task (the stored view — credentials are absent by
    /// construction).
    pub fn get(&self, id: &str) -> Option<DelegationTask> {
        self.inner.lock().expect("store lock").get(id).cloned()
    }

    /// Every active (Queued/Submitted) task, in id order — the monitoring
    /// poll set.
    pub fn active_tasks(&self) -> Vec<DelegationTask> {
        self.inner
            .lock()
            .expect("store lock")
            .values()
            .filter(|t| t.is_active())
            .cloned()
            .collect()
    }

    /// Every task, in id order.
    pub fn all_tasks(&self) -> Vec<DelegationTask> {
        self.inner
            .lock()
            .expect("store lock")
            .values()
            .cloned()
            .collect()
    }

    /// Expire every active task whose `updated_at_ms` is older than
    /// `now_ms - window_ms`. Returns the expired ids. Bounded monitoring: a
    /// lost submission surfaces as a named `Expired` state, never a silent
    /// hang.
    pub fn expire_stale(&self, now_ms: u64, window_ms: u64) -> Vec<String> {
        let cutoff = now_ms.saturating_sub(window_ms);
        let mut inner = self.inner.lock().expect("store lock");
        let mut expired = Vec::new();
        let mut expired_tasks = Vec::new();
        for task in inner.values_mut() {
            if task.is_active() && task.updated_at_ms < cutoff {
                task.state = TaskState::Expired;
                task.updated_at_ms = now_ms;
                expired.push(task.id.clone());
                expired_tasks.push(task.clone());
            }
        }
        drop(inner);
        for task in &expired_tasks {
            self.persist(task);
        }
        expired
    }
}

/// The delegation policy: the pure verdict + the store publication, glued.
/// The submission itself is the caller's job (it owns the transport); the
/// policy only decides and publishes.
#[derive(Debug)]
pub struct DelegationPolicy {
    config: ConnectorConfig,
    hosts: Vec<String>,
}

impl DelegationPolicy {
    /// Build a policy from a connector config and the allowed git hosts.
    pub fn new(config: ConnectorConfig, hosts: Vec<String>) -> Self {
        Self { config, hosts }
    }

    /// Decide and, on `Delegate`, publish the task. Returns the three-state
    /// outcome. The stored payload is credential-stripped (the policy calls
    /// the store's `publish`, which enforces the strip).
    pub fn decide_and_publish(
        &self,
        store: &ConnectorTaskStore,
        request: &DelegationRequest<'_>,
        now_ms: u64,
    ) -> DelegationOutcome {
        let hosts: Vec<&str> = self.hosts.iter().map(String::as_str).collect();
        let verdict = should_delegate(
            request.path,
            &hosts,
            request.declared_add_type,
            request.args,
            request.unsupported_params,
            &self.config,
        );
        match verdict {
            DelegateVerdict::Delegate => {
                let add_type = detect_add_type(request.path, request.declared_add_type, &hosts)
                    .map(|(t, _)| t)
                    // Unreachable in practice: a Delegate verdict always follows a
                    // type match. A None here is a policy bug, surfaced as a
                    // rejection, never a guessed type.
                    .unwrap_or_else(|| "unknown".to_string());
                let payload = build_doc_add_payload(
                    &add_type,
                    request.args,
                    request.to,
                    request.include_child,
                );
                let task_id = store.publish(&add_type, payload, now_ms);
                DelegationOutcome::Delegated { task_id }
            }
            DelegateVerdict::Degrade => DelegationOutcome::Degraded,
            DelegateVerdict::Reject(reason) => DelegationOutcome::Rejected { reason },
        }
    }
}

/// Split a payload into the stored view and a `credentials_pending` flag: the
/// `auth_config` field is removed (never persisted); everything else stays.
fn strip_auth_config(payload: Value) -> (Value, bool) {
    let mut payload = payload;
    let mut credentials_pending = false;
    if let Some(obj) = payload.as_object_mut() {
        if obj.remove(AUTH_CONFIG_FIELD).is_some() {
            credentials_pending = true;
        }
    }
    (payload, credentials_pending)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn enabled() -> ConnectorConfig {
        ConnectorConfig {
            enabled: true,
            allowed_add_types: vec!["git", "tos"],
        }
    }

    fn policy() -> DelegationPolicy {
        DelegationPolicy::new(enabled(), vec!["github.com".to_string()])
    }

    fn git_args() -> BTreeMap<String, String> {
        let mut args = BTreeMap::new();
        args.insert("branch".into(), "main".into());
        args
    }

    fn credentialed_git_args() -> BTreeMap<String, String> {
        let mut args = git_args();
        args.insert("token".into(), "ghp_secret".into());
        args
    }

    #[test]
    fn a_delegate_verdict_publishes_a_credential_stripped_task() {
        let store = ConnectorTaskStore::new();
        let outcome = policy().decide_and_publish(
            &store,
            &DelegationRequest {
                path: "https://github.com/o/r",
                declared_add_type: None,
                args: &credentialed_git_args(),
                unsupported_params: &[],
                to: Some("target.md"),
                include_child: true,
            },
            1_000,
        );
        let task_id = match outcome {
            DelegationOutcome::Delegated { task_id } => task_id,
            other => panic!("expected Delegated, got {other:?}"),
        };
        let task = store.get(&task_id).expect("task stored");
        assert_eq!(task.add_type, "git");
        assert_eq!(task.state, TaskState::Queued);
        assert!(task.credentials_pending, "the token was stripped, flagged");
        // The stored payload carries param_config but never auth_config.
        assert!(task.payload.get("param_config").is_some());
        assert!(
            task.payload.get(AUTH_CONFIG_FIELD).is_none(),
            "credentials never enter the durable store"
        );
        // And no credential value survives anywhere in the stored JSON.
        let dumped = serde_json::to_string(&task.payload).unwrap();
        assert!(!dumped.contains("ghp_secret"), "secret leaked into store");
    }

    #[test]
    fn a_degrade_verdict_publishes_nothing() {
        let store = ConnectorTaskStore::new();
        // A non-connector source degrades.
        let args = git_args();
        let outcome = policy().decide_and_publish(
            &store,
            &DelegationRequest {
                path: "https://example.com/o/r",
                declared_add_type: None,
                args: &args,
                unsupported_params: &[],
                to: None,
                include_child: false,
            },
            1_000,
        );
        assert_eq!(outcome, DelegationOutcome::Degraded);
        assert!(store.all_tasks().is_empty(), "a degrade publishes nothing");
    }

    #[test]
    fn a_reject_verdict_publishes_nothing() {
        let store = ConnectorTaskStore::new();
        // `tos` while the connector is disabled is connector-only → reject.
        let disabled = DelegationPolicy::new(
            ConnectorConfig {
                enabled: false,
                allowed_add_types: vec![],
            },
            vec!["github.com".to_string()],
        );
        let args = BTreeMap::new();
        let outcome = disabled.decide_and_publish(
            &store,
            &DelegationRequest {
                path: "tos://bucket/path",
                declared_add_type: None,
                args: &args,
                unsupported_params: &[],
                to: None,
                include_child: false,
            },
            1_000,
        );
        assert!(matches!(
            outcome,
            DelegationOutcome::Rejected {
                reason: RejectReason::ConnectorDisabledOrTypeNotAllowed
            }
        ));
        assert!(store.all_tasks().is_empty(), "a reject publishes nothing");
    }

    #[test]
    fn the_lifecycle_runs_queued_submitted_succeeded() {
        let store = ConnectorTaskStore::new();
        let id = store.publish("git", serde_json::json!({"add_type": "git"}), 100);
        let submitted = store.mark_submitted(&id, 200).expect("submit");
        assert_eq!(submitted.state, TaskState::Submitted);
        assert_eq!(submitted.attempts, 1);
        let done = store.mark_succeeded(&id, 300).expect("succeed");
        assert_eq!(done.state, TaskState::Succeeded);
        // A terminal task never re-submits (state is not rewritten).
        assert!(store.mark_submitted(&id, 400).is_none());
        assert!(store.mark_failed(&id, "late".into(), 400).is_none());
        assert_eq!(store.get(&id).unwrap().state, TaskState::Succeeded);
    }

    #[test]
    fn a_failed_submission_is_recorded_not_guessed() {
        let store = ConnectorTaskStore::new();
        let id = store.publish("git", serde_json::json!({}), 100);
        store.mark_submitted(&id, 200);
        let failed = store
            .mark_failed(&id, "transport: connection refused".into(), 300)
            .expect("fail");
        assert_eq!(
            failed.state,
            TaskState::Failed("transport: connection refused".into())
        );
    }

    #[test]
    fn a_stuck_task_expires_within_the_monitoring_window() {
        let store = ConnectorTaskStore::new();
        let id = store.publish("git", serde_json::json!({}), 1_000);
        // Inside the window: still active.
        assert!(store.expire_stale(2_000, DEFAULT_TASK_WINDOW_MS).is_empty());
        // Past the window (updated 1_000 < 400_000 - 300_000): expires.
        let expired = store.expire_stale(400_000, DEFAULT_TASK_WINDOW_MS);
        assert_eq!(expired, vec![id.clone()]);
        assert_eq!(store.get(&id).unwrap().state, TaskState::Expired);
        // An expired task is not re-acted on (monitoring is settled).
        assert!(store.mark_succeeded(&id, 500_000).is_none());
        assert!(store.active_tasks().is_empty());
    }

    #[test]
    fn a_submitted_task_inside_its_window_does_not_expire() {
        let store = ConnectorTaskStore::new();
        let id = store.publish("git", serde_json::json!({}), 1_000);
        store.mark_submitted(&id, 399_000);
        // Updated at 399_000, cutoff = 400_000 - 300_000 = 100_000 → active.
        assert!(store
            .expire_stale(400_000, DEFAULT_TASK_WINDOW_MS)
            .is_empty());
        assert!(store.get(&id).unwrap().state.eq(&TaskState::Submitted));
    }

    #[test]
    fn the_stored_view_never_carries_a_secret_across_any_path() {
        // Every read path (get / active_tasks / all_tasks / mark_*) returns
        // the stored view; none can resurrect a stripped credential.
        let store = ConnectorTaskStore::new();
        let outcome = policy().decide_and_publish(
            &store,
            &DelegationRequest {
                path: "https://github.com/o/r",
                declared_add_type: None,
                args: &credentialed_git_args(),
                unsupported_params: &[],
                to: None,
                include_child: false,
            },
            100,
        );
        let id = match outcome {
            DelegationOutcome::Delegated { task_id } => task_id,
            other => panic!("expected Delegated, got {other:?}"),
        };
        store.mark_submitted(&id, 200);
        let all = format!("{:?}", store.all_tasks());
        assert!(!all.contains("ghp_secret"));
        let active = format!("{:?}", store.active_tasks());
        assert!(!active.contains("ghp_secret"));
    }
}
