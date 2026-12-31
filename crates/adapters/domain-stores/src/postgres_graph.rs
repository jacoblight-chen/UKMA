//! PostgreSQL code graph persistence (Phase 11 S03, ADR-092).
//!
//! The same four tables and the same semantics as the SQLite graph store
//! (`code_graph`, `code_graph_writer`, `code_graph_outbox`,
//! `code_graph_outbox_ack`), so a profile C deployment and a profile A/B
//! deployment exchange the same payloads. Durability comes from real SQL
//! transactions on a real server: an outbox append committed before a crash
//! survives, and the replay re-applies the same content-addressed payload
//! idempotently (same content ⇒ same etag).
//!
//! The graph tables use the same two-part scope key
//! (`tenant \u{1f} project`) as the SQLite graph store — the six-part
//! `scope_key` is the main store's business and stays a separate
//! namespace.

use std::sync::Mutex;

use code_intelligence::persistence::{etag_of, CodeGraphStore, PersistedCodeRevision, WriterLease};
use code_intelligence::{CodeError, CodeResult};
use postgres::{Client, NoTls};
use ukma_contracts::ScopeRef;

/// Advisory lock key that serialises the graph DDL across processes
/// (distinct from the main store's `DDL_LOCK_KEY`).
const GRAPH_DDL_LOCK_KEY: i64 = 9_156_002;

/// The DDL version of the graph tables this adapter knows. The type matches
/// the `graph_ddl.version` column (`INTEGER`): the server infers the
/// parameter type from the insert target, and an `i64` parameter against an
/// `Int4` column is a client-side type refusal (`WrongType`).
const GRAPH_DDL_VERSION: i32 = 1;

/// The DDL of the graph tables (idempotent).
const GRAPH_DDL: &str = "
CREATE TABLE IF NOT EXISTS code_graph (
    scope        TEXT    NOT NULL,
    repository   TEXT    NOT NULL,
    revision     TEXT    NOT NULL,
    payload      TEXT    NOT NULL,
    etag         TEXT    NOT NULL,
    revision_no  BIGINT  NOT NULL,
    PRIMARY KEY (scope, repository, revision)
);
CREATE TABLE IF NOT EXISTS code_graph_writer (
    scope TEXT NOT NULL,
    owner TEXT NOT NULL,
    token BIGINT NOT NULL,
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
CREATE TABLE IF NOT EXISTS graph_ddl (
    id      INTEGER PRIMARY KEY CHECK (id = 1),
    version INTEGER NOT NULL
);
";

fn scope_key(scope: &ScopeRef) -> String {
    format!("{}\u{1f}{}", scope.tenant_id, scope.project_id)
}

fn internal(message: impl Into<String>) -> CodeError {
    CodeError::StorageUnavailable {
        reason: message.into(),
    }
}

fn to_code(error: postgres::Error) -> CodeError {
    internal(format!("postgres: {error}"))
}

/// The PostgreSQL-backed code graph store.
///
/// Audit note (2026-12 L0–L5 inventory): the production composition wires the
/// in-memory / file graph stores; this durable store is exercised by the
/// integration tests (the persistent-graph arms). Kept: it is the durability
/// seam a deployment opts into, and its tests are the contract.
pub struct PostgresCodeGraphStore {
    dsn: String,
    client: Mutex<Client>,
}

impl std::fmt::Debug for PostgresCodeGraphStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PostgresCodeGraphStore")
            .field("dsn", &ukma_adapter_postgres::dsn_hint(&self.dsn))
            .finish()
    }
}

impl PostgresCodeGraphStore {
    /// Connect and apply the graph DDL. One connection, owned by the store,
    /// exactly like [`ukma_adapter_postgres::PostgresStore`].
    ///
    /// # Errors
    /// Returns [`CodeError::StorageUnavailable`] when the server is
    /// unreachable, the DDL cannot be applied, or the stored schema version
    /// is newer than this adapter.
    pub fn connect(dsn: &str) -> CodeResult<Self> {
        let mut client = Client::connect(dsn, NoTls)
            .map_err(|error| internal(format!("cannot connect to `{dsn}`: {error}")))?;
        // `CREATE TABLE IF NOT EXISTS` is not atomic against a concurrent
        // creator, so the first connections of a process race on the catalogue.
        // An advisory lock serialises the DDL without serialising traffic.
        client
            .execute("SELECT pg_advisory_lock($1)", &[&GRAPH_DDL_LOCK_KEY])
            .map_err(to_code)?;
        // The DDL runs first (idempotent, advisory-locked): the version table
        // must exist before it can be read, so a first-ever connection would
        // otherwise fail on a missing `graph_ddl` relation. Creating the
        // tables is a no-op when a (possibly newer) schema is already there,
        // so the version gate below stays the single refusal point.
        client.batch_execute(GRAPH_DDL).map_err(to_code)?;
        // A schema version newer than this adapter's is refused rather than
        // silently reset (the mirror of the SQLite `user_version` gate).
        let stored: Option<i32> = client
            .query_opt("SELECT version FROM graph_ddl WHERE id = 1", &[])
            .map_err(to_code)?
            .map(|row| row.get::<_, i32>(0));
        if let Some(version) = stored {
            if version > GRAPH_DDL_VERSION {
                let _ = client.execute("SELECT pg_advisory_unlock($1)", &[&GRAPH_DDL_LOCK_KEY]);
                return Err(internal(format!(
                    "graph schema version {version} is newer than {GRAPH_DDL_VERSION}"
                )));
            }
        }
        client
            .execute(
                "INSERT INTO graph_ddl (id, version) VALUES (1, $1)
                 ON CONFLICT(id) DO UPDATE SET version = excluded.version",
                &[&GRAPH_DDL_VERSION],
            )
            .map_err(to_code)?;
        let _ = client.execute("SELECT pg_advisory_unlock($1)", &[&GRAPH_DDL_LOCK_KEY]);
        Ok(Self {
            dsn: dsn.to_string(),
            client: Mutex::new(client),
        })
    }

    /// DSN this store was opened with.
    pub fn dsn(&self) -> &str {
        &self.dsn
    }

    /// Deletes every row of one scope in the graph tables. Used by tests and
    /// by the cutover runbook; it is scope-keyed, so it can never touch
    /// another tenant's data.
    ///
    /// # Errors
    /// Returns the underlying SQL error.
    pub fn purge_graph_scope(&self, scope: &ScopeRef) -> CodeResult<u64> {
        let mut client = self.lock_client()?;
        let key = scope_key(scope);
        let mut removed = 0u64;
        for table in [
            "code_graph",
            "code_graph_writer",
            "code_graph_outbox",
            "code_graph_outbox_ack",
        ] {
            let sql = format!("DELETE FROM {table} WHERE scope = $1");
            removed += client.execute(&sql, &[&key]).map_err(to_code)?;
        }
        Ok(removed)
    }

    fn lock_client(&self) -> CodeResult<std::sync::MutexGuard<'_, Client>> {
        self.client
            .lock()
            .map_err(|_| internal("graph store connection lock poisoned"))
    }
}

impl CodeGraphStore for PostgresCodeGraphStore {
    fn backend(&self) -> &'static str {
        "postgres"
    }

    fn claim_writer(&self, scope: &ScopeRef, owner: &str) -> CodeResult<WriterLease> {
        let mut client = self.lock_client()?;
        let mut transaction = client.transaction().map_err(to_code)?;
        let key = scope_key(scope);
        let current: Option<i64> = transaction
            .query_opt(
                "SELECT token FROM code_graph_writer WHERE scope = $1 FOR UPDATE",
                &[&key],
            )
            .map_err(to_code)?
            .map(|row| row.get::<_, i64>(0));
        let token = current.unwrap_or(0) + 1;
        transaction
            .execute(
                "INSERT INTO code_graph_writer (scope, owner, token) VALUES ($1, $2, $3)
                 ON CONFLICT (scope) DO UPDATE SET owner = excluded.owner, token = excluded.token",
                &[&key, &owner, &token],
            )
            .map_err(to_code)?;
        transaction.commit().map_err(to_code)?;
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
        let mut client = self.lock_client()?;
        let mut transaction = client.transaction().map_err(to_code)?;
        let key = scope_key(scope);
        // Fencing: a lease older than the stored token is stale.
        let current_token: Option<i64> = transaction
            .query_opt(
                "SELECT token FROM code_graph_writer WHERE scope = $1 FOR UPDATE",
                &[&key],
            )
            .map_err(to_code)?
            .map(|row| row.get::<_, i64>(0));
        if let Some(current) = current_token {
            if current > lease.token as i64 {
                let _ = transaction.rollback();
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
            .query_opt(
                "SELECT etag FROM code_graph
                 WHERE scope = $1 AND repository = $2 AND revision = $3 FOR UPDATE",
                &[&key, &revision.repository_id, &revision.revision_id],
            )
            .map_err(to_code)?
            .map(|row| row.get::<_, String>(0));
        match (stored, expected_etag) {
            (None, None) => {}
            (None, Some(expected)) => {
                let _ = transaction.rollback();
                return Err(CodeError::EtagMismatch {
                    expected: expected.to_string(),
                    actual: String::new(),
                });
            }
            (Some(actual), Some(expected)) if actual != expected => {
                let _ = transaction.rollback();
                return Err(CodeError::EtagMismatch {
                    expected: expected.to_string(),
                    actual,
                });
            }
            _ => {}
        }
        let revision_no: i64 = transaction
            .query(
                "SELECT COALESCE(MAX(revision_no), 0)
                 FROM code_graph WHERE scope = $1 AND repository = $2",
                &[&key, &revision.repository_id],
            )
            .map_err(to_code)?
            .into_iter()
            .next()
            .map(|row| row.get::<_, i64>(0))
            .unwrap_or(0)
            + 1;
        transaction
            .execute(
                "INSERT INTO code_graph (scope, repository, revision, payload, etag, revision_no)
                 VALUES ($1, $2, $3, $4, $5, $6)
                 ON CONFLICT (scope, repository, revision) DO UPDATE SET
                     payload = excluded.payload,
                     etag = excluded.etag,
                     revision_no = excluded.revision_no",
                &[
                    &key,
                    &revision.repository_id,
                    &revision.revision_id,
                    &raw,
                    &etag,
                    &revision_no,
                ],
            )
            .map_err(to_code)?;
        transaction.commit().map_err(to_code)?;
        Ok(etag)
    }

    fn revision_etag(
        &self,
        scope: &ScopeRef,
        repository_id: &str,
        revision_id: &str,
    ) -> CodeResult<Option<String>> {
        let mut client = self.lock_client()?;
        let row = client
            .query_opt(
                "SELECT etag FROM code_graph
                 WHERE scope = $1 AND repository = $2 AND revision = $3",
                &[&scope_key(scope), &repository_id, &revision_id],
            )
            .map_err(to_code)?;
        match row {
            Some(row) => Ok(Some(row.get::<_, String>(0))),
            None => Ok(None),
        }
    }

    fn load_revision(
        &self,
        scope: &ScopeRef,
        repository_id: &str,
        revision_id: &str,
    ) -> CodeResult<Option<PersistedCodeRevision>> {
        let mut client = self.lock_client()?;
        let raw: Option<String> = client
            .query_opt(
                "SELECT payload FROM code_graph
                 WHERE scope = $1 AND repository = $2 AND revision = $3",
                &[&scope_key(scope), &repository_id, &revision_id],
            )
            .map_err(to_code)?
            .map(|row| row.get::<_, String>(0));
        match raw {
            Some(raw) => serde_json::from_str(&raw)
                .map(Some)
                .map_err(|error| internal(format!("decode payload: {error}"))),
            None => Ok(None),
        }
    }

    fn list_revisions(
        &self,
        scope: &ScopeRef,
        repository_id: &str,
    ) -> CodeResult<Vec<PersistedCodeRevision>> {
        let mut client = self.lock_client()?;
        let rows = client
            .query(
                "SELECT payload FROM code_graph
                 WHERE scope = $1 AND repository = $2
                 ORDER BY revision, etag",
                &[&scope_key(scope), &repository_id],
            )
            .map_err(to_code)?;
        let mut revisions = Vec::new();
        for row in rows {
            let raw = row.get::<_, String>(0);
            revisions.push(
                serde_json::from_str(&raw)
                    .map_err(|error| internal(format!("decode payload: {error}")))?,
            );
        }
        Ok(revisions)
    }

    fn revision_count(&self, scope: &ScopeRef, repository_id: Option<&str>) -> CodeResult<u64> {
        let mut client = self.lock_client()?;
        let count: i64 = match repository_id {
            Some(repository_id) => client
                .query(
                    "SELECT COUNT(*) FROM code_graph
                     WHERE scope = $1 AND repository = $2",
                    &[&scope_key(scope), &repository_id],
                )
                .map_err(to_code)?
                .into_iter()
                .next()
                .map(|row| row.get::<_, i64>(0))
                .unwrap_or(0),
            None => client
                .query(
                    "SELECT COUNT(*) FROM code_graph WHERE scope = $1",
                    &[&scope_key(scope)],
                )
                .map_err(to_code)?
                .into_iter()
                .next()
                .map(|row| row.get::<_, i64>(0))
                .unwrap_or(0),
        };
        Ok(count as u64)
    }

    fn outbox_append(&self, scope: &ScopeRef, revision: &PersistedCodeRevision) -> CodeResult<()> {
        let mut client = self.lock_client()?;
        let mut transaction = client.transaction().map_err(to_code)?;
        let key = scope_key(scope);
        // Idempotent per revision id: an acked revision is not re-appended.
        let acked: Option<bool> = transaction
            .query(
                "SELECT EXISTS (SELECT 1 FROM code_graph_outbox_ack
                              WHERE scope = $1 AND revision = $2)",
                &[&key, &revision.revision_id],
            )
            .map_err(to_code)?
            .into_iter()
            .next()
            .map(|row| row.get::<_, bool>(0));
        if !acked.unwrap_or(false) {
            let raw = serde_json::to_string(revision)
                .map_err(|error| internal(format!("persist payload: {error}")))?;
            transaction
                .execute(
                    "INSERT INTO code_graph_outbox (scope, revision, payload)
                     VALUES ($1, $2, $3)
                     ON CONFLICT (scope, revision) DO UPDATE SET payload = excluded.payload",
                    &[&key, &revision.revision_id, &raw],
                )
                .map_err(to_code)?;
        }
        transaction.commit().map_err(to_code)?;
        Ok(())
    }

    fn outbox_pending(&self, scope: &ScopeRef) -> CodeResult<Vec<PersistedCodeRevision>> {
        let mut client = self.lock_client()?;
        let rows = client
            .query(
                "SELECT o.payload FROM code_graph_outbox o
                 WHERE o.scope = $1
                 AND NOT EXISTS (
                     SELECT 1 FROM code_graph_outbox_ack a
                     WHERE a.scope = o.scope AND a.revision = o.revision
                 )
                 ORDER BY o.revision",
                &[&scope_key(scope)],
            )
            .map_err(to_code)?;
        let mut pending = Vec::new();
        for row in rows {
            let raw = row.get::<_, String>(0);
            pending.push(
                serde_json::from_str(&raw)
                    .map_err(|error| internal(format!("decode payload: {error}")))?,
            );
        }
        Ok(pending)
    }

    fn outbox_ack(&self, scope: &ScopeRef, revision_id: &str) -> CodeResult<()> {
        let mut client = self.lock_client()?;
        let mut transaction = client.transaction().map_err(to_code)?;
        transaction
            .execute(
                "INSERT INTO code_graph_outbox_ack (scope, revision)
                 VALUES ($1, $2)
                 ON CONFLICT (scope, revision) DO NOTHING",
                &[&scope_key(scope), &revision_id],
            )
            .map_err(to_code)?;
        transaction.commit().map_err(to_code)?;
        Ok(())
    }
}
