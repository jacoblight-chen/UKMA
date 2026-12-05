//! Persistent code graph (Phase 11 S03, ADR-092).
//!
//! The code index is a derived projection (§32.3), but the *content* of the
//! index is deterministic: the same source file always yields the same
//! symbols. So a shared, persistent graph is the canonical payload of each
//! analyzed revision — the manifest plus the node and edge content it
//! derived. This module provides:
//!
//! - [`PersistedCodeRevision`]: the serde payload of one revision, keyed by
//!   `(tenant, project, repository, revision)`;
//! - [`CodeGraphStore`]: the persistence port — optimistic concurrency
//!   (etag CAS), single-writer fencing (monotonic lease token), and a
//!   transactional outbox (durable at-least-once, deduplicated per
//!   revision; `kill -9` replay re-applies the same payload idempotently);
//! - [`InMemoryCodeGraphStore`]: the development adapter; it makes no
//!   durability or cross-process claims.
//!
//! Honesty: the port never parses. Restore is a reload of the payload; when
//! a persisted payload fails validation (schema version, fingerprint, or
//! source-set mismatch) the caller verifies it with
//! [`PersistedCodeRevision::verify_fingerprint`] and the service's recovery
//! is a re-parse. A *stale* payload is a historical record (stale-not-delete)
//! and is never an error: the reader re-parses and re-persists.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use sha2::{Digest, Sha256};
use ukma_contracts::ScopeRef;

use crate::domain::RouteBinding;
use crate::synthesis::SynthesizedEdge;
use crate::{CodeAnalysisManifest, CodeEdge, CodeError, CodeResult, Symbol};

/// Payload schema version of a persisted revision.
pub const PERSISTED_REVISION_SCHEMA: u32 = 1;

/// The canonical payload of one analyzed revision.
///
/// Content-addressed: the etag a store derives from it is a function of the
/// key plus this content, so a replayed save is a no-op as far as the etag
/// is concerned (the `kill -9` outbox replay is idempotent).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PersistedCodeRevision {
    /// Payload schema version.
    pub schema: u32,
    /// The owning scope.
    pub scope: ScopeRef,
    /// The repository.
    pub repository_id: String,
    /// The revision (commit SHA or content-addressed dirty id).
    pub revision_id: String,
    /// The index generation that produced this payload.
    pub generation: String,
    /// Fingerprint of the payload content (sha256 hex).
    pub fingerprint: String,
    /// Staleness at write time (stale-not-delete: a stale payload is
    /// persisted, and a reader re-parses on restore).
    pub stale: bool,
    /// The authoritative manifest.
    pub manifest: CodeAnalysisManifest,
    /// Nodes (symbols), keyed by id.
    pub symbols: Vec<Symbol>,
    /// Edges.
    pub edges: Vec<CodeEdge>,
    /// Framework route bindings.
    pub routes: Vec<RouteBinding>,
    /// Synthesized dynamic-dispatch / bridge edges.
    pub synthesized: Vec<SynthesizedEdge>,
    /// Wall-clock the synthesis spent (ms).
    pub synthesis_elapsed_ms: u64,
    /// Synthesizers deferred by the budget.
    pub synthesis_deferred: usize,
    /// Indexed source content (path to content), so a restore needs no
    /// source access.
    pub sources: BTreeMap<String, String>,
}

impl PersistedCodeRevision {
    /// The content fingerprint: sha256 hex of the canonical JSON with the
    /// fingerprint field blanked.
    pub fn compute_fingerprint(&self) -> String {
        let mut copy = self.clone();
        copy.fingerprint.clear();
        let raw = serde_json::to_string(&copy).expect("payload serialises");
        sha256_hex(raw.as_bytes())
    }

    /// Whether the stored fingerprint matches the content.
    pub fn verify_fingerprint(&self) -> bool {
        self.fingerprint == self.compute_fingerprint()
    }

    /// The payload with its fingerprint set.
    pub fn with_fingerprint(mut self) -> Self {
        self.fingerprint = self.compute_fingerprint();
        self
    }
}

/// A single-writer lease for one scope.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WriterLease {
    /// The writer identity (a daemon or process id).
    pub owner: String,
    /// The monotonically increasing token within the scope.
    pub token: u64,
}

/// The persistence port of the code graph.
///
/// Concurrency: saves are optimistic (etag CAS); a writer lease is fenced —
/// once a newer lease has been claimed for the scope, a save with the older
/// lease is rejected ([`CodeError::WriterFenced`]). The outbox is
/// transactional: append and ack are idempotent per revision, so a writer
/// killed before the ack is replayed by re-applying the same payload.
pub trait CodeGraphStore: Send + Sync {
    /// The stable backend name (`memory`, `sqlite`, `postgres`).
    fn backend(&self) -> &'static str;

    /// Claim a writer lease for the scope; the token is strictly
    /// monotonic.
    fn claim_writer(&self, scope: &ScopeRef, owner: &str) -> CodeResult<WriterLease>;

    /// Save a revision with optimistic concurrency. `expected_etag` `None`
    /// means create-or-replace; `Some` must match the stored etag or
    /// [`CodeError::EtagMismatch`] is returned. The etag is
    /// content-addressed: the same content always yields the same etag, so
    /// a replayed save is a no-op as far as the etag is concerned.
    fn save_revision(
        &self,
        scope: &ScopeRef,
        lease: &WriterLease,
        revision: &PersistedCodeRevision,
        expected_etag: Option<&str>,
    ) -> CodeResult<String>;

    /// The etag currently stored for the revision, if any.
    fn revision_etag(
        &self,
        scope: &ScopeRef,
        repository_id: &str,
        revision_id: &str,
    ) -> CodeResult<Option<String>>;

    /// Load a revision; `None` when absent.
    fn load_revision(
        &self,
        scope: &ScopeRef,
        repository_id: &str,
        revision_id: &str,
    ) -> CodeResult<Option<PersistedCodeRevision>>;

    /// All revisions of one repository, ordered by (revision id, etag).
    fn list_revisions(
        &self,
        scope: &ScopeRef,
        repository_id: &str,
    ) -> CodeResult<Vec<PersistedCodeRevision>>;

    /// The number of persisted revisions, all repositories of the scope, or
    /// one repository when given.
    fn revision_count(&self, scope: &ScopeRef, repository_id: Option<&str>) -> CodeResult<u64>;

    /// Append a revision to the outbox (idempotent per revision id).
    fn outbox_append(&self, scope: &ScopeRef, revision: &PersistedCodeRevision) -> CodeResult<()>;

    /// The outbox entries not yet acked (the `kill -9` replay set).
    fn outbox_pending(&self, scope: &ScopeRef) -> CodeResult<Vec<PersistedCodeRevision>>;

    /// Ack an outbox revision (idempotent).
    fn outbox_ack(&self, scope: &ScopeRef, revision_id: &str) -> CodeResult<()>;
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The etag of a stored revision: content-addressed, so a replayed save
/// yields the same etag.
pub fn etag_of(key: &str, raw: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(key.as_bytes());
    hasher.update(raw.as_bytes());
    let digest = hasher.finalize();
    digest
        .iter()
        .take(8)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn scope_key(scope: &ScopeRef) -> String {
    format!("{}\u{1f}{}", scope.tenant_id, scope.project_id)
}

fn revision_key(scope: &ScopeRef, repository_id: &str, revision_id: &str) -> String {
    format!(
        "{}\u{1f}{repository_id}\u{1f}{revision_id}",
        scope_key(scope)
    )
}

#[derive(Debug, Default)]
struct InMemoryGraphInner {
    /// key -> (payload, etag, revision counter).
    revisions: BTreeMap<String, (PersistedCodeRevision, String, u64)>,
    /// scope key -> current lease.
    writer: BTreeMap<String, WriterLease>,
    /// scope key -> revision_id -> pending payload.
    outbox: BTreeMap<String, BTreeMap<String, PersistedCodeRevision>>,
    /// scope key -> acked revision ids.
    outbox_acked: BTreeMap<String, BTreeSet<String>>,
}

/// The in-memory development adapter of the code graph port.
///
/// It makes **no** durability or cross-process claims: dropping it loses the
/// graph, which is exactly the honest shape of the development profile.
#[derive(Debug, Default)]
pub struct InMemoryCodeGraphStore {
    inner: Mutex<InMemoryGraphInner>,
}

impl InMemoryCodeGraphStore {
    /// An empty store.
    pub fn new() -> Self {
        Self::default()
    }
}

impl CodeGraphStore for InMemoryCodeGraphStore {
    fn backend(&self) -> &'static str {
        "memory"
    }

    fn claim_writer(&self, scope: &ScopeRef, owner: &str) -> CodeResult<WriterLease> {
        let mut inner = self.lock_inner();
        let key = scope_key(scope);
        let token = inner
            .writer
            .get(&key)
            .map(|lease| lease.token + 1)
            .unwrap_or(1);
        let lease = WriterLease {
            owner: owner.to_string(),
            token,
        };
        inner.writer.insert(key, lease.clone());
        Ok(lease)
    }

    fn save_revision(
        &self,
        scope: &ScopeRef,
        lease: &WriterLease,
        revision: &PersistedCodeRevision,
        expected_etag: Option<&str>,
    ) -> CodeResult<String> {
        let mut inner = self.lock_inner();
        // Fencing: a lease older than the scope's current lease is stale.
        if let Some(current) = inner.writer.get(&scope_key(scope)) {
            if current.token > lease.token {
                return Err(CodeError::WriterFenced {
                    owner: lease.owner.clone(),
                });
            }
        }
        let key = revision_key(scope, &revision.repository_id, &revision.revision_id);
        let raw =
            serde_json::to_string(revision).map_err(|error| CodeError::StorageUnavailable {
                reason: format!("persist payload: {error}"),
            })?;
        let etag = etag_of(&key, &raw);
        let current = inner.revisions.get(&key).map(|(_, etag, _)| etag.clone());
        match (current, expected_etag) {
            (None, None) => {}
            (None, Some(expected)) => {
                return Err(CodeError::EtagMismatch {
                    expected: expected.to_string(),
                    actual: String::new(),
                })
            }
            (Some(actual), Some(expected)) if actual != expected => {
                return Err(CodeError::EtagMismatch {
                    expected: expected.to_string(),
                    actual,
                })
            }
            _ => {}
        }
        let counter = inner
            .revisions
            .get(&key)
            .map(|(_, _, counter)| counter + 1)
            .unwrap_or(1);
        inner
            .revisions
            .insert(key, (revision.clone(), etag.clone(), counter));
        Ok(etag)
    }

    fn revision_etag(
        &self,
        scope: &ScopeRef,
        repository_id: &str,
        revision_id: &str,
    ) -> CodeResult<Option<String>> {
        let inner = self.lock_inner();
        Ok(inner
            .revisions
            .get(&revision_key(scope, repository_id, revision_id))
            .map(|(_, etag, _)| etag.clone()))
    }

    fn load_revision(
        &self,
        scope: &ScopeRef,
        repository_id: &str,
        revision_id: &str,
    ) -> CodeResult<Option<PersistedCodeRevision>> {
        let inner = self.lock_inner();
        Ok(inner
            .revisions
            .get(&revision_key(scope, repository_id, revision_id))
            .map(|(payload, _, _)| payload.clone()))
    }

    fn list_revisions(
        &self,
        scope: &ScopeRef,
        repository_id: &str,
    ) -> CodeResult<Vec<PersistedCodeRevision>> {
        let inner = self.lock_inner();
        let prefix = format!("{}\u{1f}{repository_id}\u{1f}", scope_key(scope));
        let mut revisions = inner
            .revisions
            .iter()
            .filter(|(key, _)| key.starts_with(&prefix))
            .map(|(_, (payload, _, _))| payload.clone())
            .collect::<Vec<_>>();
        revisions.sort_by(|left, right| {
            (left.revision_id.as_str(), left.fingerprint.as_str())
                .cmp(&(right.revision_id.as_str(), right.fingerprint.as_str()))
        });
        Ok(revisions)
    }

    fn revision_count(&self, scope: &ScopeRef, repository_id: Option<&str>) -> CodeResult<u64> {
        let inner = self.lock_inner();
        let scope_prefix = format!("{}\u{1f}", scope_key(scope));
        let count = inner
            .revisions
            .keys()
            .filter(|key| key.starts_with(&scope_prefix))
            .filter(|key| match repository_id {
                Some(repository_id) => {
                    key.starts_with(&format!("{}\u{1f}{repository_id}\u{1f}", scope_key(scope)))
                }
                None => true,
            })
            .count();
        Ok(count as u64)
    }

    fn outbox_append(&self, scope: &ScopeRef, revision: &PersistedCodeRevision) -> CodeResult<()> {
        let mut inner = self.lock_inner();
        let key = scope_key(scope);
        // Idempotent per revision id: an acked revision is not re-appended.
        let acked = inner
            .outbox_acked
            .get(&key)
            .map(|set| set.contains(&revision.revision_id))
            .unwrap_or(false);
        if !acked {
            inner
                .outbox
                .entry(key)
                .or_default()
                .insert(revision.revision_id.clone(), revision.clone());
        }
        Ok(())
    }

    fn outbox_pending(&self, scope: &ScopeRef) -> CodeResult<Vec<PersistedCodeRevision>> {
        let inner = self.lock_inner();
        let key = scope_key(scope);
        let acked = inner.outbox_acked.get(&key).cloned().unwrap_or_default();
        let pending = inner
            .outbox
            .get(&key)
            .map(|entries| {
                entries
                    .iter()
                    .filter(|(id, _)| !acked.contains(id.as_str()))
                    .map(|(_, payload)| payload.clone())
                    .collect()
            })
            .unwrap_or_default();
        Ok(pending)
    }

    fn outbox_ack(&self, scope: &ScopeRef, revision_id: &str) -> CodeResult<()> {
        let mut inner = self.lock_inner();
        let key = scope_key(scope);
        inner
            .outbox_acked
            .entry(key)
            .or_default()
            .insert(revision_id.to_string());
        Ok(())
    }
}

impl InMemoryCodeGraphStore {
    fn lock_inner(&self) -> std::sync::MutexGuard<'_, InMemoryGraphInner> {
        self.inner.lock().expect("graph store lock poisoned")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scope() -> ScopeRef {
        ScopeRef {
            tenant_id: "tenant-a".into(),
            project_id: "project-a".into(),
            repo_id: None,
            workspace_id: None,
            agent_id: None,
            session_id: None,
        }
    }

    fn payload(repository: &str, revision: &str, marker: &str) -> PersistedCodeRevision {
        PersistedCodeRevision {
            schema: PERSISTED_REVISION_SCHEMA,
            scope: scope(),
            repository_id: repository.into(),
            revision_id: revision.into(),
            generation: "gen-test".into(),
            fingerprint: String::new(),
            stale: false,
            manifest: CodeAnalysisManifest {
                repository_id: repository.into(),
                commit_sha: revision.into(),
                parser_profile: "ukma".into(),
                indexed_files: 1,
                skipped_files: 0,
                diagnostics: Vec::new(),
                graph_generation: "gen-test".into(),
            },
            symbols: Vec::new(),
            edges: Vec::new(),
            routes: Vec::new(),
            synthesized: Vec::new(),
            synthesis_elapsed_ms: 1,
            synthesis_deferred: 0,
            sources: BTreeMap::from([(format!("{marker}.rs"), format!("fn {marker}() {{}}"))]),
        }
        .with_fingerprint()
    }

    #[test]
    fn the_fingerprint_detects_tampering() {
        let payload = payload("repo", "abc", "main");
        assert!(payload.verify_fingerprint());
        let mut tampered = payload.clone();
        tampered
            .sources
            .insert("tampered.rs".into(), "fn t() {}".into());
        assert!(!tampered.verify_fingerprint());
    }

    #[test]
    fn saves_are_content_addressed_and_cas() {
        let store = InMemoryCodeGraphStore::new();
        let scope = scope();
        let lease = store.claim_writer(&scope, "worker-a").unwrap();
        let payload = payload("repo", "abc", "main");
        let etag = store.save_revision(&scope, &lease, &payload, None).unwrap();
        // The same content yields the same etag (idempotent replay).
        let again = store
            .save_revision(&scope, &lease, &payload, Some(&etag))
            .unwrap();
        assert_eq!(etag, again);
        // A different etag is rejected.
        let err = store
            .save_revision(&scope, &lease, &payload, Some("stale-etag"))
            .unwrap_err();
        assert_eq!(err.code(), "ETAG_MISMATCH");
    }

    #[test]
    fn leases_are_fenced_monotonically() {
        let store = InMemoryCodeGraphStore::new();
        let scope = scope();
        let first = store.claim_writer(&scope, "worker-a").unwrap();
        let second = store.claim_writer(&scope, "worker-b").unwrap();
        assert_eq!(first.token, 1);
        assert_eq!(second.token, 2);
        let payload = payload("repo", "abc", "main");
        // A fenced save is an optimistic-concurrency mismatch; the closed
        // error registry has no `WRITER_FENCED` code, so the wire code is
        // `ETAG_MISMATCH` (the `WriterFenced` variant carries the owner).
        let err = store
            .save_revision(&scope, &first, &payload, None)
            .unwrap_err();
        assert_eq!(err.code(), "ETAG_MISMATCH");
        assert!(
            matches!(err, CodeError::WriterFenced { .. }),
            "the error is the fenced-writer variant: {err:?}"
        );
        assert!(store.save_revision(&scope, &second, &payload, None).is_ok());
    }

    #[test]
    fn the_outbox_replays_idempotently_and_acks() {
        let store = InMemoryCodeGraphStore::new();
        let scope = scope();
        let payload = payload("repo", "abc", "main");
        store.outbox_append(&scope, &payload).unwrap();
        assert_eq!(store.outbox_pending(&scope).unwrap().len(), 1);
        // A second append of the same revision is a no-op.
        store.outbox_append(&scope, &payload).unwrap();
        assert_eq!(store.outbox_pending(&scope).unwrap().len(), 1);
        store.outbox_ack(&scope, "abc").unwrap();
        assert!(store.outbox_pending(&scope).unwrap().is_empty());
        // An ack is idempotent, and an acked revision does not re-append.
        store.outbox_ack(&scope, "abc").unwrap();
        store.outbox_append(&scope, &payload).unwrap();
        assert!(store.outbox_pending(&scope).unwrap().is_empty());
    }
}
