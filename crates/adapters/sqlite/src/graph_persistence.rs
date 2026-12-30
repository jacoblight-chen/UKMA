//! SQLite code graph persistence (Phase 11 S03, ADR-092).
//!
//! The shared graph lives in real SQL tables inside real transactions:
//! `code_graph` (content-addressed payloads), `code_graph_writer`
//! (single-writer leases, monotonic tokens) and `code_graph_outbox` /
//! `code_graph_outbox_ack` (a durable at-least-once outbox, deduplicated
//! per revision). `PRAGMA journal_mode = WAL` + `synchronous = FULL` give
//! the durability the kill-9 drill asks for: an append committed before a
//! crash survives, and the replay re-applies the same content-addressed
//! payload idempotently (same content ⇒ same etag).

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use code_intelligence::persistence::{etag_of, CodeGraphStore, PersistedCodeRevision, WriterLease};
use code_intelligence::{CodeError, CodeResult};
use rusqlite::{params, Connection, OptionalExtension};
use ukma_contracts::ScopeRef;

/// The DDL of the graph tables (idempotent).
const GRAPH_DDL: &str = "
CREATE TABLE IF NOT EXISTS code_graph (
    scope        TEXT    NOT NULL,
    repository   TEXT    NOT NULL,
    revision     TEXT    NOT NULL,
    payload      TEXT    NOT NULL,
    etag         TEXT    NOT NULL,
    revision_no  INTEGER NOT NULL,
    PRIMARY KEY (scope, repository, revision)
);
CREATE TABLE IF NOT EXISTS code_graph_writer (
    scope TEXT NOT NULL,
    owner TEXT NOT NULL,
    token INTEGER NOT NULL,
    PRIMARY KEY (scope)
);
CREATE TABLE IF NOT EXISTS code_graph_outbox (
    scope    TEXT NOT NULL,
    revision TEXT NOT NULL,
    payload  TEXT NOT NULL,
    PRIMARY KEY (scope, revision)
);
CREATE TABLE IF NOT EXISTS code_graph_outbox_ack (
    scope    TEXT NOT NULL,
    revision TEXT NOT NULL,
    PRIMARY KEY (scope, revision)
);
";

/// The schema versions this adapter can open: pre-versioning (`0`), the
/// original single-schema version (`1`) and the graph version (`2`).
const ACCEPTED_USER_VERSIONS: [i64; 3] = [0, 1, 2];
/// The user version this adapter sets on create (graph DDL applied).
const GRAPH_USER_VERSION: i64 = 2;

fn scope_key(scope: &ScopeRef) -> String {
    format!("{}\u{1f}{}", scope.tenant_id, scope.project_id)
}

fn internal(message: impl Into<String>) -> CodeError {
    CodeError::StorageUnavailable {
        reason: message.into(),
    }
}

/// The SQLite-backed code graph store.
///
/// Audit note (2026-12 L0–L5 inventory): the production composition wires the
/// in-memory / file graph stores; this durable store is exercised by the
/// integration tests (the persistent-graph arms). Kept: it is the durability
/// seam a deployment opts into, and its tests are the contract.
pub struct SqliteCodeGraphStore {
    path: PathBuf,
    connection: Mutex<Connection>,
}

impl std::fmt::Debug for SqliteCodeGraphStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SqliteCodeGraphStore")
            .field("path", &self.path)
            .finish()
    }
}

impl SqliteCodeGraphStore {
    /// Open (creating if absent) the graph database and apply the DDL.
    pub fn open(path: impl AsRef<Path>) -> CodeResult<Self> {
        let path = path.as_ref().to_path_buf();
        let connection = Connection::open(&path)
            .map_err(|error| internal(format!("cannot open sqlite database: {error}")))?;
        connection
            .pragma_update(None, "journal_mode", "WAL")
            .map_err(|error| internal(format!("journal_mode: {error}")))?;
        connection
            .pragma_update(None, "synchronous", "FULL")
            .map_err(|error| internal(format!("synchronous: {error}")))?;
        connection
            .execute_batch(GRAPH_DDL)
            .map_err(|error| internal(format!("apply DDL: {error}")))?;
        let user_version: i64 = {
            let mut statement = connection
                .prepare("PRAGMA user_version")
                .map_err(|error| internal(format!("user_version: {error}")))?;
            statement
                .query_row([], |row| row.get(0))
                .map_err(|error| internal(format!("user_version: {error}")))?
        };
        if !ACCEPTED_USER_VERSIONS.contains(&user_version) {
            return Err(internal(format!(
                "graph schema version {user_version} is not in {{0, 1, 2}}"
            )));
        }
        if user_version != GRAPH_USER_VERSION {
            connection
                .pragma_update(None, "user_version", GRAPH_USER_VERSION)
                .map_err(|error| internal(format!("user_version: {error}")))?;
        }
        Ok(Self {
            path,
            connection: Mutex::new(connection),
        })
    }

    /// The database file this store writes.
    pub fn path(&self) -> &Path {
        &self.path
    }

    fn lock_connection(&self) -> CodeResult<std::sync::MutexGuard<'_, Connection>> {
        self.connection
            .lock()
            .map_err(|_| internal("graph store connection lock poisoned"))
    }
}

impl CodeGraphStore for SqliteCodeGraphStore {
    fn backend(&self) -> &'static str {
        "sqlite"
    }

    fn claim_writer(&self, scope: &ScopeRef, owner: &str) -> CodeResult<WriterLease> {
        let mut connection = self.lock_connection()?;
        let transaction = connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|error| internal(format!("begin: {error}")))?;
        let key = scope_key(scope);
        let current: Option<i64> = transaction
            .query_row(
                "SELECT token FROM code_graph_writer WHERE scope = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| internal(format!("read lease: {error}")))?;
        let token = current.unwrap_or(0) + 1;
        transaction
            .execute(
                "INSERT INTO code_graph_writer (scope, owner, token) VALUES (?1, ?2, ?3)
                 ON CONFLICT(scope) DO UPDATE SET owner = excluded.owner, token = excluded.token",
                params![key, owner, token],
            )
            .map_err(|error| internal(format!("write lease: {error}")))?;
        transaction
            .commit()
            .map_err(|error| internal(format!("commit: {error}")))?;
        Ok(WriterLease {
            owner: owner.to_string(),
            token: token as u64,
        })
    }

    fn save_revision(
        &self,
        scope: &ScopeRef,
        lease: &WriterLease,
        revision: &PersistedCodeRevision,
        expected_etag: Option<&str>,
    ) -> CodeResult<String> {
        let mut connection = self.lock_connection()?;
        let transaction = connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|error| internal(format!("begin: {error}")))?;
        let key = scope_key(scope);
        // Fencing: a lease older than the stored token is stale.
        let current_token: Option<i64> = transaction
            .query_row(
                "SELECT token FROM code_graph_writer WHERE scope = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| internal(format!("read lease: {error}")))?;
        if let Some(current) = current_token {
            if current > lease.token as i64 {
                transaction
                    .rollback()
                    .map_err(|error| internal(format!("rollback: {error}")))?;
                return Err(CodeError::WriterFenced {
                    owner: lease.owner.clone(),
                });
            }
        }
        let raw = serde_json::to_string(revision)
            .map_err(|error| internal(format!("persist payload: {error}")))?;
        let etag = etag_of(
            &format!(
                "{key}\u{1f}{}{}",
                revision.repository_id, revision.revision_id
            ),
            &raw,
        );
        let stored: Option<String> = transaction
            .query_row(
                "SELECT etag FROM code_graph WHERE scope = ?1 AND repository = ?2 AND revision = ?3",
                params![key, revision.repository_id, revision.revision_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| internal(format!("read etag: {error}")))?;
        match (stored, expected_etag) {
            (None, None) => {}
            (None, Some(expected)) => {
                transaction
                    .rollback()
                    .map_err(|error| internal(format!("rollback: {error}")))?;
                return Err(CodeError::EtagMismatch {
                    expected: expected.to_string(),
                    actual: String::new(),
                });
            }
            (Some(actual), Some(expected)) if actual != expected => {
                transaction
                    .rollback()
                    .map_err(|error| internal(format!("rollback: {error}")))?;
                return Err(CodeError::EtagMismatch {
                    expected: expected.to_string(),
                    actual,
                });
            }
            _ => {}
        }
        let revision_no: i64 = transaction
            .query_row(
                "SELECT COALESCE(MAX(revision_no), 0) FROM code_graph WHERE scope = ?1 AND repository = ?2",
                params![key, revision.repository_id],
                |row| row.get::<_, i64>(0),
            )
            .map_err(|error| internal(format!("read revision no: {error}")))?
            + 1;
        transaction
            .execute(
                "INSERT INTO code_graph (scope, repository, revision, payload, etag, revision_no)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(scope, repository, revision) DO UPDATE SET
                     payload = excluded.payload,
                     etag = excluded.etag,
                     revision_no = excluded.revision_no",
                params![
                    key,
                    revision.repository_id,
                    revision.revision_id,
                    raw,
                    etag,
                    revision_no
                ],
            )
            .map_err(|error| internal(format!("write revision: {error}")))?;
        transaction
            .commit()
            .map_err(|error| internal(format!("commit: {error}")))?;
        Ok(etag)
    }

    fn revision_etag(
        &self,
        scope: &ScopeRef,
        repository_id: &str,
        revision_id: &str,
    ) -> CodeResult<Option<String>> {
        let connection = self.lock_connection()?;
        connection
            .query_row(
                "SELECT etag FROM code_graph WHERE scope = ?1 AND repository = ?2 AND revision = ?3",
                params![scope_key(scope), repository_id, revision_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| internal(format!("read etag: {error}")))
    }

    fn load_revision(
        &self,
        scope: &ScopeRef,
        repository_id: &str,
        revision_id: &str,
    ) -> CodeResult<Option<PersistedCodeRevision>> {
        let connection = self.lock_connection()?;
        let raw: Option<String> = connection
            .query_row(
                "SELECT payload FROM code_graph WHERE scope = ?1 AND repository = ?2 AND revision = ?3",
                params![scope_key(scope), repository_id, revision_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| internal(format!("read payload: {error}")))?;
        let Some(raw) = raw else {
            return Ok(None);
        };
        serde_json::from_str(&raw)
            .map(Some)
            .map_err(|error| internal(format!("decode payload: {error}")))
    }

    fn list_revisions(
        &self,
        scope: &ScopeRef,
        repository_id: &str,
    ) -> CodeResult<Vec<PersistedCodeRevision>> {
        let connection = self.lock_connection()?;
        let mut statement = connection
            .prepare(
                "SELECT payload FROM code_graph
                 WHERE scope = ?1 AND repository = ?2
                 ORDER BY revision, etag",
            )
            .map_err(|error| internal(format!("prepare: {error}")))?;
        let rows = statement
            .query_map(params![scope_key(scope), repository_id], |row| {
                row.get::<_, String>(0)
            })
            .map_err(|error| internal(format!("query: {error}")))?;
        let mut revisions = Vec::new();
        for row in rows {
            let raw = row.map_err(|error| internal(format!("row: {error}")))?;
            revisions.push(
                serde_json::from_str(&raw)
                    .map_err(|error| internal(format!("decode payload: {error}")))?,
            );
        }
        Ok(revisions)
    }

    fn revision_count(&self, scope: &ScopeRef, repository_id: Option<&str>) -> CodeResult<u64> {
        let connection = self.lock_connection()?;
        let count: i64 = match repository_id {
            Some(repository_id) => connection
                .query_row(
                    "SELECT COUNT(*) FROM code_graph WHERE scope = ?1 AND repository = ?2",
                    params![scope_key(scope), repository_id],
                    |row| row.get(0),
                )
                .map_err(|error| internal(format!("count: {error}")))?,
            None => connection
                .query_row(
                    "SELECT COUNT(*) FROM code_graph WHERE scope = ?1",
                    params![scope_key(scope)],
                    |row| row.get(0),
                )
                .map_err(|error| internal(format!("count: {error}")))?,
        };
        Ok(count as u64)
    }

    fn outbox_append(&self, scope: &ScopeRef, revision: &PersistedCodeRevision) -> CodeResult<()> {
        let mut connection = self.lock_connection()?;
        let transaction = connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|error| internal(format!("begin: {error}")))?;
        let key = scope_key(scope);
        // Idempotent per revision id: an acked revision is not re-appended.
        let acked: bool = transaction
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM code_graph_outbox_ack
                              WHERE scope = ?1 AND revision = ?2)",
                params![key, revision.revision_id],
                |row| row.get::<_, bool>(0),
            )
            .map_err(|error| internal(format!("read ack: {error}")))?;
        if !acked {
            let raw = serde_json::to_string(revision)
                .map_err(|error| internal(format!("persist payload: {error}")))?;
            transaction
                .execute(
                    "INSERT INTO code_graph_outbox (scope, revision, payload)
                     VALUES (?1, ?2, ?3)
                     ON CONFLICT(scope, revision) DO UPDATE SET payload = excluded.payload",
                    params![key, revision.revision_id, raw],
                )
                .map_err(|error| internal(format!("write outbox: {error}")))?;
        }
        transaction
            .commit()
            .map_err(|error| internal(format!("commit: {error}")))?;
        Ok(())
    }

    fn outbox_pending(&self, scope: &ScopeRef) -> CodeResult<Vec<PersistedCodeRevision>> {
        let connection = self.lock_connection()?;
        let mut statement = connection
            .prepare(
                "SELECT o.payload FROM code_graph_outbox o
                 WHERE o.scope = ?1
                 AND NOT EXISTS (
                     SELECT 1 FROM code_graph_outbox_ack a
                     WHERE a.scope = o.scope AND a.revision = o.revision
                 )
                 ORDER BY o.revision",
            )
            .map_err(|error| internal(format!("prepare: {error}")))?;
        let rows = statement
            .query_map(params![scope_key(scope)], |row| row.get::<_, String>(0))
            .map_err(|error| internal(format!("query: {error}")))?;
        let mut pending = Vec::new();
        for row in rows {
            let raw = row.map_err(|error| internal(format!("row: {error}")))?;
            pending.push(
                serde_json::from_str(&raw)
                    .map_err(|error| internal(format!("decode payload: {error}")))?,
            );
        }
        Ok(pending)
    }

    fn outbox_ack(&self, scope: &ScopeRef, revision_id: &str) -> CodeResult<()> {
        let mut connection = self.lock_connection()?;
        let transaction = connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|error| internal(format!("begin: {error}")))?;
        transaction
            .execute(
                "INSERT INTO code_graph_outbox_ack (scope, revision)
                 VALUES (?1, ?2)
                 ON CONFLICT(scope, revision) DO NOTHING",
                params![scope_key(scope), revision_id],
            )
            .map_err(|error| internal(format!("write ack: {error}")))?;
        transaction
            .commit()
            .map_err(|error| internal(format!("commit: {error}")))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use code_intelligence::persistence::PERSISTED_REVISION_SCHEMA as SCHEMA_V1;
    use code_intelligence::CodeAnalysisManifest;
    use std::collections::BTreeMap;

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
            schema: SCHEMA_V1,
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

    fn temp_store() -> (SqliteCodeGraphStore, tempfile::TempDir) {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = SqliteCodeGraphStore::open(dir.path().join("graph.db")).expect("open");
        (store, dir)
    }

    #[test]
    fn the_store_survives_a_reopen() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("graph.db");
        let store = SqliteCodeGraphStore::open(&path).expect("open");
        let scope = scope();
        let lease = store.claim_writer(&scope, "worker-a").expect("lease");
        let payload = payload("repo", "abc", "main");
        store
            .save_revision(&scope, &lease, &payload, None)
            .expect("save");
        drop(store);
        // Reopen (a new process sees the committed content).
        let store = SqliteCodeGraphStore::open(&path).expect("reopen");
        assert_eq!(store.revision_count(&scope, None).expect("count"), 1);
        let loaded = store
            .load_revision(&scope, "repo", "abc")
            .expect("load")
            .expect("present");
        assert!(loaded.verify_fingerprint());
    }

    #[test]
    fn the_store_is_cas_and_fenced() {
        let (store, _dir) = temp_store();
        let scope = scope();
        let first = store.claim_writer(&scope, "worker-a").expect("lease");
        let second = store.claim_writer(&scope, "worker-b").expect("lease");
        let payload = payload("repo", "abc", "main");
        let err = store
            .save_revision(&scope, &first, &payload, None)
            .expect_err("fenced");
        // A fenced writer is an optimistic-concurrency mismatch on the wire:
        // the closed error registry has no `WRITER_FENCED` code, so the wire
        // code is `ETAG_MISMATCH` (the `WriterFenced` variant carries the owner).
        assert_eq!(err.code(), "ETAG_MISMATCH");
        let etag = store
            .save_revision(&scope, &second, &payload, None)
            .expect("save");
        let err = store
            .save_revision(&scope, &second, &payload, Some("stale"))
            .expect_err("cas");
        assert_eq!(err.code(), "ETAG_MISMATCH");
        // Content-addressed: the same content yields the same etag.
        assert_eq!(
            store
                .save_revision(&scope, &second, &payload, Some(&etag))
                .expect("replay"),
            etag
        );
    }

    #[test]
    fn the_outbox_replays_after_a_crash() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("graph.db");
        // Append without ack, then "crash" (drop without acking).
        let store = SqliteCodeGraphStore::open(&path).expect("open");
        let scope = scope();
        let payload = payload("repo", "abc", "main");
        store.outbox_append(&scope, &payload).expect("append");
        drop(store);
        // Reopen: the pending entry survives and replays idempotently.
        let store = SqliteCodeGraphStore::open(&path).expect("reopen");
        let pending = store.outbox_pending(&scope).expect("pending");
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].revision_id, "abc");
        // Re-apply (same content ⇒ same etag ⇒ idempotent) and ack.
        let lease = store.claim_writer(&scope, "worker-b").expect("lease");
        let etag = store
            .save_revision(&scope, &lease, &pending[0], None)
            .expect("replay save");
        store.outbox_ack(&scope, "abc").expect("ack");
        assert!(store.outbox_pending(&scope).expect("pending").is_empty());
        assert_eq!(
            store
                .revision_etag(&scope, "repo", "abc")
                .expect("etag")
                .expect("present"),
            etag
        );
    }
}
