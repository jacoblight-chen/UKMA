//! SQLite adapter (profile B): canonical metadata and the durable outbox live in
//! real SQL tables inside real transactions. Full text, vector and the memory
//! graph are **durable dedicated stores** in the same file: each keeps its own
//! SQL tables (`fts_doc`, `vector_profile`/`vector_item`, `graph_node`/`graph_edge`)
//! and its own connection, and each search index is an in-process copy loaded
//! from those tables at open (honest: vector search is a brute-force scan — no
//! ANN approximation; full-text search is BM25 over the loaded documents).
//!
//! Why this is a genuine second backend rather than a renamed file store:
//! - every mutation (canonical or store) is a SQL transaction (`BEGIN IMMEDIATE`
//!   … `COMMIT`), so a crash mid-write cannot leave a half-applied revision;
//! - concurrency control is the database's (unique keys, transactions), not a
//!   `Mutex` over a JSON blob;
//! - `PRAGMA journal_mode = WAL` and `synchronous = FULL` give the durability the
//!   minimum profile asks for, and the file can be opened by any SQLite tool.
//!
//! Concurrency, stated rather than hidden: WAL plus `busy_timeout`
//! ([`DEFAULT_BUSY_TIMEOUT_MS`]) serialize writes across connections, so several
//! processes may hold the file open — readers read concurrently with a writer,
//! and a contending writer queues until the timeout instead of failing with
//! `SQLITE_BUSY`. The `writer` table's fencing token remains the
//! application-level single-writer protocol for the canonical state across
//! processes.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::Value;
use sha2::{Digest, Sha256};
use storage_ports::capabilities::{
    AdapterCapabilities, BackendKind, CapabilityProbe, TransactionScope,
};
use storage_ports::error::{io_error, PortResult, StorageError};
use storage_ports::{
    validate_scope, EmbeddingProfile, FullTextDoc, FullTextHit, FullTextPort, MetadataEntry,
    MetadataPort, OutboxEvent, OutboxPort, VectorHit, VectorItem, VectorPort,
};
use ukma_contracts::ScopeRef;

pub mod documents;
pub mod fts_store;
pub mod graph_store;
pub mod snapshot;
pub mod vector_store;
pub mod wal_valve;

pub use fts_store::SqliteFullTextStore;
pub use graph_store::SqliteGraphStore;
pub use vector_store::SqliteVectorStore;

/// How long a contending writer queues (ms) before `SQLITE_BUSY` is surfaced.
/// This is what makes a second process holding the same file open safe: its
/// `BEGIN IMMEDIATE` waits for the live writer instead of failing.
pub const DEFAULT_BUSY_TIMEOUT_MS: u32 = 5000;

/// The pragmas every store connection of the profile applies: WAL + full sync
/// for durability, `busy_timeout` for cross-connection writer safety, and an
/// explicit `wal_autocheckpoint` bound.
pub(crate) fn configure_connection(connection: &Connection) -> rusqlite::Result<()> {
    connection.pragma_update(None, "journal_mode", "WAL")?;
    connection.pragma_update(None, "synchronous", "FULL")?;
    connection.pragma_update(None, "foreign_keys", "ON")?;
    connection.pragma_update(None, "busy_timeout", DEFAULT_BUSY_TIMEOUT_MS)?;
    connection.pragma_update(None, "wal_autocheckpoint", 1000)?;
    Ok(())
}

pub use wal_valve::{
    ValveDecision, ValveState, WalValve, WalValveConfig, WalValveReport,
    DEFAULT_AT_REST_TARGET_BYTES, DEFAULT_HARD_MULTIPLIER, DEFAULT_SOFT_THRESHOLD_BYTES,
};

const SCHEMA_VERSION: &str = "1";

const DDL: &str = "
CREATE TABLE IF NOT EXISTS metadata (
    scope    TEXT NOT NULL,
    key      TEXT NOT NULL,
    revision INTEGER NOT NULL,
    etag     TEXT NOT NULL,
    value    TEXT NOT NULL,
    PRIMARY KEY (scope, key)
);
CREATE TABLE IF NOT EXISTS manifest (
    scope      TEXT NOT NULL,
    name       TEXT NOT NULL,
    generation TEXT NOT NULL,
    PRIMARY KEY (scope, name)
);
CREATE TABLE IF NOT EXISTS writer (
    scope     TEXT NOT NULL,
    aggregate TEXT NOT NULL,
    token     TEXT NOT NULL,
    PRIMARY KEY (scope, aggregate)
);
CREATE TABLE IF NOT EXISTS outbox (
    scope              TEXT NOT NULL,
    seq                INTEGER NOT NULL,
    event_id           TEXT NOT NULL,
    event_type         TEXT NOT NULL,
    event_version      INTEGER NOT NULL,
    aggregate_ref      TEXT NOT NULL,
    aggregate_revision INTEGER NOT NULL,
    payload            TEXT NOT NULL,
    idempotency_key    TEXT,
    PRIMARY KEY (scope, event_id)
);
CREATE TABLE IF NOT EXISTS outbox_ack (
    scope    TEXT NOT NULL,
    consumer TEXT NOT NULL,
    event_id TEXT NOT NULL,
    PRIMARY KEY (scope, consumer, event_id)
);
CREATE TABLE IF NOT EXISTS outbox_dead (
    scope    TEXT NOT NULL,
    consumer TEXT NOT NULL,
    event_id TEXT NOT NULL,
    reason   TEXT NOT NULL,
    PRIMARY KEY (scope, consumer, event_id)
);
";

fn scope_key(scope: &ScopeRef) -> String {
    // One canonical key for every adapter: all six scope fields isolate data.
    storage_ports::scope_key(scope)
}

/// Tables whose rows are keyed by a scope bucket.
const SCOPED_TABLES: [&str; 6] = [
    "metadata",
    "manifest",
    "writer",
    "outbox",
    "outbox_ack",
    "outbox_dead",
];

/// Rewrite every legacy three-component `scope` bucket to the canonical
/// six-component key (one-time, idempotent).
///
/// A row whose canonical target already exists is left where it is: merging
/// two rows would have to pick a winner, and silently dropping data is worse
/// than leaving an old row that a later migration can report. The count of
/// rewritten rows is returned so the caller can log it.
fn rekey_legacy_scopes(connection: &Connection) -> Result<usize, rusqlite::Error> {
    let mut migrated = 0;
    for table in SCOPED_TABLES {
        let legacy: Vec<String> = {
            let mut statement =
                connection.prepare(&format!("SELECT DISTINCT scope FROM {table}"))?;
            let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
            rows.filter_map(Result::ok)
                .filter(|scope| storage_ports::rekey_legacy_scope_key(scope).is_some())
                .collect()
        };
        for old in legacy {
            let Some(new) = storage_ports::rekey_legacy_scope_key(&old) else {
                continue;
            };
            // `OR IGNORE` keeps a collision visible as an un-migrated row
            // instead of failing the open or overwriting the canonical one.
            migrated += connection.execute(
                &format!("UPDATE OR IGNORE {table} SET scope = ?1 WHERE scope = ?2"),
                params![new, old],
            )?;
        }
    }
    Ok(migrated)
}

/// Smallest string greater than every string starting with `prefix`.
fn prefix_upper(prefix: &str) -> Option<String> {
    let mut chars: Vec<char> = prefix.chars().collect();
    while let Some(last) = chars.pop() {
        if let Some(next) = char::from_u32(u32::from(last) + 1) {
            chars.push(next);
            return Some(chars.into_iter().collect());
        }
    }
    None
}

fn etag_of(key: &str, revision: u64, value: &Value) -> String {
    let mut hasher = Sha256::new();
    hasher.update(key.as_bytes());
    hasher.update(revision.to_le_bytes());
    hasher.update(value.to_string().as_bytes());
    let digest = hasher.finalize();
    let mut out = String::with_capacity(16);
    for byte in &digest[..8] {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn internal(message: impl Into<String>) -> StorageError {
    StorageError::Internal(message.into())
}

fn lock_error() -> StorageError {
    StorageError::Internal("sqlite adapter lock poisoned".to_string())
}

fn to_internal(error: rusqlite::Error) -> StorageError {
    StorageError::Internal(format!("sqlite: {error}"))
}

/// One SQLite-backed canonical store.
///
/// Also owns the profile's dedicated durable stores (full text, vector,
/// graph) — the same file, their own connections, so the whole profile is
/// one inspectable, one-backup-unit SQLite database.
pub struct SqliteStore {
    path: PathBuf,
    connection: Mutex<Connection>,
    fulltext: Arc<SqliteFullTextStore>,
    vector: Arc<SqliteVectorStore>,
    graph: Arc<SqliteGraphStore>,
}

impl SqliteStore {
    /// Open (creating if absent) the database and apply the schema.
    pub fn open(path: impl AsRef<Path>) -> PortResult<Self> {
        let path = path.as_ref().to_path_buf();
        let connection = Connection::open(&path).map_err(|error| {
            io_error(
                &path,
                std::io::Error::other(format!("cannot open sqlite database: {error}")),
            )
        })?;
        // Durability and concurrency: WAL + full sync is what the minimum profile
        // means by "durable canonical transaction"; `busy_timeout` makes a
        // writer from another connection or process queue instead of failing
        // with SQLITE_BUSY.
        configure_connection(&connection).map_err(to_internal)?;
        connection.execute_batch(DDL).map_err(to_internal)?;
        let user_version: i64 = {
            let mut statement = connection
                .prepare("PRAGMA user_version")
                .map_err(to_internal)?;
            statement
                .query_row([], |row| row.get(0))
                .map_err(to_internal)?
        };
        if user_version != 0 && user_version.to_string() != SCHEMA_VERSION {
            return Err(internal(format!(
                "sqlite adapter schema version {user_version} is not {SCHEMA_VERSION}"
            )));
        }
        connection
            .pragma_update(None, "user_version", SCHEMA_VERSION)
            .map_err(to_internal)?;
        // One-time rekey of rows written before the six-field scope key: a
        // legacy `tenant␟project␟repo` bucket is rewritten to the canonical
        // six-component key so an upgrade does not orphan existing data.
        rekey_legacy_scopes(&connection).map_err(to_internal)?;
        // The dedicated stores open their own connections on the same file;
        // a failure here is a typed error, never a silent in-memory fallback.
        let fulltext = Arc::new(SqliteFullTextStore::open(&path)?);
        let vector = Arc::new(SqliteVectorStore::open(&path)?);
        let graph = Arc::new(SqliteGraphStore::open(&path).map_err(|error| {
            StorageError::Internal(format!("cannot open the graph store: {error}"))
        })?);
        Ok(Self {
            path,
            connection: Mutex::new(connection),
            fulltext,
            vector,
            graph,
        })
    }

    /// Database file this adapter writes.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The durable vector store (same file, its own connection). Clones the
    /// handle; all holders share the same store.
    pub fn vector_store(&self) -> Arc<SqliteVectorStore> {
        self.vector.clone()
    }

    /// The durable full-text store (same file, its own connection). Clones
    /// the handle; all holders share the same store.
    pub fn fulltext_store(&self) -> Arc<SqliteFullTextStore> {
        self.fulltext.clone()
    }

    /// The durable graph store (same file, its own connection). Clones the
    /// handle; all holders share the same store.
    pub fn graph_store(&self) -> Arc<SqliteGraphStore> {
        self.graph.clone()
    }

    /// Flush WAL contents into the main database file (used by backup drills).
    pub fn checkpoint(&self) -> PortResult<()> {
        let connection = self.connection.lock().map_err(|_| lock_error())?;
        connection
            .pragma_update(None, "wal_checkpoint", "TRUNCATE")
            .map_err(to_internal)
    }

    /// Size on disk of the database (main file), for index-size reporting.
    pub fn file_size(&self) -> u64 {
        std::fs::metadata(&self.path)
            .map(|meta| meta.len())
            .unwrap_or(0)
    }

    /// W-3.10 (U7): size of the WAL file (`{path}-wal`) in bytes (0 if absent).
    pub fn wal_size(&self) -> u64 {
        let wal_path = format!("{}-wal", self.path.display());
        std::fs::metadata(wal_path)
            .map(|meta| meta.len())
            .unwrap_or(0)
    }

    /// W-3.10 (U7): the at-rest (main database file) size in bytes.
    pub fn at_rest_size(&self) -> u64 {
        self.file_size()
    }

    /// W-3.10 (U7): a snapshot of the current WAL / at-rest sizes (no
    /// checkpoint is run).
    pub fn wal_valve_snapshot(&self) -> WalValveReport {
        let wal = self.wal_size();
        let at_rest = self.at_rest_size();
        WalValveReport {
            wal_before: wal,
            wal_after: wal,
            at_rest_before: at_rest,
            at_rest_after: at_rest,
            trimmed: false,
        }
    }

    /// W-3.10 (U7): run a `TRUNCATE` checkpoint (draining the WAL back into the
    /// main file), then, if the at-rest (main) file exceeds `target`, run a
    /// `VACUUM` trim. Returns the before/after sizes. A `VACUUM` cannot shrink
    /// below the live data size; it reclaims freed pages. Fails closed on any
    /// error.
    pub fn checkpoint_and_trim(&self, target: Option<u64>) -> PortResult<WalValveReport> {
        let target = target.unwrap_or(DEFAULT_AT_REST_TARGET_BYTES);
        let wal_before = self.wal_size();
        let at_rest_before = self.at_rest_size();

        // Drain the WAL back into the main file.
        let connection = self.connection.lock().map_err(|_| lock_error())?;
        connection
            .pragma_update(None, "wal_checkpoint", "TRUNCATE")
            .map_err(to_internal)?;
        let wal_after = self.wal_size();

        // If the at-rest file exceeds the target, trim it with a VACUUM. In WAL
        // mode a `VACUUM` rebuilds the database but the on-disk main file only
        // shrinks once a checkpoint flushes the smaller image to disk, so a
        // `TRUNCATE` checkpoint follows the `VACUUM`.
        let at_rest_after_checkpoint = self.at_rest_size();
        let trimmed = at_rest_after_checkpoint > target;
        let at_rest_after = if trimmed {
            connection.execute_batch("VACUUM;").map_err(to_internal)?;
            connection
                .pragma_update(None, "wal_checkpoint", "TRUNCATE")
                .map_err(to_internal)?;
            self.at_rest_size()
        } else {
            at_rest_after_checkpoint
        };

        Ok(WalValveReport {
            wal_before,
            wal_after,
            at_rest_before,
            at_rest_after,
            trimmed,
        })
    }

    /// W-3.10 (U7): drive the WAL valve one step with the documented production
    /// thresholds (a fresh valve per call — use [`Self::wal_valve_tick_with`]
    /// to keep a valve's FailClosed memory across ticks).
    ///
    /// This is the enforcement point the valve needs: it observes the sizes,
    /// runs the checkpoint the valve schedules, and returns the post-checkpoint
    /// decision (`allow_write == false` means the host must stop writing until
    /// the WAL drains). No checkpoint operation is registered in the frozen
    /// registry, so a host calls this from its own maintenance loop.
    pub fn wal_valve_tick(&self) -> PortResult<ValveDecision> {
        let mut valve = WalValve::with_defaults();
        self.wal_valve_tick_with(&mut valve)
    }

    /// The same tick over a caller-owned valve, so a `FailClosed` decision
    /// survives until the WAL is observed clean again.
    pub fn wal_valve_tick_with(&self, valve: &mut WalValve) -> PortResult<ValveDecision> {
        let decision = valve.observe(self.wal_size(), self.at_rest_size());
        if !decision.should_checkpoint {
            return Ok(decision);
        }
        let target = valve.config().at_rest_target_bytes;
        match self.checkpoint_and_trim(Some(target)) {
            Ok(report) => {
                valve.record_checkpoint_outcome(true, report.wal_after);
                Ok(valve.observe(self.wal_size(), self.at_rest_size()))
            }
            Err(error) => {
                valve.record_checkpoint_error();
                Err(error)
            }
        }
    }
}

const SCHEMA_META_DDL: &str = "
CREATE TABLE IF NOT EXISTS canonical_schema (
    id      INTEGER PRIMARY KEY CHECK (id = 1),
    version INTEGER NOT NULL
);
";

impl storage_ports::SchemaVersionPort for SqliteStore {
    fn schema_version(&self) -> PortResult<u32> {
        let connection = self.connection.lock().map_err(|_| lock_error())?;
        connection
            .execute_batch(SCHEMA_META_DDL)
            .map_err(to_internal)?;
        let mut statement = connection
            .prepare("SELECT version FROM canonical_schema WHERE id = 1")
            .map_err(to_internal)?;
        let found: Option<i64> = statement
            .query_row([], |row| row.get(0))
            .optional()
            .map_err(to_internal)?;
        match found {
            Some(version) if version > 0 => Ok(u32::try_from(version).map_err(|_| {
                StorageError::Internal(format!(
                    "canonical schema version {version} is out of range"
                ))
            })?),
            // No row yet: a database created before versioning existed is v1.
            _ => Ok(storage_ports::migrations::legacy_canonical_version()),
        }
    }

    fn set_schema_version(&self, version: u32) -> PortResult<()> {
        let connection = self.connection.lock().map_err(|_| lock_error())?;
        connection
            .execute_batch(SCHEMA_META_DDL)
            .map_err(to_internal)?;
        connection
            .execute(
                "INSERT INTO canonical_schema (id, version) VALUES (1, ?1)
                 ON CONFLICT(id) DO UPDATE SET version = excluded.version",
                rusqlite::params![i64::from(version)],
            )
            .map_err(to_internal)?;
        Ok(())
    }
}

impl storage_ports::MigrationStore for SqliteStore {
    fn metadata(&self) -> &dyn MetadataPort {
        self
    }
}

impl CapabilityProbe for SqliteStore {
    fn capabilities(&self) -> AdapterCapabilities {
        AdapterCapabilities {
            adapter_id: "sqlite".to_string(),
            adapter_version: "0.1.0".to_string(),
            backend_kind: BackendKind::Sql,
            logical_contract_version: "1.2.3".to_string(),
            adapter_schema_version: SCHEMA_VERSION.to_string(),
            supported_ports: vec![
                "MetadataPort".to_string(),
                "OutboxPort".to_string(),
                "FullTextPort".to_string(),
                "VectorPort".to_string(),
                "GraphPort".to_string(),
            ],
            transaction_scope: TransactionScope::MultiAggregate,
            atomic_batch: true,
            write_idempotency: true,
            compare_and_swap: true,
            typed_key_equality: true,
            snapshot_reads: true,
            acl_filtering: true,
            stable_cursor: true,
            native_graph_traversal: false,
            vector_filters: true,
            // Honest ids (ML-B2): the FTS engine is `InMemoryFullText`
            // (Unicode-lowercase + CJK bigrams), not ICU/jieba.
            fulltext_analyzers: vec!["unicode-lower-v1".to_string(), "cjk-bigram-v1".to_string()],
            durable_outbox: true,
            durable_canonical_transaction: true,
            delete_tombstone: true,
            backup_restore: false,
            max_batch_size: 1000,
            available: true,
            unavailable_reason: String::new(),
        }
    }
}

impl MetadataPort for SqliteStore {
    fn put_cas(
        &self,
        scope: &ScopeRef,
        key: &str,
        value: Value,
        expected_revision: Option<u64>,
    ) -> PortResult<MetadataEntry> {
        validate_scope(scope)?;
        let mut connection = self.connection.lock().map_err(|_| lock_error())?;
        let transaction = connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(to_internal)?;
        let scope_key_value = scope_key(scope);
        let current: Option<u64> = transaction
            .query_row(
                "SELECT revision FROM metadata WHERE scope = ?1 AND key = ?2",
                params![scope_key_value, key],
                |row| row.get(0),
            )
            .optional()
            .map_err(to_internal)?;
        let revision = match (current, expected_revision) {
            (None, None) => 1,
            (None, Some(expected)) => {
                return Err(StorageError::Conflict {
                    collection: "metadata",
                    key: key.to_string(),
                    expected_revision: expected,
                    actual_revision: 0,
                })
            }
            (Some(actual), Some(expected)) if actual != expected => {
                return Err(StorageError::Conflict {
                    collection: "metadata",
                    key: key.to_string(),
                    expected_revision: expected,
                    actual_revision: actual,
                })
            }
            (Some(actual), _) => actual + 1,
        };
        let etag = etag_of(key, revision, &value);
        transaction
            .execute(
                "INSERT INTO metadata (scope, key, revision, etag, value) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(scope, key) DO UPDATE SET revision = excluded.revision,
                     etag = excluded.etag, value = excluded.value",
                params![scope_key_value, key, revision, etag, value.to_string()],
            )
            .map_err(to_internal)?;
        transaction.commit().map_err(to_internal)?;
        Ok(MetadataEntry {
            key: key.to_string(),
            revision,
            etag,
            value,
        })
    }

    fn get(&self, scope: &ScopeRef, key: &str) -> PortResult<Option<MetadataEntry>> {
        validate_scope(scope)?;
        let connection = self.connection.lock().map_err(|_| lock_error())?;
        let scope_key_value = scope_key(scope);
        connection
            .query_row(
                "SELECT key, revision, etag, value FROM metadata WHERE scope = ?1 AND key = ?2",
                params![scope_key_value, key],
                |row| {
                    let raw: String = row.get(3)?;
                    let value = serde_json::from_str(&raw).map_err(|error| {
                        rusqlite::Error::FromSqlConversionFailure(
                            3,
                            rusqlite::types::Type::Text,
                            Box::new(error),
                        )
                    })?;
                    Ok(MetadataEntry {
                        key: row.get(0)?,
                        revision: row.get(1)?,
                        etag: row.get(2)?,
                        value,
                    })
                },
            )
            .optional()
            .map_err(to_internal)
    }

    fn list(
        &self,
        scope: &ScopeRef,
        prefix: &str,
        limit: usize,
        cursor: Option<&str>,
    ) -> PortResult<(Vec<MetadataEntry>, Option<String>)> {
        validate_scope(scope)?;
        let connection = self.connection.lock().map_err(|_| lock_error())?;
        let scope_key_value = scope_key(scope);
        // The prefix bounds every page, not only the first: a cursor alone would
        // let keys beyond the prefix range leak into a later page. A cursor is
        // the last key already returned, so the next page starts strictly after.
        let sql = "SELECT key, revision, etag, value FROM metadata
             WHERE scope = ?1
               AND key >= ?2
               AND (?3 IS NULL OR key < ?3)
               AND (?4 IS NULL OR key > ?4)
             ORDER BY key ASC LIMIT ?5";
        let mut statement = connection.prepare(sql).map_err(to_internal)?;
        let upper = prefix_upper(prefix);
        let rows = statement
            .query_map(
                params![
                    scope_key_value,
                    prefix,
                    upper,
                    cursor.map(str::to_string),
                    (limit + 1) as i64
                ],
                |row| {
                    let raw: String = row.get(3)?;
                    let value = serde_json::from_str(&raw).map_err(|error| {
                        rusqlite::Error::FromSqlConversionFailure(
                            3,
                            rusqlite::types::Type::Text,
                            Box::new(error),
                        )
                    })?;
                    Ok(MetadataEntry {
                        key: row.get(0)?,
                        revision: row.get(1)?,
                        etag: row.get(2)?,
                        value,
                    })
                },
            )
            .map_err(to_internal)?;
        let mut entries: Vec<MetadataEntry> = Vec::new();
        for row in rows {
            entries.push(row.map_err(to_internal)?);
        }
        let next = if entries.len() > limit {
            entries.truncate(limit);
            entries.last().map(|entry| entry.key.clone())
        } else {
            None
        };
        Ok((entries, next))
    }

    fn put_manifest(&self, scope: &ScopeRef, name: &str, generation: &str) -> PortResult<()> {
        validate_scope(scope)?;
        let connection = self.connection.lock().map_err(|_| lock_error())?;
        connection
            .execute(
                "INSERT INTO manifest (scope, name, generation) VALUES (?1, ?2, ?3)
                 ON CONFLICT(scope, name) DO UPDATE SET generation = excluded.generation",
                params![scope_key(scope), name, generation],
            )
            .map_err(to_internal)?;
        Ok(())
    }

    fn get_manifest(&self, scope: &ScopeRef, name: &str) -> PortResult<Option<String>> {
        validate_scope(scope)?;
        let connection = self.connection.lock().map_err(|_| lock_error())?;
        connection
            .query_row(
                "SELECT generation FROM manifest WHERE scope = ?1 AND name = ?2",
                params![scope_key(scope), name],
                |row| row.get(0),
            )
            .optional()
            .map_err(to_internal)
    }

    fn acquire_writer(&self, scope: &ScopeRef, aggregate: &str, token: &str) -> PortResult<()> {
        validate_scope(scope)?;
        let mut connection = self.connection.lock().map_err(|_| lock_error())?;
        // RM-C4: the check and the take-over are ONE atomic step inside an
        // IMMEDIATE transaction, and the upsert only takes the lease when the
        // holder is the caller or no lease exists — the previous SELECT-then-
        // INSERT had no transaction, so two first-time writers both saw `None`
        // and both were accepted (the writer fence did not exclude).
        let transaction = connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(to_internal)?;
        let changed = transaction
            .execute(
                "INSERT INTO writer (scope, aggregate, token) VALUES (?1, ?2, ?3)
                 ON CONFLICT(scope, aggregate) DO UPDATE SET token = excluded.token
                 WHERE writer.token = excluded.token",
                params![scope_key(scope), aggregate, token],
            )
            .map_err(to_internal)?;
        if changed == 1 {
            transaction.commit().map_err(to_internal)?;
            return Ok(());
        }
        Err(StorageError::Conflict {
            collection: "writer",
            key: aggregate.to_string(),
            expected_revision: 0,
            actual_revision: 1,
        })
    }
}

impl OutboxPort for SqliteStore {
    fn enqueue(&self, scope: &ScopeRef, event: OutboxEvent) -> PortResult<()> {
        validate_scope(scope)?;
        let mut connection = self.connection.lock().map_err(|_| lock_error())?;
        // RM-C5: the sequence is allocated in ONE statement inside an IMMEDIATE
        // transaction (the `MAX(seq)+1` read used to be a separate query, so two
        // concurrent enqueues picked the same number), and the write is a plain
        // INSERT — `INSERT OR IGNORE` silently DROPPED the second event on a
        // duplicate key (no error, no event). `ON CONFLICT (scope, event_id) DO
        // NOTHING` keeps the idempotent replay of the SAME event id.
        let transaction = connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(to_internal)?;
        transaction
            .execute(
                "INSERT INTO outbox
                 (scope, seq, event_id, event_type, event_version, aggregate_ref,
                  aggregate_revision, payload, idempotency_key)
                 SELECT ?1, COALESCE(MAX(seq), 0) + 1, ?2, ?3, ?4, ?5, ?6, ?7, ?8
                 FROM outbox WHERE scope = ?1
                 ON CONFLICT(scope, event_id) DO NOTHING",
                params![
                    scope_key(scope),
                    event.event_id,
                    event.event_type,
                    event.event_version,
                    event.aggregate_ref,
                    event.aggregate_revision,
                    event.payload.to_string(),
                    event.idempotency_key,
                ],
            )
            .map_err(to_internal)?;
        transaction.commit().map_err(to_internal)?;
        Ok(())
    }

    fn pending(
        &self,
        scope: &ScopeRef,
        consumer: &str,
        limit: usize,
    ) -> PortResult<Vec<OutboxEvent>> {
        validate_scope(scope)?;
        let connection = self.connection.lock().map_err(|_| lock_error())?;
        let mut statement = connection
            .prepare(
                "SELECT event_id, event_type, event_version, aggregate_ref, aggregate_revision,
                        payload, idempotency_key
                 FROM outbox
                 WHERE scope = ?1
                   AND event_id NOT IN (SELECT event_id FROM outbox_ack WHERE scope = ?1 AND consumer = ?2)
                   AND event_id NOT IN (SELECT event_id FROM outbox_dead WHERE scope = ?1 AND consumer = ?2)
                 ORDER BY seq ASC LIMIT ?3",
            )
            .map_err(to_internal)?;
        let rows = statement
            .query_map(params![scope_key(scope), consumer, limit as i64], |row| {
                let raw: String = row.get(5)?;
                let payload = serde_json::from_str(&raw).map_err(|error| {
                    rusqlite::Error::FromSqlConversionFailure(
                        5,
                        rusqlite::types::Type::Text,
                        Box::new(error),
                    )
                })?;
                Ok(OutboxEvent {
                    event_id: row.get(0)?,
                    event_type: row.get(1)?,
                    event_version: row.get(2)?,
                    aggregate_ref: row.get(3)?,
                    aggregate_revision: row.get(4)?,
                    payload,
                    idempotency_key: row.get(6)?,
                })
            })
            .map_err(to_internal)?;
        let mut events = Vec::new();
        for row in rows {
            events.push(row.map_err(to_internal)?);
        }
        Ok(events)
    }

    fn ack(&self, scope: &ScopeRef, consumer: &str, event_id: &str) -> PortResult<()> {
        validate_scope(scope)?;
        let connection = self.connection.lock().map_err(|_| lock_error())?;
        connection
            .execute(
                "INSERT OR IGNORE INTO outbox_ack (scope, consumer, event_id) VALUES (?1, ?2, ?3)",
                params![scope_key(scope), consumer, event_id],
            )
            .map_err(to_internal)?;
        Ok(())
    }

    fn dead_letter(
        &self,
        scope: &ScopeRef,
        consumer: &str,
        event_id: &str,
        reason: &str,
    ) -> PortResult<()> {
        validate_scope(scope)?;
        let connection = self.connection.lock().map_err(|_| lock_error())?;
        connection
            .execute(
                "INSERT INTO outbox_dead (scope, consumer, event_id, reason) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(scope, consumer, event_id) DO UPDATE SET reason = excluded.reason",
                params![scope_key(scope), consumer, event_id, reason],
            )
            .map_err(to_internal)?;
        Ok(())
    }

    fn dead_letters(&self, scope: &ScopeRef, consumer: &str) -> PortResult<Vec<String>> {
        validate_scope(scope)?;
        let connection = self.connection.lock().map_err(|_| lock_error())?;
        let mut statement = connection
            .prepare(
                "SELECT event_id FROM outbox_dead WHERE scope = ?1 AND consumer = ?2 ORDER BY event_id",
            )
            .map_err(to_internal)?;
        let rows = statement
            .query_map(params![scope_key(scope), consumer], |row| row.get(0))
            .map_err(to_internal)?;
        let mut ids = Vec::new();
        for row in rows {
            ids.push(row.map_err(to_internal)?);
        }
        Ok(ids)
    }
}

impl FullTextPort for SqliteStore {
    fn index(&self, scope: &ScopeRef, analyzer: &str, doc: &FullTextDoc) -> PortResult<()> {
        self.fulltext.index(scope, analyzer, doc)
    }

    fn delete(&self, scope: &ScopeRef, analyzer: &str, id: &str) -> PortResult<()> {
        self.fulltext.delete(scope, analyzer, id)
    }

    fn search(
        &self,
        scope: &ScopeRef,
        analyzer: &str,
        field: Option<&str>,
        query: &str,
        limit: usize,
    ) -> PortResult<Vec<FullTextHit>> {
        self.fulltext.search(scope, analyzer, field, query, limit)
    }

    fn analyzers(&self) -> Vec<String> {
        self.fulltext.analyzers()
    }
}

impl VectorPort for SqliteStore {
    fn declare_profile(&self, scope: &ScopeRef, profile: &EmbeddingProfile) -> PortResult<()> {
        self.vector.declare_profile(scope, profile)
    }

    fn profile(&self, scope: &ScopeRef, profile_id: &str) -> PortResult<Option<EmbeddingProfile>> {
        self.vector.profile(scope, profile_id)
    }

    fn upsert(&self, scope: &ScopeRef, profile_id: &str, items: &[VectorItem]) -> PortResult<()> {
        self.vector.upsert(scope, profile_id, items)
    }

    fn delete(&self, scope: &ScopeRef, profile_id: &str, id: &str) -> PortResult<()> {
        self.vector.delete(scope, profile_id, id)
    }

    fn search(
        &self,
        scope: &ScopeRef,
        profile_id: &str,
        query: &[f32],
        k: usize,
        filter: Option<&std::collections::BTreeMap<String, String>>,
    ) -> PortResult<Vec<VectorHit>> {
        self.vector.search(scope, profile_id, query, k, filter)
    }
}

/// Convenience scope constructor used by the contract tests.
pub fn default_scope(tenant_id: &str, project_id: &str) -> ScopeRef {
    ScopeRef {
        tenant_id: tenant_id.to_string(),
        project_id: project_id.to_string(),
        repo_id: None,
        workspace_id: None,
        agent_id: None,
        session_id: None,
    }
}

/// Convenience event constructor used by the contract tests.
pub fn event(event_id: &str, event_type: &str, revision: u64) -> OutboxEvent {
    OutboxEvent {
        event_id: event_id.to_string(),
        event_type: event_type.to_string(),
        event_version: 1,
        aggregate_ref: format!("test:{event_id}"),
        aggregate_revision: revision,
        payload: serde_json::json!({"operation_id": "test"}),
        idempotency_key: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(tag: &str) -> PathBuf {
        let mut path = std::env::temp_dir();
        path.push(format!("ukma-sqlite-{}-{tag}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(format!("{}-wal", path.display()));
        let _ = std::fs::remove_file(format!("{}-shm", path.display()));
        path
    }

    fn cleanup(path: &Path) {
        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_file(format!("{}-wal", path.display()));
        let _ = std::fs::remove_file(format!("{}-shm", path.display()));
    }

    /// A row written before the six-field scope key is rekeyed on open, so an
    /// upgrade keeps the data reachable under the canonical bucket.
    #[test]
    fn a_legacy_three_field_scope_bucket_is_rekeyed_on_open() {
        let path = temp_path("rekey");
        // Write a row the old way: `tenant\x1fproject\x1frepo`.
        {
            let connection = Connection::open(&path).unwrap();
            connection.execute_batch(DDL).unwrap();
            connection
                .execute(
                    "INSERT INTO metadata (scope, key, revision, etag, value) \
                     VALUES (?1, 'k', 1, 'e', '{}')",
                    params!["tenant-a\x1fproject-1\x1f"],
                )
                .unwrap();
        }
        // Opening the store migrates it to the canonical six-component key.
        let store = SqliteStore::open(&path).unwrap();
        let scope = default_scope("tenant-a", "project-1");
        let entry = store.get(&scope, "k").unwrap();
        assert!(
            entry.is_some(),
            "the legacy row is reachable under the canonical scope"
        );
        // The migration is idempotent: a second open changes nothing.
        drop(store);
        let store = SqliteStore::open(&path).unwrap();
        assert!(store.get(&scope, "k").unwrap().is_some());
        cleanup(&path);
    }

    #[test]
    fn satisfies_the_minimum_production_profile() {
        let path = temp_path("caps");
        let store = SqliteStore::open(&path).unwrap();
        let capabilities = store.capabilities();
        assert!(capabilities.available);
        assert_eq!(capabilities.backend_kind, BackendKind::Sql);
        assert_eq!(capabilities.missing_required(), Vec::<&str>::new());
        capabilities.assert_minimum_profile().unwrap();
        // RM-E9: no port exposes backup/restore, so no adapter may claim it.
        assert!(
            !capabilities.backup_restore,
            "backup_restore has no port to rest on; the declaration must be false"
        );
        cleanup(&path);
    }

    #[test]
    fn compare_and_swap_enforces_the_revision_and_is_durable() {
        let path = temp_path("cas");
        let scope = default_scope("tenant-a", "project-1");
        {
            let store = SqliteStore::open(&path).unwrap();
            let first = store
                .put_cas(
                    &scope,
                    "graph/manifest",
                    serde_json::json!({"gen": 1}),
                    None,
                )
                .unwrap();
            assert_eq!(first.revision, 1);
            let second = store
                .put_cas(
                    &scope,
                    "graph/manifest",
                    serde_json::json!({"gen": 2}),
                    Some(1),
                )
                .unwrap();
            assert_eq!(second.revision, 2);
            match store.put_cas(
                &scope,
                "graph/manifest",
                serde_json::json!({"gen": 3}),
                Some(1),
            ) {
                Err(StorageError::Conflict {
                    actual_revision, ..
                }) => {
                    assert_eq!(actual_revision, 2)
                }
                other => panic!("expected a conflict, got {other:?}"),
            }
            store.checkpoint().unwrap();
        }
        // Reopening sees the committed revision: the write was a real transaction.
        let store = SqliteStore::open(&path).unwrap();
        let entry = store.get(&scope, "graph/manifest").unwrap().expect("entry");
        assert_eq!(entry.revision, 2);
        assert_eq!(entry.value, serde_json::json!({"gen": 2}));
        cleanup(&path);
    }

    #[test]
    fn scope_isolation_holds_and_list_pages_by_key() {
        let path = temp_path("scope");
        let store = SqliteStore::open(&path).unwrap();
        let a = default_scope("tenant-a", "project-1");
        let b = default_scope("tenant-b", "project-1");
        for index in 0..5 {
            store
                .put_cas(&a, &format!("k/{index}"), serde_json::json!(index), None)
                .unwrap();
        }
        store
            .put_cas(&b, "k/0", serde_json::json!("b"), None)
            .unwrap();
        assert!(store.get(&b, "k/4").unwrap().is_none());
        let (page, next) = store.list(&a, "k/", 2, None).unwrap();
        assert_eq!(page.len(), 2);
        assert_eq!(page[0].key, "k/0");
        let cursor = next.expect("a cursor");
        let (page2, _) = store.list(&a, "k/", 10, Some(&cursor)).unwrap();
        assert_eq!(page2.len(), 3, "cursor must not repeat the last key");
        assert_eq!(page2[0].key, "k/2", "the page continues after the cursor");
        cleanup(&path);
    }

    /// RM-E9: the `delete_tombstone` claim, probed rather than asserted.
    ///
    /// `MetadataPort` has no destructive delete: a record is removed by writing
    /// a tombstone (the domain's `tombstoned` flag) through `put_cas`, so the
    /// store can still observe that the record existed — here across a reopen,
    /// which is what makes it durable rather than a session artefact.
    #[test]
    fn a_delete_leaves_an_observable_tombstone() {
        let path = temp_path("tombstone");
        let scope = default_scope("tenant-a", "project-1");
        {
            let store = SqliteStore::open(&path).unwrap();
            store
                .put_cas(
                    &scope,
                    "memory/1",
                    serde_json::json!({"tombstoned": false}),
                    None,
                )
                .unwrap();
            let entry = store
                .put_cas(
                    &scope,
                    "memory/1",
                    serde_json::json!({"tombstoned": true}),
                    Some(1),
                )
                .expect("a delete is a value update, not a row removal");
            assert_eq!(entry.value, serde_json::json!({"tombstoned": true}));
        }
        let store = SqliteStore::open(&path).unwrap();
        let observed = store
            .get(&scope, "memory/1")
            .unwrap()
            .expect("the tombstone is still observable after a reopen");
        assert_eq!(observed.value, serde_json::json!({"tombstoned": true}));
        let listed = store.list(&scope, "memory/", 10, None).unwrap().0;
        assert!(
            listed.iter().any(|entry| entry.key == "memory/1"),
            "the tombstoned record stays on the list surface"
        );
        cleanup(&path);
    }

    #[test]
    fn the_writer_fence_is_enforced_and_survives_reopen() {
        let path = temp_path("writer");
        let scope = default_scope("tenant-a", "project-1");
        {
            let store = SqliteStore::open(&path).unwrap();
            store.acquire_writer(&scope, "agg:1", "writer-a").unwrap();
            assert!(matches!(
                store.acquire_writer(&scope, "agg:1", "writer-b"),
                Err(StorageError::Conflict { .. })
            ));
            store.checkpoint().unwrap();
        }
        let store = SqliteStore::open(&path).unwrap();
        assert!(matches!(
            store.acquire_writer(&scope, "agg:1", "writer-b"),
            Err(StorageError::Conflict { .. })
        ));
        store.acquire_writer(&scope, "agg:1", "writer-a").unwrap();
        cleanup(&path);
    }

    #[test]
    fn the_outbox_is_durable_per_consumer_and_dedups_by_event_id() {
        let path = temp_path("outbox");
        let scope = default_scope("tenant-a", "project-1");
        {
            let store = SqliteStore::open(&path).unwrap();
            store
                .enqueue(&scope, event("e1", "memory.episode.committed", 1))
                .unwrap();
            store
                .enqueue(&scope, event("e1", "memory.episode.committed", 1))
                .unwrap();
            store
                .enqueue(&scope, event("e2", "memory.folded", 1))
                .unwrap();
            store.ack(&scope, "projection", "e1").unwrap();
            store
                .dead_letter(&scope, "audit", "e2", "schema mismatch")
                .unwrap();
            store.checkpoint().unwrap();
        }
        let store = SqliteStore::open(&path).unwrap();
        let pending = store.pending(&scope, "projection", 10).unwrap();
        assert_eq!(pending.len(), 1, "e1 is acked, e2 is pending");
        assert_eq!(pending[0].event_id, "e2");
        // The audit consumer acked nothing, so e1 is still pending for it and e2
        // is dead-lettered rather than silently dropped.
        let audit_pending = store.pending(&scope, "audit", 10).unwrap();
        assert_eq!(audit_pending.len(), 1);
        assert_eq!(audit_pending[0].event_id, "e1");
        assert_eq!(store.dead_letters(&scope, "audit").unwrap(), vec!["e2"]);
        cleanup(&path);
    }

    #[test]
    fn a_manifest_is_a_separate_atomic_pointer() {
        let path = temp_path("manifest");
        let scope = default_scope("tenant-a", "project-1");
        {
            let store = SqliteStore::open(&path).unwrap();
            store.put_manifest(&scope, "code", "gen-1").unwrap();
            store.put_manifest(&scope, "code", "gen-2").unwrap();
            store.checkpoint().unwrap();
        }
        let store = SqliteStore::open(&path).unwrap();
        assert_eq!(
            store.get_manifest(&scope, "code").unwrap().as_deref(),
            Some("gen-2")
        );
        assert!(store.get_manifest(&scope, "memory").unwrap().is_none());
        cleanup(&path);
    }

    #[test]
    fn derived_projections_behave_like_the_embedded_adapter() {
        let path = temp_path("derived");
        let store = SqliteStore::open(&path).unwrap();
        let scope = default_scope("tenant-a", "project-1");
        store
            .index(
                &scope,
                "icu-v1",
                &FullTextDoc {
                    id: "d1".into(),
                    revision: "r1".into(),
                    fields: std::collections::BTreeMap::from([(
                        "body".to_string(),
                        "graph engine".to_string(),
                    )]),
                },
            )
            .unwrap();
        assert_eq!(
            FullTextPort::search(&store, &scope, "icu-v1", None, "graph", 10)
                .unwrap()
                .len(),
            1
        );
        store
            .declare_profile(
                &scope,
                &EmbeddingProfile {
                    profile_id: "bge-m3".into(),
                    model_id: "bge-m3".into(),
                    model_revision: "1".into(),
                    dimension: 3,
                    metric: storage_ports::Metric::Cosine,
                    normalization: "l2".into(),
                },
            )
            .unwrap();
        store
            .upsert(
                &scope,
                "bge-m3",
                &[VectorItem {
                    id: "v1".into(),
                    revision: "r1".into(),
                    vector: vec![1.0, 0.0, 0.0],
                    metadata: Default::default(),
                }],
            )
            .unwrap();
        assert_eq!(
            VectorPort::search(&store, &scope, "bge-m3", &[1.0, 0.0, 0.0], 5, None)
                .unwrap()
                .len(),
            1
        );
        cleanup(&path);
    }

    #[test]
    fn the_database_file_is_real_and_reports_its_size() {
        let path = temp_path("size");
        let store = SqliteStore::open(&path).unwrap();
        let scope = default_scope("tenant-a", "project-1");
        store
            .put_cas(&scope, "k", serde_json::json!({"v": 1}), None)
            .unwrap();
        store.checkpoint().unwrap();
        assert!(store.file_size() > 0);
        assert!(store.path().exists());
        cleanup(&path);
    }
}
