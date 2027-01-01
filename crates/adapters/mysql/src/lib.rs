//! MySQL canonical adapter (profile C, SQL alternative to PostgreSQL).
//!
//! Serves the authoritative side of §6.2 — [`MetadataPort`] (CAS, manifests,
//! single-writer fencing) and [`OutboxPort`] (durable at-least-once with
//! `(event_id, consumer)` dedup) — from real SQL in real InnoDB transactions,
//! plus the canonical schema version (FM-006, ADR-059). The derived
//! projections are served too, each with its stated boundary (ADR-022: values
//! come from real probes, never from configuration claims):
//! - **FullTextPort** — native `FULLTEXT ... WITH PARSER ngram` ranking
//!   (`MATCH ... AGAINST`, natural-language mode); field-scoped search keeps
//!   the native document score and filters by the requested field.
//! - **VectorPort** — exact brute-force k-NN computed in-process over the
//!   stored float arrays (MySQL 8 has no native vector type; no ANN
//!   approximation, the same honesty the SQLite adapter states).
//! - **GraphPort** — the CRUD graph contract over `graph_node`/`graph_edge`
//!   tables with indexed endpoints; traversal stays the engine's job
//!   (`native_graph_traversal` remains false).
//!
//! Availability is **configuration driven**: [`capabilities_with`] reports
//! unavailable when no DSN is supplied, so the router keeps failing closed
//! instead of degrading silently (ADR-038).
//!
//! Backend requirements: MySQL 8+ or MariaDB 10.6+. Every table is created as
//! `InnoDB` with `utf8mb4` and a **binary collation** — stated, not assumed:
//! MyISAM would break the transactional contract, and a case-insensitive
//! collation would break `typed_key_equality` (the port contract).

use std::sync::Mutex;

use mysql::prelude::*;
use mysql::{Conn, OptsBuilder, Value as MySqlValue};
use serde_json::Value;
use sha2::{Digest, Sha256};
use storage_ports::capabilities::{
    unavailable_adapter, AdapterCapabilities, BackendKind, CapabilityProbe, TransactionScope,
};
use storage_ports::ports::{validate_scope, MetadataEntry, MetadataPort, OutboxEvent, OutboxPort};
use storage_ports::{PortResult, StorageError};
use ukma_contracts::ScopeRef;

/// Physical DDL version of this adapter. v2 adds the graph, vector and
/// fulltext tables (the canonical derived projections this adapter serves).
const DDL_VERSION: &str = "2";

mod fulltext_port;
mod graph_port;
mod vector_port;

/// Environment variable an operator sets to enable this adapter.
pub const DSN_ENV: &str = "UKMA_MYSQL_DSN";

/// Statement DDL. Mirrors the PostgreSQL adapter's tables in MySQL dialect:
/// explicit `InnoDB` engine, `utf8mb4_bin` collation (byte-exact key equality
/// for the `typed_key_equality` capability), ASCII **identifier** columns —
/// scope, and the outbox `event_id` / `consumer` that join a composite key —
/// so every composite key stays within the 3072-byte index limit (three
/// utf8mb4 `VARCHAR(512)` key columns would be 4608 bytes; identifiers are
/// ASCII by contract, and a non-ASCII value fails loudly at insert instead of
/// being truncated), and JSON payloads stored as `LONGTEXT` — the value format
/// is the store's own `serde_json`, never the server's JSON type.
const DDL: &str = "
CREATE TABLE IF NOT EXISTS metadata (
    scope    VARCHAR(512) CHARACTER SET ascii NOT NULL,
    mkey     VARCHAR(512) NOT NULL,
    revision BIGINT       NOT NULL,
    etag     VARCHAR(64)  NOT NULL,
    value    LONGTEXT     NOT NULL,
    PRIMARY KEY (scope, mkey)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_bin;
CREATE TABLE IF NOT EXISTS manifest (
    scope      VARCHAR(512) CHARACTER SET ascii NOT NULL,
    mname      VARCHAR(512) NOT NULL,
    generation TEXT         NOT NULL,
    PRIMARY KEY (scope, mname)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_bin;
CREATE TABLE IF NOT EXISTS writer (
    scope     VARCHAR(512) CHARACTER SET ascii NOT NULL,
    aggregate VARCHAR(512) NOT NULL,
    token     VARCHAR(512) NOT NULL,
    PRIMARY KEY (scope, aggregate)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_bin;
CREATE TABLE IF NOT EXISTS outbox (
    scope              VARCHAR(512) CHARACTER SET ascii NOT NULL,
    seq                BIGINT       NOT NULL,
    event_id           VARCHAR(512) CHARACTER SET ascii NOT NULL,
    event_type         VARCHAR(512) NOT NULL,
    event_version      INT          NOT NULL,
    aggregate_ref      VARCHAR(512) NOT NULL,
    aggregate_revision BIGINT       NOT NULL,
    payload            LONGTEXT     NOT NULL,
    idempotency_key    VARCHAR(512),
    PRIMARY KEY (scope, event_id),
    KEY outbox_pending (scope, seq)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_bin;
CREATE TABLE IF NOT EXISTS outbox_ack (
    scope    VARCHAR(512) CHARACTER SET ascii NOT NULL,
    consumer VARCHAR(512) CHARACTER SET ascii NOT NULL,
    event_id VARCHAR(512) CHARACTER SET ascii NOT NULL,
    PRIMARY KEY (scope, consumer, event_id)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_bin;
CREATE TABLE IF NOT EXISTS outbox_dead (
    scope    VARCHAR(512) CHARACTER SET ascii NOT NULL,
    consumer VARCHAR(512) CHARACTER SET ascii NOT NULL,
    event_id VARCHAR(512) CHARACTER SET ascii NOT NULL,
    reason   TEXT         NOT NULL,
    PRIMARY KEY (scope, consumer, event_id)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_bin;
CREATE TABLE IF NOT EXISTS canonical_schema (
    sid     INT PRIMARY KEY,
    version INT NOT NULL
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_bin;
CREATE TABLE IF NOT EXISTS adapter_ddl (
    sid     INT PRIMARY KEY,
    version VARCHAR(32) NOT NULL
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_bin;
CREATE TABLE IF NOT EXISTS graph_node (
    scope   VARCHAR(512) CHARACTER SET ascii NOT NULL,
    id      VARCHAR(512) CHARACTER SET ascii NOT NULL,
    payload LONGTEXT     NOT NULL,
    PRIMARY KEY (scope, id)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_bin;
CREATE TABLE IF NOT EXISTS graph_edge (
    scope   VARCHAR(512) CHARACTER SET ascii NOT NULL,
    id      VARCHAR(512) CHARACTER SET ascii NOT NULL,
    src     VARCHAR(512) CHARACTER SET ascii NOT NULL,
    dst     VARCHAR(512) CHARACTER SET ascii NOT NULL,
    payload LONGTEXT     NOT NULL,
    PRIMARY KEY (scope, id),
    KEY graph_edge_src (scope, src),
    KEY graph_edge_dst (scope, dst)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_bin;
CREATE TABLE IF NOT EXISTS vector_profile (
    scope          VARCHAR(512) CHARACTER SET ascii NOT NULL,
    profile_id     VARCHAR(512) CHARACTER SET ascii NOT NULL,
    model_id       VARCHAR(512) NOT NULL,
    model_revision VARCHAR(512) NOT NULL,
    dimension      INT          NOT NULL,
    metric         VARCHAR(32)  NOT NULL,
    normalization  VARCHAR(64)  NOT NULL,
    PRIMARY KEY (scope, profile_id)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_bin;
CREATE TABLE IF NOT EXISTS vector_item (
    scope      VARCHAR(512) CHARACTER SET ascii NOT NULL,
    profile_id VARCHAR(512) CHARACTER SET ascii NOT NULL,
    id         VARCHAR(512) CHARACTER SET ascii NOT NULL,
    revision   VARCHAR(512) NOT NULL,
    vector     LONGTEXT     NOT NULL,
    metadata   LONGTEXT     NOT NULL,
    PRIMARY KEY (scope, profile_id, id)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_bin;
CREATE TABLE IF NOT EXISTS fulltext_doc (
    scope    VARCHAR(512) CHARACTER SET ascii NOT NULL,
    analyzer VARCHAR(128) CHARACTER SET ascii NOT NULL,
    id       VARCHAR(512) CHARACTER SET ascii NOT NULL,
    revision VARCHAR(512) NOT NULL,
    fields   LONGTEXT     NOT NULL,
    all_text LONGTEXT     NOT NULL,
    PRIMARY KEY (scope, analyzer, id),
    FULLTEXT KEY fulltext_all (all_text) WITH PARSER ngram
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_bin;
";

fn scope_key(scope: &ScopeRef) -> String {
    storage_ports::scope_key(scope)
}

/// Rewrite legacy two-part `tenant␟project` graph scopes to the canonical
/// six-component key (RM-B5 / RM-C3; one-time, idempotent).
///
/// Each legacy row is copied under the canonical key (`INSERT IGNORE` keeps an
/// existing canonical row) and the legacy row is then removed, so a read —
/// and `purge_scope` — reaches the graph projection without a stale duplicate.
fn rekey_legacy_graph_scopes(client: &mut Conn) -> PortResult<()> {
    for table in ["graph_node", "graph_edge"] {
        let rows = query_rows(
            &mut *client,
            &format!("SELECT DISTINCT scope FROM {table}"),
            Vec::new(),
        )?;
        let legacy: Vec<String> = rows
            .iter()
            .filter_map(|row| mysql_text(&row[0]).ok())
            .filter(|scope| storage_ports::rekey_legacy_tenant_project_key(scope).is_some())
            .collect();
        let columns = if table == "graph_node" {
            "id, payload"
        } else {
            "id, src, dst, payload"
        };
        for old in legacy {
            let Some(new) = storage_ports::rekey_legacy_tenant_project_key(&old) else {
                continue;
            };
            client
                .exec_drop(
                    format!(
                        "INSERT IGNORE INTO {table} (scope, {columns})
                         SELECT ?, {columns} FROM {table} WHERE scope = ?"
                    )
                    .as_str(),
                    (new.as_str(), old.as_str()),
                )
                .map_err(to_internal)?;
            client
                .exec_drop(
                    format!("DELETE FROM {table} WHERE scope = ?").as_str(),
                    (old.as_str(),),
                )
                .map_err(to_internal)?;
        }
    }
    Ok(())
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

/// Smallest string greater than every string starting with `prefix`.
///
/// `list` needs the prefix enforced on *every* page, not just the first: a cursor
/// alone would let keys after the prefix range (e.g. `other:1` after `canon:*`)
/// leak into a later page.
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

fn internal(message: impl Into<String>) -> StorageError {
    StorageError::Internal(message.into())
}

fn lock_error() -> StorageError {
    internal("mysql connection lock poisoned")
}

fn to_internal(error: mysql::Error) -> StorageError {
    internal(format!("mysql: {error}"))
}

/// How many times a transaction is attempted before a transient lock abort
/// (deadlock / lock-wait timeout) is surfaced to the caller.
const LOCK_RETRY_LIMIT: u8 = 5;

/// True for the two InnoDB lock aborts that roll the whole transaction back
/// and are safe to retry: 1213 (deadlock victim) and 1205 (lock-wait timeout).
/// The check is on the mapped error's reason, which carries the server's
/// canonical `ERROR <code>` text from the MySQL server.
fn is_transient_lock_abort(error: &StorageError) -> bool {
    match error {
        StorageError::Internal(reason) => {
            reason.contains("ERROR 1213") || reason.contains("ERROR 1205")
        }
        _ => false,
    }
}

fn decode_value(raw: &str, column: &'static str) -> Result<Value, StorageError> {
    serde_json::from_str(raw)
        .map_err(|error| internal(format!("column {column} is not JSON: {error}")))
}

/// Text columns arrive as `MySqlValue::Bytes`; decode strictly.
fn mysql_text(value: &MySqlValue) -> Result<String, StorageError> {
    match value {
        MySqlValue::Bytes(bytes) => String::from_utf8(bytes.clone())
            .map_err(|error| internal(format!("column is not valid UTF-8: {error}"))),
        other => Err(internal(format!("unexpected text column {other:?}"))),
    }
}

/// A parameterised query: `exec_iter` (binary protocol) with rows unwrapped to
/// owned `MySqlValue`s, so the decoding stays in one place instead of
/// per-column casts.
fn query_rows(
    client: &mut Conn,
    sql: &str,
    params: Vec<MySqlValue>,
) -> PortResult<Vec<Vec<MySqlValue>>> {
    let mut result = client.exec_iter(sql, params).map_err(to_internal)?;
    let mut rows = Vec::new();
    if let Some(iter) = result.iter() {
        for row in iter {
            let row = row.map_err(to_internal)?;
            rows.push(row.unwrap());
        }
    }
    Ok(rows)
}

/// Integer columns arrive in the shape the crate decoded them to; the DDL uses
/// `BIGINT`/`INT`, which this crate maps to its native integer values. Both
/// the native variant and the raw `Bytes` form are accepted so the decoding
/// never depends on a crate-internal wire detail.
fn mysql_int(value: &MySqlValue) -> Result<i64, StorageError> {
    match value {
        MySqlValue::Int(value) => Ok(*value),
        MySqlValue::UInt(value) => i64::try_from(*value)
            .map_err(|error| internal(format!("unsigned value out of range: {error}"))),
        MySqlValue::Bytes(bytes) => {
            let raw: [u8; 8] = bytes
                .as_slice()
                .try_into()
                .map_err(|_| internal(format!("integer column has width {}", bytes.len())))?;
            Ok(i64::from_le_bytes(raw))
        }
        other => Err(internal(format!("unexpected integer column {other:?}"))),
    }
}

fn unsigned(value: &MySqlValue, column: &'static str) -> Result<u64, StorageError> {
    u64::try_from(mysql_int(value)?)
        .map_err(|error| internal(format!("negative {column}: {error}")))
}

/// Redacts credentials before a DSN reaches an error message.
///
/// Recognised form: `mysql://user:pass@host/db` — everything before `@` is
/// masked. A bare `host:port` is echoed (it is not a secret).
fn dsn_hint(dsn: &str) -> String {
    match dsn.rsplit_once('@') {
        Some((_, tail)) => format!("***@{tail}"),
        None => dsn.to_string(),
    }
}

/// Build connection options from a DSN.
///
/// `mysql://[user[:pass]@]host[:port][/database]` is the canonical form; a bare
/// `host[:port]` connects without credentials (deployment-level authentication
/// or a local test server).
fn connect_opts(dsn: &str) -> Result<Conn, mysql::Error> {
    if let Some(rest) = dsn.strip_prefix("mysql://") {
        let (authority, database) = match rest.split_once('/') {
            Some((authority, database)) => (authority, Some(database)),
            None => (rest, None),
        };
        let (userinfo, hostport) = match authority.split_once('@') {
            Some((userinfo, hostport)) => (Some(userinfo), hostport),
            None => (None, authority),
        };
        let (host, port) = match hostport.rsplit_once(':') {
            Some((host, port)) => (host, port.parse::<u16>().ok()),
            None => (hostport, None),
        };
        let mut builder = OptsBuilder::new()
            .ip_or_hostname(Some(host))
            .tcp_port(port.unwrap_or(3306))
            .prefer_socket(false);
        if let Some(userinfo) = userinfo {
            match userinfo.split_once(':') {
                Some((user, password)) => {
                    builder = builder.user(Some(user)).pass(Some(password));
                }
                None => builder = builder.user(Some(userinfo)),
            }
        }
        if let Some(database) = database.filter(|db| !db.is_empty()) {
            builder = builder.db_name(Some(database.to_string()));
        }
        return Conn::new(builder);
    }
    let (host, port) = match dsn.rsplit_once(':') {
        Some((host, port)) => (host, port.parse::<u16>().ok()),
        None => (dsn, None),
    };
    Conn::new(
        OptsBuilder::new()
            .ip_or_hostname(Some(host))
            .tcp_port(port.unwrap_or(3306))
            .prefer_socket(false),
    )
}

/// Canonical store backed by MySQL / MariaDB (InnoDB).
pub struct MysqlStore {
    dsn: String,
    client: Mutex<Conn>,
}

impl MysqlStore {
    /// Connect and apply the DDL. One connection, owned by the store: the
    /// canonical store needs a single writer, not a pool.
    ///
    /// # Errors
    /// Returns [`StorageError::Internal`] when the server is unreachable or the
    /// DDL cannot be applied.
    pub fn connect(dsn: &str) -> PortResult<Self> {
        let mut client = connect_opts(dsn)
            .map_err(|error| internal(format!("cannot connect to `{}`: {error}", dsn_hint(dsn))))?;
        // READ COMMITTED for every transaction on this connection: it matches
        // PostgreSQL's server default (the cross-backend parity the canonical
        // contract tests), and it drops InnoDB's next-key/gap locking, which
        // under the REPEATABLE READ default deadlocks concurrent writers on
        // *different* scopes (adjacent index gaps). The transactional contract
        // needs no snapshot isolation — every read-modify-write holds `FOR
        // UPDATE` row locks, which READ COMMITTED keeps.
        client
            .query_drop("SET SESSION TRANSACTION ISOLATION LEVEL READ COMMITTED")
            .map_err(to_internal)?;
        // Each statement is `CREATE TABLE IF NOT EXISTS`, so re-running the DDL
        // is idempotent; concurrent creators race on the primary key and the
        // loser's IF NOT EXISTS resolves on retry.
        for statement in split_ddl(DDL) {
            client
                .query_drop(statement)
                .map_err(|error| internal(format!("cannot apply DDL: {error}")))?;
        }
        // RM-B5 / RM-C3: rewrite legacy two-part graph scopes to the canonical
        // six-component key so reads and `purge_scope` reach the projection.
        rekey_legacy_graph_scopes(&mut client)?;
        client
            .exec_drop(
                "INSERT INTO adapter_ddl (sid, version) VALUES (1, ?)
                 ON DUPLICATE KEY UPDATE version = VALUES(version)",
                (DDL_VERSION.to_string(),),
            )
            .map_err(to_internal)?;
        Ok(Self {
            dsn: dsn.to_string(),
            client: Mutex::new(client),
        })
    }

    /// Connect using [`DSN_ENV`].
    ///
    /// # Errors
    /// Returns [`StorageError::CapabilityUnavailable`] when the variable is unset.
    pub fn from_env() -> PortResult<Self> {
        match std::env::var(DSN_ENV) {
            Ok(dsn) if !dsn.trim().is_empty() => Self::connect(&dsn),
            _ => Err(StorageError::CapabilityUnavailable {
                capability: "mysql",
            }),
        }
    }

    /// DSN this store was opened with.
    pub fn dsn(&self) -> &str {
        &self.dsn
    }

    /// Deletes every row of one scope. Used by tests and by the cutover runbook;
    /// it is scope-keyed, so it can never touch another tenant's data.
    ///
    /// # Errors
    /// Returns the underlying SQL error.
    pub fn purge_scope(&self, scope: &ScopeRef) -> PortResult<u64> {
        validate_scope(scope)?;
        let mut client = self.client.lock().map_err(|_| lock_error())?;
        let key = scope_key(scope);
        let mut removed = 0u64;
        // Every table keyed by the scope: canonical rows, the durable outbox,
        // and the derived projections (full-text, vector, graph).
        for table in [
            "metadata",
            "manifest",
            "writer",
            "outbox",
            "outbox_ack",
            "outbox_dead",
            "fulltext_doc",
            "vector_item",
            "vector_profile",
            "graph_node",
            "graph_edge",
        ] {
            let sql = format!("DELETE FROM {table} WHERE scope = ?");
            client
                .exec_drop(sql.as_str(), (key.clone(),))
                .map_err(to_internal)?;
            removed += client.affected_rows();
        }
        Ok(removed)
    }

    /// Run `body` inside a transaction that commits on success and rolls back on
    /// any error. The whole canonical surface writes through this helper so the
    /// transactional contract has exactly one shape.
    ///
    /// Transient InnoDB lock aborts (deadlock victim 1213, lock-wait timeout
    /// 1205) are retried up to [`LOCK_RETRY_LIMIT`] times: the server has
    /// already rolled the transaction back, and every operation here is a
    /// read-modify-write under `FOR UPDATE`, so a fresh attempt re-reads the
    /// current state instead of acting on a stale one.
    fn transaction<T, F>(&self, mut body: F) -> PortResult<T>
    where
        F: FnMut(&mut Conn) -> PortResult<T>,
    {
        let mut client = self.client.lock().map_err(|_| lock_error())?;
        let mut attempts = 0u8;
        loop {
            attempts += 1;
            client
                .query_drop("START TRANSACTION")
                .map_err(to_internal)?;
            match body(&mut client) {
                Ok(value) => {
                    client.query_drop("COMMIT").map_err(to_internal)?;
                    return Ok(value);
                }
                Err(error) => {
                    // Best effort: a failed ROLLBACK must not mask the original error.
                    let _ = client.query_drop("ROLLBACK");
                    if attempts < LOCK_RETRY_LIMIT && is_transient_lock_abort(&error) {
                        continue;
                    }
                    return Err(error);
                }
            }
        }
    }
}

/// Split the DDL script on statement-terminating semicolons.
fn split_ddl(script: &str) -> impl Iterator<Item = &str> {
    script.split(';').map(str::trim).filter(|s| !s.is_empty())
}

impl MetadataPort for MysqlStore {
    fn put_cas(
        &self,
        scope: &ScopeRef,
        key: &str,
        value: Value,
        expected_revision: Option<u64>,
    ) -> PortResult<MetadataEntry> {
        validate_scope(scope)?;
        let key_owned = key.to_string();
        let scope_key_value = scope_key(scope);
        self.transaction(move |client| {
            // Create-if-absent is its own atomic step: `SELECT ... FOR UPDATE`
            // locks a row that does not exist yet, so two concurrent creators
            // would both compute revision 1 and one would silently overwrite
            // the other. `INSERT IGNORE` makes exactly one creator win; the
            // loser falls through to the locked read and bumps the real
            // revision.
            if expected_revision.is_none() {
                let etag = etag_of(&key_owned, 1, &value);
                client
                    .exec_drop(
                        "INSERT IGNORE INTO metadata (scope, mkey, revision, etag, value)
                         VALUES (?, ?, 1, ?, ?)",
                        (
                            scope_key_value.clone(),
                            key_owned.clone(),
                            1u64,
                            etag.clone(),
                            value.to_string(),
                        ),
                    )
                    .map_err(to_internal)?;
                if client.affected_rows() == 1 {
                    return Ok(MetadataEntry {
                        key: key.to_string(),
                        revision: 1,
                        etag,
                        value: value.clone(),
                    });
                }
            }
            // `FOR UPDATE` gives the read-modify-write the same serialisation
            // PostgreSQL's row lock provides: under InnoDB a plain SELECT would
            // not lock the row (at any isolation level).
            let rows = query_rows(
                client,
                "SELECT revision FROM metadata WHERE scope = ? AND mkey = ? FOR UPDATE",
                vec![
                    MySqlValue::Bytes(scope_key_value.as_bytes().to_vec()),
                    MySqlValue::Bytes(key_owned.as_bytes().to_vec()),
                ],
            )?;
            let current = rows
                .first()
                .and_then(|row| row.first())
                .map(|revision| unsigned(revision, "metadata.revision"))
                .transpose()?;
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
            client
                .exec_drop(
                    "INSERT INTO metadata (scope, mkey, revision, etag, value)
                     VALUES (?, ?, ?, ?, ?)
                     ON DUPLICATE KEY UPDATE
                       revision = VALUES(revision), etag = VALUES(etag), value = VALUES(value)",
                    (
                        scope_key_value.clone(),
                        key_owned.clone(),
                        revision,
                        etag.clone(),
                        value.to_string(),
                    ),
                )
                .map_err(to_internal)?;
            // Cloned, not moved: the transaction body may run again on a
            // transient lock abort, so it must not consume its captures.
            Ok(MetadataEntry {
                key: key.to_string(),
                revision,
                etag,
                value: value.clone(),
            })
        })
    }

    fn get(&self, scope: &ScopeRef, key: &str) -> PortResult<Option<MetadataEntry>> {
        validate_scope(scope)?;
        let mut client = self.client.lock().map_err(|_| lock_error())?;
        let rows = query_rows(
            &mut client,
            "SELECT mkey, revision, etag, value FROM metadata WHERE scope = ? AND mkey = ?",
            vec![
                MySqlValue::Bytes(scope_key(scope).into_bytes()),
                MySqlValue::Bytes(key.as_bytes().to_vec()),
            ],
        )?;
        match rows.first() {
            None => Ok(None),
            Some(row) => Ok(Some(MetadataEntry {
                key: mysql_text(&row[0])?,
                revision: unsigned(&row[1], "metadata.revision")?,
                etag: mysql_text(&row[2])?,
                value: decode_value(&mysql_text(&row[3])?, "metadata.value")?,
            })),
        }
    }

    fn list(
        &self,
        scope: &ScopeRef,
        prefix: &str,
        limit: usize,
        cursor: Option<&str>,
    ) -> PortResult<(Vec<MetadataEntry>, Option<String>)> {
        validate_scope(scope)?;
        let mut client = self.client.lock().map_err(|_| lock_error())?;
        // The prefix bounds every page (not only the first), and a cursor is the
        // last key already returned, so the next page starts strictly after it.
        let lower = prefix.to_string();
        let upper = prefix_upper(prefix);
        let cursor_owned = cursor.map(str::to_string);
        let mut params: Vec<MySqlValue> = vec![MySqlValue::Bytes(scope_key(scope).into_bytes())];
        let mut sql = String::from(
            "SELECT mkey, revision, etag, value FROM metadata WHERE scope = ? AND mkey >= ?",
        );
        params.push(MySqlValue::Bytes(lower.into_bytes()));
        if let Some(upper) = &upper {
            sql.push_str(" AND mkey < ?");
            params.push(MySqlValue::Bytes(upper.clone().into_bytes()));
        }
        if let Some(cursor_owned) = &cursor_owned {
            sql.push_str(" AND mkey > ?");
            params.push(MySqlValue::Bytes(cursor_owned.clone().into_bytes()));
        }
        sql.push_str(" ORDER BY mkey ASC LIMIT ?");
        params.push(MySqlValue::UInt((limit as u64) + 1));
        let rows = query_rows(&mut client, &sql, params)?;
        let mut entries: Vec<MetadataEntry> = Vec::new();
        for row in &rows {
            entries.push(MetadataEntry {
                key: mysql_text(&row[0])?,
                revision: unsigned(&row[1], "metadata.revision")?,
                etag: mysql_text(&row[2])?,
                value: decode_value(&mysql_text(&row[3])?, "metadata.value")?,
            });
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
        let mut client = self.client.lock().map_err(|_| lock_error())?;
        client
            .exec_drop(
                "INSERT INTO manifest (scope, mname, generation) VALUES (?, ?, ?)
                 ON DUPLICATE KEY UPDATE generation = VALUES(generation)",
                (scope_key(scope), name.to_string(), generation.to_string()),
            )
            .map_err(to_internal)?;
        Ok(())
    }

    fn get_manifest(&self, scope: &ScopeRef, name: &str) -> PortResult<Option<String>> {
        validate_scope(scope)?;
        let mut client = self.client.lock().map_err(|_| lock_error())?;
        let rows = query_rows(
            &mut client,
            "SELECT generation FROM manifest WHERE scope = ? AND mname = ?",
            vec![
                MySqlValue::Bytes(scope_key(scope).into_bytes()),
                MySqlValue::Bytes(name.as_bytes().to_vec()),
            ],
        )?;
        match rows.first().and_then(|row| row.first()) {
            Some(generation) => Ok(Some(mysql_text(generation)?)),
            None => Ok(None),
        }
    }

    fn acquire_writer(&self, scope: &ScopeRef, aggregate: &str, token: &str) -> PortResult<()> {
        validate_scope(scope)?;
        let aggregate_owned = aggregate.to_string();
        let token_owned = token.to_string();
        self.transaction(move |client| {
            // RM-C4: one conditional step decides the lease. `SELECT … FOR
            // UPDATE` locks no row when the lease does not exist yet, so two
            // first-time holders both saw `None` and both were accepted.
            // Re-taking the caller's OWN lease is idempotent (the UPDATE hits
            // its row); a different holder makes the conditional UPDATE touch
            // 0 rows and the INSERT IGNORE a duplicate — 0 affected rows —
            // which is the Conflict.
            client
                .exec_drop(
                    "UPDATE writer SET token = ?
                      WHERE scope = ? AND aggregate = ? AND token = ?",
                    (
                        token_owned.clone(),
                        scope_key(scope),
                        aggregate_owned.clone(),
                        token_owned.clone(),
                    ),
                )
                .map_err(to_internal)?;
            if client.affected_rows() == 1 {
                return Ok(());
            }
            client
                .exec_drop(
                    "INSERT IGNORE INTO writer (scope, aggregate, token) VALUES (?, ?, ?)",
                    (
                        scope_key(scope),
                        aggregate_owned.clone(),
                        token_owned.clone(),
                    ),
                )
                .map_err(to_internal)?;
            if client.affected_rows() == 1 {
                Ok(())
            } else {
                Err(StorageError::Conflict {
                    collection: "writer",
                    key: aggregate.to_string(),
                    expected_revision: 0,
                    actual_revision: 1,
                })
            }
        })
    }
}

impl OutboxPort for MysqlStore {
    fn enqueue(&self, scope: &ScopeRef, event: OutboxEvent) -> PortResult<()> {
        validate_scope(scope)?;
        let scope_key_value = scope_key(scope);
        self.transaction(move |client| {
            // RM-C5: the sequence is allocated in the same statement that
            // inserts (a separate `MAX(seq)` read let two concurrent enqueues
            // pick the same number). `ON DUPLICATE KEY UPDATE seq = seq` keeps
            // the idempotent no-op for a repeated event id.
            client
                .exec_drop(
                    "INSERT INTO outbox
                     (scope, seq, event_id, event_type, event_version, aggregate_ref,
                      aggregate_revision, payload, idempotency_key)
                     SELECT ?, COALESCE(MAX(seq), 0) + 1, ?, ?, ?, ?, ?, ?, ?
                     FROM outbox WHERE scope = ?
                     ON DUPLICATE KEY UPDATE seq = seq",
                    (
                        scope_key_value.clone(),
                        event.event_id.clone(),
                        event.event_type.clone(),
                        event.event_version,
                        event.aggregate_ref.clone(),
                        event.aggregate_revision,
                        event.payload.to_string(),
                        // Cloned, not moved: the transaction body may run again
                        // on a transient lock abort.
                        event.idempotency_key.clone(),
                        scope_key_value.clone(),
                    ),
                )
                .map_err(to_internal)?;
            Ok(())
        })
    }

    fn pending(
        &self,
        scope: &ScopeRef,
        consumer: &str,
        limit: usize,
    ) -> PortResult<Vec<OutboxEvent>> {
        validate_scope(scope)?;
        let mut client = self.client.lock().map_err(|_| lock_error())?;
        let scope = scope_key(scope);
        let consumer = consumer.to_string();
        let rows = query_rows(
            &mut client,
            "SELECT event_id, event_type, event_version, aggregate_ref, aggregate_revision,
                    payload, idempotency_key
             FROM outbox
             WHERE scope = ?
               AND event_id NOT IN (SELECT event_id FROM outbox_ack WHERE scope = ? AND consumer = ?)
               AND event_id NOT IN (SELECT event_id FROM outbox_dead WHERE scope = ? AND consumer = ?)
             ORDER BY seq ASC LIMIT ?",
            vec![
                MySqlValue::Bytes(scope.as_bytes().to_vec()),
                MySqlValue::Bytes(scope.as_bytes().to_vec()),
                MySqlValue::Bytes(consumer.as_bytes().to_vec()),
                MySqlValue::Bytes(scope.as_bytes().to_vec()),
                MySqlValue::Bytes(consumer.as_bytes().to_vec()),
                MySqlValue::UInt(limit as u64),
            ],
        )?;
        let mut events = Vec::new();
        for row in &rows {
            events.push(OutboxEvent {
                event_id: mysql_text(&row[0])?,
                event_type: mysql_text(&row[1])?,
                event_version: u64::try_from(mysql_int(&row[2])?)
                    .map_err(|error| internal(format!("negative event_version: {error}")))?
                    as u32,
                aggregate_ref: mysql_text(&row[3])?,
                aggregate_revision: unsigned(&row[4], "aggregate_revision")?,
                payload: decode_value(&mysql_text(&row[5])?, "outbox.payload")?,
                idempotency_key: match &row[6] {
                    MySqlValue::NULL => None,
                    key => Some(mysql_text(key)?),
                },
            });
        }
        Ok(events)
    }

    fn ack(&self, scope: &ScopeRef, consumer: &str, event_id: &str) -> PortResult<()> {
        validate_scope(scope)?;
        let mut client = self.client.lock().map_err(|_| lock_error())?;
        client
            .exec_drop(
                "INSERT IGNORE INTO outbox_ack (scope, consumer, event_id) VALUES (?, ?, ?)",
                (scope_key(scope), consumer.to_string(), event_id.to_string()),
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
        let mut client = self.client.lock().map_err(|_| lock_error())?;
        client
            .exec_drop(
                "INSERT INTO outbox_dead (scope, consumer, event_id, reason) VALUES (?, ?, ?, ?)
                 ON DUPLICATE KEY UPDATE reason = VALUES(reason)",
                (
                    scope_key(scope),
                    consumer.to_string(),
                    event_id.to_string(),
                    reason.to_string(),
                ),
            )
            .map_err(to_internal)?;
        Ok(())
    }

    fn dead_letters(&self, scope: &ScopeRef, consumer: &str) -> PortResult<Vec<String>> {
        validate_scope(scope)?;
        let mut client = self.client.lock().map_err(|_| lock_error())?;
        let rows = query_rows(
            &mut client,
            "SELECT event_id FROM outbox_dead WHERE scope = ? AND consumer = ? ORDER BY event_id",
            vec![
                MySqlValue::Bytes(scope_key(scope).into_bytes()),
                MySqlValue::Bytes(consumer.as_bytes().to_vec()),
            ],
        )?;
        rows.iter()
            .map(|row| {
                row.first()
                    .map(mysql_text)
                    .unwrap_or_else(|| Err(internal("empty row")))
            })
            .collect()
    }
}

impl storage_ports::SchemaVersionPort for MysqlStore {
    fn schema_version(&self) -> PortResult<u32> {
        let mut client = self.client.lock().map_err(|_| lock_error())?;
        let rows = query_rows(
            &mut client,
            "SELECT version FROM canonical_schema WHERE sid = 1",
            vec![],
        )?;
        match rows.first().and_then(|row| row.first()) {
            Some(version) => {
                let value = mysql_int(version)?;
                if value > 0 {
                    Ok(value as u32)
                } else {
                    Ok(storage_ports::migrations::legacy_canonical_version())
                }
            }
            // No row yet: a database created before versioning existed is v1.
            None => Ok(storage_ports::migrations::legacy_canonical_version()),
        }
    }

    fn set_schema_version(&self, version: u32) -> PortResult<()> {
        let mut client = self.client.lock().map_err(|_| lock_error())?;
        client
            .exec_drop(
                "INSERT INTO canonical_schema (sid, version) VALUES (1, ?)
                 ON DUPLICATE KEY UPDATE version = VALUES(version)",
                (version,),
            )
            .map_err(to_internal)?;
        Ok(())
    }
}

impl storage_ports::MigrationStore for MysqlStore {
    fn metadata(&self) -> &dyn MetadataPort {
        self
    }
}

impl CapabilityProbe for MysqlStore {
    fn capabilities(&self) -> AdapterCapabilities {
        capabilities_with(Some(self.dsn()))
    }
}

/// Capabilities as the router sees them: available only with a real DSN.
pub fn capabilities_with(dsn: Option<&str>) -> AdapterCapabilities {
    match dsn {
        Some(dsn) if !dsn.trim().is_empty() => AdapterCapabilities {
            adapter_id: "mysql".to_string(),
            adapter_version: "0.1.0".to_string(),
            backend_kind: BackendKind::Sql,
            logical_contract_version: "1.2.3".to_string(),
            adapter_schema_version: DDL_VERSION.to_string(),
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
            // ML-B6 behaviour note: the server's ngram parser emits 2-gram
            // tokens — a valid segmentation for CJK (no word segmenter
            // needed), but Latin text splits into 2-character fragments, so
            // recall is high while precision drops (every 2-letter fragment
            // of a query matches any document containing it). Queries
            // shorter than the n-gram size cannot match (stated in the
            // module doc). The id describes the real parser: `ngram-v1`.
            fulltext_analyzers: vec!["ngram-v1".to_string()],
            durable_outbox: true,
            durable_canonical_transaction: true,
            delete_tombstone: true,
            backup_restore: false,
            max_batch_size: 1000,
            available: true,
            unavailable_reason: String::new(),
        },
        _ => unavailable_adapter(
            "mysql",
            BackendKind::Sql,
            "no MySQL DSN configured: set UKMA_MYSQL_DSN to enable the MySQL canonical store",
        ),
    }
}

/// Capabilities from the environment.
pub fn capabilities() -> AdapterCapabilities {
    let dsn = std::env::var(DSN_ENV).ok();
    capabilities_with(dsn.as_deref())
}

/// Whether [`DSN_ENV`] is set.
pub fn is_configured() -> bool {
    std::env::var(DSN_ENV)
        .map(|dsn| !dsn.trim().is_empty())
        .unwrap_or(false)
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
        payload: serde_json::json!({"event": event_type}),
        idempotency_key: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ML-B6: the `ngram-v1` declaration is DB-free and describes the real
    /// parser (the server's ngram, 2-gram; the behaviour note lives at the
    /// declaration site). The unconfigured variant stays unavailable with a
    /// named reason.
    #[test]
    fn the_ngram_analyzer_declaration_is_db_free_and_honest() {
        let configured = capabilities_with(Some("mysql://user@127.0.0.1:33306/ukma_test"));
        assert_eq!(configured.fulltext_analyzers, vec!["ngram-v1".to_string()]);
        let unconfigured = capabilities_with(None);
        assert!(!unconfigured.available);
        assert!(
            unconfigured.unavailable_reason.contains("UKMA_MYSQL_DSN"),
            "{:?}",
            unconfigured.unavailable_reason
        );
    }
}
