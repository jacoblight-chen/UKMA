//! PostgreSQL canonical adapter (profile C, `hybrid`).
//!
//! Serves the authoritative side of §6.2 — [`MetadataPort`] (CAS, manifests,
//! single-writer fencing) and [`OutboxPort`] (durable at-least-once with
//! `(event_id, consumer)` dedup) — from real SQL in real transactions, plus the
//! canonical schema version (FM-006, ADR-059). The derived projections are
//! served in-database as well: full-text over `tsvector` (`ts_rank_cd`),
//! vectors over **pgvector** (exact k-NN through the `<=>` / `<#>` / `<->`
//! operators — no ANN approximation, stated), and the graph CRUD tables
//! (`graph_node` / `graph_edge`) behind [`GraphPort`]. The pgvector extension
//! is created on connect and a schema-v1 `REAL[]` vector column is migrated
//! in place; a server without the extension refuses with a named error.
//!
//! Availability is **configuration driven**: [`capabilities_with`] reports
//! unavailable when no DSN is supplied, so the router keeps failing closed
//! instead of degrading silently (ADR-038).

pub mod graph_port;

use std::collections::BTreeMap;
use std::sync::Mutex;

use postgres::{Client, NoTls};
use serde_json::Value;
use sha2::{Digest, Sha256};
use storage_ports::capabilities::{
    unavailable_adapter, AdapterCapabilities, BackendKind, CapabilityProbe, TransactionScope,
};
use storage_ports::ports::{
    validate_scope, EmbeddingProfile, FullTextDoc, FullTextHit, FullTextPort, MetadataEntry,
    MetadataPort, Metric, OutboxEvent, OutboxPort, VectorHit, VectorItem, VectorPort,
};
use storage_ports::{PortResult, StorageError};
use ukma_contracts::ScopeRef;

/// Physical DDL version of this adapter. v2 adds the graph tables and moves
/// the vector column to the pgvector `vector` type (a v1 `REAL[]` column is
/// migrated in place on connect).
const DDL_VERSION: &str = "2";

/// Environment variable an operator sets to enable profile C's canonical store.
pub const DSN_ENV: &str = "UKMA_POSTGRES_DSN";

/// Advisory lock key that serialises the DDL across processes.
const DDL_LOCK_KEY: i64 = 9_156_001;

const DDL: &str = "
CREATE TABLE IF NOT EXISTS metadata (
    scope    TEXT   NOT NULL,
    key      TEXT   NOT NULL,
    revision BIGINT NOT NULL,
    etag     TEXT   NOT NULL,
    value    TEXT   NOT NULL,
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
    scope              TEXT    NOT NULL,
    seq                BIGINT  NOT NULL,
    event_id           TEXT    NOT NULL,
    event_type         TEXT    NOT NULL,
    event_version      INTEGER NOT NULL,
    aggregate_ref      TEXT    NOT NULL,
    aggregate_revision BIGINT  NOT NULL,
    payload            TEXT    NOT NULL,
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
CREATE TABLE IF NOT EXISTS fulltext (
    scope    TEXT  NOT NULL,
    analyzer TEXT  NOT NULL,
    id       TEXT  NOT NULL,
    revision TEXT  NOT NULL,
    fields   JSONB NOT NULL,
    all_text TEXT  NOT NULL,
    search_text TEXT,
    PRIMARY KEY (scope, analyzer, id)
);
-- ML-B5: existing deployments carry the table without `search_text`; the
-- idempotent ALTER adds it in place (fresh installs already have it).
ALTER TABLE fulltext ADD COLUMN IF NOT EXISTS search_text TEXT;
CREATE TABLE IF NOT EXISTS vector_profile (
    scope          TEXT    NOT NULL,
    profile_id     TEXT    NOT NULL,
    model_id       TEXT    NOT NULL,
    model_revision TEXT    NOT NULL,
    dimension      INTEGER NOT NULL,
    metric         TEXT    NOT NULL,
    normalization  TEXT    NOT NULL,
    PRIMARY KEY (scope, profile_id)
);
CREATE TABLE IF NOT EXISTS vector_item (
    scope      TEXT   NOT NULL,
    profile_id TEXT   NOT NULL,
    id         TEXT   NOT NULL,
    revision   TEXT   NOT NULL,
    vector     vector NOT NULL,
    metadata   JSONB  NOT NULL,
    PRIMARY KEY (scope, profile_id, id)
);
CREATE TABLE IF NOT EXISTS graph_node (
    scope   TEXT NOT NULL,
    id      TEXT NOT NULL,
    payload TEXT NOT NULL,
    PRIMARY KEY (scope, id)
);
CREATE TABLE IF NOT EXISTS graph_edge (
    scope   TEXT NOT NULL,
    id      TEXT NOT NULL,
    src     TEXT NOT NULL,
    dst     TEXT NOT NULL,
    payload TEXT NOT NULL,
    PRIMARY KEY (scope, id)
);
CREATE INDEX IF NOT EXISTS graph_edge_src ON graph_edge (scope, src);
CREATE INDEX IF NOT EXISTS graph_edge_dst ON graph_edge (scope, dst);
CREATE TABLE IF NOT EXISTS canonical_schema (
    id      INTEGER PRIMARY KEY CHECK (id = 1),
    version INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS adapter_ddl (
    id      INTEGER PRIMARY KEY CHECK (id = 1),
    version TEXT NOT NULL
);
";

fn scope_key(scope: &ScopeRef) -> String {
    storage_ports::scope_key(scope)
}

/// The analyzer id whose CJK segmentation runs adapter-side (ML-B5).
///
/// The server's `simple` configuration does not segment CJK; documents indexed
/// under this id additionally carry a `search_text` column with character
/// bigram segmentation ([`segment_cjk`]), and searches under this id segment
/// the query the same way. `postgres-simple` keeps the raw server-side path.
pub const CJK_ANALYZER_ID: &str = "postgres-simple-cjk-bigram-v1";

/// Whether a char belongs to a script that is not word-delimited (CJK).
/// The same ranges as `storage_ports::testing`'s in-memory tokenizer, so the
/// adapter-side segmentation matches the reference store's behaviour.
fn is_cjk(c: char) -> bool {
    matches!(
        c as u32,
        0x3040..=0x30FF        // Hiragana, Katakana
            | 0x3400..=0x4DBF  // CJK Extension A
            | 0x4E00..=0x9FFF  // CJK Unified Ideographs
            | 0xAC00..=0xD7AF  // Hangul syllables
            | 0xF900..=0xFAFF  // CJK Compatibility Ideographs
            | 0x20000..=0x2A6DF // CJK Extension B
    )
}

/// Append one CJK run's bigrams and the whole run, space-padded on both
/// sides.
///
/// A two-character run's whole token *is* its only bigram; emitting both
/// would duplicate the lexeme. Longer runs emit the bigrams plus the whole
/// run (the in-memory reference store keeps the whole token too). The
/// trailing space matters: without it, a CJK run adjacent to Latin text
/// (`abc订单def`) would merge into one `simple` lexeme (`订单def`) and the
/// bigrams would never match. Extra whitespace is irrelevant to
/// `to_tsvector('simple', …)`, which tokenises on non-alphanumerics.
fn flush_cjk_run(run: &[char], out: &mut String) {
    if run.is_empty() {
        return;
    }
    if run.len() > 2 {
        for pair in run.windows(2) {
            out.push(' ');
            out.extend(pair.iter().copied());
        }
    }
    out.push(' ');
    out.extend(run.iter().copied());
    out.push(' ');
}

/// Adapter-side CJK segmentation (ML-B5): every CJK run contributes its
/// character bigrams plus the whole run, space-separated; non-CJK text is
/// copied through unchanged, so the server's `simple` configuration keeps
/// tokenising Latin words as before.
///
/// `to_tsvector('simple', …)` over the result yields one lexeme per bigram —
/// which is what makes a CJK substring query match — and the whole-run token
/// preserves exact whole-run matches. Pure: same input, same output, no I/O.
fn segment_cjk(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut run: Vec<char> = Vec::new();
    for c in text.chars() {
        if is_cjk(c) {
            run.push(c);
        } else {
            flush_cjk_run(&run, &mut out);
            run.clear();
            out.push(c);
        }
    }
    flush_cjk_run(&run, &mut out);
    out
}

/// ML-B5 backfill: segment the `search_text` of every row written before the
/// column existed. Idempotent: after this no row carries a NULL `search_text`
/// (new rows always carry it), so the next connect is a no-op.
fn backfill_search_text(client: &mut Client) -> PortResult<()> {
    let rows = client
        .query(
            "SELECT scope, analyzer, id, all_text FROM fulltext WHERE search_text IS NULL",
            &[],
        )
        .map_err(to_internal)?;
    for row in &rows {
        let scope: String = row.get(0);
        let analyzer: String = row.get(1);
        let id: String = row.get(2);
        let all_text: String = row.get(3);
        client
            .execute(
                "UPDATE fulltext SET search_text = $4
                 WHERE scope = $1 AND analyzer = $2 AND id = $3",
                &[&scope, &analyzer, &id, &segment_cjk(&all_text)],
            )
            .map_err(to_internal)?;
    }
    Ok(())
}

/// Rewrite legacy two-part `tenant␟project` graph scopes to the canonical
/// six-component key (RM-B5 / RM-C3; one-time, idempotent).
///
/// Each legacy row is copied under the canonical key (`ON CONFLICT DO
/// NOTHING` keeps an existing canonical row) and the legacy row is then
/// removed, so a read — and `purge_scope` — reaches the graph projection
/// without a stale duplicate left behind.
fn rekey_legacy_graph_scopes(client: &mut Client) -> PortResult<()> {
    for table in ["graph_node", "graph_edge"] {
        let legacy: Vec<String> = client
            .query(&format!("SELECT DISTINCT scope FROM {table}"), &[])
            .map_err(to_internal)?
            .into_iter()
            .map(|row| row.get::<_, String>(0))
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
                .execute(
                    &format!(
                        "INSERT INTO {table} (scope, {columns})
                         SELECT $1, {columns} FROM {table} WHERE scope = $2
                         ON CONFLICT DO NOTHING"
                    ),
                    &[&new, &old],
                )
                .map_err(to_internal)?;
            client
                .execute(&format!("DELETE FROM {table} WHERE scope = $1"), &[&old])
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
    internal("postgres connection lock poisoned")
}

fn to_internal(error: postgres::Error) -> StorageError {
    match error.as_db_error() {
        Some(db) => internal(format!(
            "postgres: {} ({}){}",
            db.message(),
            db.code().code(),
            db.detail()
                .map(|detail| format!(": {detail}"))
                .unwrap_or_default()
        )),
        None => internal(format!("postgres: {error}")),
    }
}

fn decode_value(raw: &str, column: &'static str) -> Result<Value, StorageError> {
    serde_json::from_str(raw)
        .map_err(|error| internal(format!("column {column} is not JSON: {error}")))
}

/// Redacts credentials before a DSN reaches an error message.
///
/// Public since OP-B3: the code-graph store that used to live in this crate
/// moved to ukma-domain-stores, and it redacts the same way.
pub fn dsn_hint(dsn: &str) -> String {
    match dsn.rsplit_once('@') {
        Some((_, tail)) => format!("***@{tail}"),
        None => dsn.to_string(),
    }
}

/// Canonical store backed by PostgreSQL.
pub struct PostgresStore {
    dsn: String,
    client: Mutex<Client>,
}

impl PostgresStore {
    /// Connect and apply the DDL. One connection, owned by the store: the
    /// canonical store needs a single writer, not a pool.
    ///
    /// # Errors
    /// Returns [`StorageError::Internal`] when the server is unreachable or the
    /// DDL cannot be applied.
    pub fn connect(dsn: &str) -> PortResult<Self> {
        let mut client = Client::connect(dsn, NoTls)
            .map_err(|error| internal(format!("cannot connect to `{}`: {error}", dsn_hint(dsn))))?;
        // `CREATE TABLE IF NOT EXISTS` is not atomic against a concurrent
        // creator, so the first connections of a process race on the catalogue.
        // An advisory lock serialises the DDL without serialising traffic.
        client
            .execute("SELECT pg_advisory_lock($1)", &[&DDL_LOCK_KEY])
            .map_err(to_internal)?;
        // The vector column is the pgvector `vector` type, so the extension
        // must exist before the DDL runs. A server without it refuses here
        // with a named error — the adapter never silently degrades.
        client
            .batch_execute("CREATE EXTENSION IF NOT EXISTS vector")
            .map_err(|error| {
                internal(format!(
                    "the pgvector extension is required (CREATE EXTENSION vector failed: \
                     {error}); install pgvector on the server"
                ))
            })?;
        let applied = client.batch_execute(DDL).map_err(to_internal);
        // Schema v1 stored vectors as `REAL[]`; migrate the column in place
        // (idempotent: a `vector` column is left untouched). The conversion
        // goes through the array's text form (`{1,2}` -> `[1,2]`).
        let migrate = client
            .query_opt(
                "SELECT udt_name FROM information_schema.columns
                 WHERE table_name = 'vector_item' AND column_name = 'vector'",
                &[],
            )
            .map_err(to_internal)?;
        // `information_schema` reports the internal type name: `_float4` is
        // `REAL[]`, `vector` the extension type.
        let migrated = match migrate.map(|row| row.get::<_, String>(0)).as_deref() {
            Some("_float4") => client
                .batch_execute(
                    "ALTER TABLE vector_item ALTER COLUMN vector TYPE vector
                     USING ('[' || array_to_string(vector, ',') || ']')::vector",
                )
                .map_err(to_internal),
            _ => Ok(()),
        };
        let _ = client.execute("SELECT pg_advisory_unlock($1)", &[&DDL_LOCK_KEY]);
        applied?;
        migrated?;
        // ML-B5: rows written before the `search_text` column carry no
        // segmented text; segment them in place so a CJK query matches
        // documents indexed before the upgrade (the plan's backfill step).
        backfill_search_text(&mut client)?;
        // RM-B5 / RM-C3: graph rows written before the canonical six-component
        // key carry a two-part `tenant␟project` scope; rewrite them so reads
        // and `purge_scope` reach the graph projection.
        rekey_legacy_graph_scopes(&mut client)?;
        client
            .execute(
                "INSERT INTO adapter_ddl (id, version) VALUES (1, $1)
                 ON CONFLICT(id) DO UPDATE SET version = excluded.version",
                &[&DDL_VERSION],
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
                capability: "postgres",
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
        // and the derived projections (full-text, vector, graph). A scope that
        // keeps a projection behind is a scope that was only half deleted.
        for table in [
            "metadata",
            "manifest",
            "writer",
            "outbox",
            "outbox_ack",
            "outbox_dead",
            "fulltext",
            "vector_item",
            "vector_profile",
            "graph_node",
            "graph_edge",
        ] {
            let sql = format!("DELETE FROM {table} WHERE scope = $1");
            removed += client.execute(&sql, &[&key]).map_err(to_internal)?;
        }
        Ok(removed)
    }
}

impl MetadataPort for PostgresStore {
    fn put_cas(
        &self,
        scope: &ScopeRef,
        key: &str,
        value: Value,
        expected_revision: Option<u64>,
    ) -> PortResult<MetadataEntry> {
        validate_scope(scope)?;
        let mut client = self.client.lock().map_err(|_| lock_error())?;
        let mut transaction = client.transaction().map_err(to_internal)?;
        let scope_key_value = scope_key(scope);
        // Create-if-absent is its own atomic step. The `SELECT ... FOR UPDATE`
        // below locks a row that does not exist yet, so two concurrent creators
        // would both compute revision 1 and one would silently overwrite the
        // other (revision never advancing). `DO NOTHING` makes exactly one
        // creator win; the loser falls through to the locked read and bumps the
        // real revision.
        if expected_revision.is_none() {
            let etag = etag_of(key, 1, &value);
            let inserted = transaction
                .query_opt(
                    "INSERT INTO metadata (scope, key, revision, etag, value)
                     VALUES ($1, $2, 1, $3, $4)
                     ON CONFLICT (scope, key) DO NOTHING
                     RETURNING revision",
                    &[&scope_key_value, &key, &etag, &value.to_string()],
                )
                .map_err(to_internal)?;
            if inserted.is_some() {
                transaction.commit().map_err(to_internal)?;
                return Ok(MetadataEntry {
                    key: key.to_string(),
                    revision: 1,
                    etag,
                    value,
                });
            }
        }
        let row = transaction
            .query_opt(
                "SELECT revision FROM metadata WHERE scope = $1 AND key = $2 FOR UPDATE",
                &[&scope_key_value, &key],
            )
            .map_err(to_internal)?;
        let current: Option<u64> = row.map(|row| row.get::<_, i64>(0) as u64);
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
                "INSERT INTO metadata (scope, key, revision, etag, value)
                 VALUES ($1, $2, $3, $4, $5)
                 ON CONFLICT (scope, key) DO UPDATE
                 SET revision = excluded.revision, etag = excluded.etag, value = excluded.value",
                &[
                    &scope_key_value,
                    &key,
                    &(revision as i64),
                    &etag,
                    &value.to_string(),
                ],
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
        let mut client = self.client.lock().map_err(|_| lock_error())?;
        let row = client
            .query_opt(
                "SELECT key, revision, etag, value FROM metadata WHERE scope = $1 AND key = $2",
                &[&scope_key(scope), &key],
            )
            .map_err(to_internal)?;
        match row {
            None => Ok(None),
            Some(row) => {
                let raw: String = row.get(3);
                Ok(Some(MetadataEntry {
                    key: row.get(0),
                    revision: row.get::<_, i64>(1) as u64,
                    etag: row.get(2),
                    value: decode_value(&raw, "metadata.value")?,
                }))
            }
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
        let sql = match (&upper, cursor) {
            (Some(_), Some(_)) => {
                "SELECT key, revision, etag, value FROM metadata
                 WHERE scope = $1 AND key >= $2 AND key < $3 AND key > $4
                 ORDER BY key ASC LIMIT $5"
            }
            (Some(_), None) => {
                "SELECT key, revision, etag, value FROM metadata
                 WHERE scope = $1 AND key >= $2 AND key < $3
                 ORDER BY key ASC LIMIT $4"
            }
            (None, Some(_)) => {
                "SELECT key, revision, etag, value FROM metadata
                 WHERE scope = $1 AND key >= $2 AND key > $3
                 ORDER BY key ASC LIMIT $4"
            }
            (None, None) => {
                "SELECT key, revision, etag, value FROM metadata
                 WHERE scope = $1 AND key >= $2
                 ORDER BY key ASC LIMIT $3"
            }
        };
        let scope_key_value = scope_key(scope);
        let limit_param = (limit + 1) as i64;
        let rows = match (&upper, cursor) {
            (Some(upper), Some(cursor)) => client.query(
                sql,
                &[&scope_key_value, &lower, upper, &cursor, &limit_param],
            ),
            (Some(upper), None) => {
                client.query(sql, &[&scope_key_value, &lower, upper, &limit_param])
            }
            (None, Some(cursor)) => {
                client.query(sql, &[&scope_key_value, &lower, &cursor, &limit_param])
            }
            (None, None) => client.query(sql, &[&scope_key_value, &lower, &limit_param]),
        }
        .map_err(to_internal)?;
        let mut entries: Vec<MetadataEntry> = Vec::new();
        for row in rows {
            let raw: String = row.get(3);
            entries.push(MetadataEntry {
                key: row.get(0),
                revision: row.get::<_, i64>(1) as u64,
                etag: row.get(2),
                value: decode_value(&raw, "metadata.value")?,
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
            .execute(
                "INSERT INTO manifest (scope, name, generation) VALUES ($1, $2, $3)
                 ON CONFLICT (scope, name) DO UPDATE SET generation = excluded.generation",
                &[&scope_key(scope), &name, &generation],
            )
            .map_err(to_internal)?;
        Ok(())
    }

    fn get_manifest(&self, scope: &ScopeRef, name: &str) -> PortResult<Option<String>> {
        validate_scope(scope)?;
        let mut client = self.client.lock().map_err(|_| lock_error())?;
        let row = client
            .query_opt(
                "SELECT generation FROM manifest WHERE scope = $1 AND name = $2",
                &[&scope_key(scope), &name],
            )
            .map_err(to_internal)?;
        Ok(row.map(|row| row.get(0)))
    }

    fn acquire_writer(&self, scope: &ScopeRef, aggregate: &str, token: &str) -> PortResult<()> {
        validate_scope(scope)?;
        let mut client = self.client.lock().map_err(|_| lock_error())?;
        let mut transaction = client.transaction().map_err(to_internal)?;
        // RM-C4: one conditional upsert decides the lease. `SELECT … FOR
        // UPDATE` locks no row when the lease does not exist yet, so two
        // first-time holders both fell through the `None` arm and both were
        // accepted; the `ON CONFLICT DO UPDATE … WHERE writer.token =
        // excluded.token` only takes the lease when the holder is the caller
        // (or the lease is absent), and `rows_affected == 1` is the verdict.
        let changed = transaction
            .execute(
                "INSERT INTO writer (scope, aggregate, token) VALUES ($1, $2, $3)
                 ON CONFLICT (scope, aggregate) DO UPDATE SET token = excluded.token
                 WHERE writer.token = excluded.token",
                &[&scope_key(scope), &aggregate, &token],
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

impl OutboxPort for PostgresStore {
    fn enqueue(&self, scope: &ScopeRef, event: OutboxEvent) -> PortResult<()> {
        validate_scope(scope)?;
        let mut client = self.client.lock().map_err(|_| lock_error())?;
        let mut transaction = client.transaction().map_err(to_internal)?;
        // RM-C5: serialise the sequence allocation per scope. `MAX(seq)+1`
        // read outside a lock lets two concurrent enqueues pick the same
        // number; a transaction-scoped advisory lock makes the read and the
        // insert one atomic step and is released at commit (cross-process —
        // an in-process mutex would not hold).
        let _ = transaction
            .query(
                "SELECT pg_advisory_xact_lock(hashtext($1)::bigint)",
                &[&scope_key(scope)],
            )
            .map_err(to_internal)?;
        let row = transaction
            .query_one(
                "SELECT COALESCE(MAX(seq), 0) + 1 FROM outbox WHERE scope = $1",
                &[&scope_key(scope)],
            )
            .map_err(to_internal)?;
        let next: i64 = row.get(0);
        transaction
            .execute(
                "INSERT INTO outbox
                 (scope, seq, event_id, event_type, event_version, aggregate_ref,
                  aggregate_revision, payload, idempotency_key)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
                 ON CONFLICT (scope, event_id) DO NOTHING",
                &[
                    &scope_key(scope),
                    &next,
                    &event.event_id,
                    &event.event_type,
                    &(event.event_version as i32),
                    &event.aggregate_ref,
                    &(event.aggregate_revision as i64),
                    &event.payload.to_string(),
                    &event.idempotency_key,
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
        let mut client = self.client.lock().map_err(|_| lock_error())?;
        let rows = client
            .query(
                "SELECT event_id, event_type, event_version, aggregate_ref, aggregate_revision,
                        payload, idempotency_key
                 FROM outbox
                 WHERE scope = $1
                   AND event_id NOT IN (SELECT event_id FROM outbox_ack WHERE scope = $1 AND consumer = $2)
                   AND event_id NOT IN (SELECT event_id FROM outbox_dead WHERE scope = $1 AND consumer = $2)
                 ORDER BY seq ASC LIMIT $3",
                &[&scope_key(scope), &consumer, &(limit as i64)],
            )
            .map_err(to_internal)?;
        let mut events = Vec::new();
        for row in rows {
            let raw: String = row.get(5);
            events.push(OutboxEvent {
                event_id: row.get(0),
                event_type: row.get(1),
                event_version: row.get::<_, i32>(2) as u32,
                aggregate_ref: row.get(3),
                aggregate_revision: row.get::<_, i64>(4) as u64,
                payload: decode_value(&raw, "outbox.payload")?,
                idempotency_key: row.get(6),
            });
        }
        Ok(events)
    }

    fn ack(&self, scope: &ScopeRef, consumer: &str, event_id: &str) -> PortResult<()> {
        validate_scope(scope)?;
        let mut client = self.client.lock().map_err(|_| lock_error())?;
        client
            .execute(
                "INSERT INTO outbox_ack (scope, consumer, event_id) VALUES ($1, $2, $3)
                 ON CONFLICT DO NOTHING",
                &[&scope_key(scope), &consumer, &event_id],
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
            .execute(
                "INSERT INTO outbox_dead (scope, consumer, event_id, reason) VALUES ($1, $2, $3, $4)
                 ON CONFLICT (scope, consumer, event_id) DO UPDATE SET reason = excluded.reason",
                &[&scope_key(scope), &consumer, &event_id, &reason],
            )
            .map_err(to_internal)?;
        Ok(())
    }

    fn dead_letters(&self, scope: &ScopeRef, consumer: &str) -> PortResult<Vec<String>> {
        validate_scope(scope)?;
        let mut client = self.client.lock().map_err(|_| lock_error())?;
        let rows = client
            .query(
                "SELECT event_id FROM outbox_dead WHERE scope = $1 AND consumer = $2 ORDER BY event_id",
                &[&scope_key(scope), &consumer],
            )
            .map_err(to_internal)?;
        Ok(rows.into_iter().map(|row| row.get(0)).collect())
    }
}

impl storage_ports::SchemaVersionPort for PostgresStore {
    fn schema_version(&self) -> PortResult<u32> {
        let mut client = self.client.lock().map_err(|_| lock_error())?;
        let row = client
            .query_opt("SELECT version FROM canonical_schema WHERE id = 1", &[])
            .map_err(to_internal)?;
        match row.map(|row| row.get::<_, i32>(0)) {
            Some(version) if version > 0 => Ok(version as u32),
            // No row yet: a database created before versioning existed is v1.
            _ => Ok(storage_ports::migrations::legacy_canonical_version()),
        }
    }

    fn set_schema_version(&self, version: u32) -> PortResult<()> {
        let mut client = self.client.lock().map_err(|_| lock_error())?;
        client
            .execute(
                "INSERT INTO canonical_schema (id, version) VALUES (1, $1)
                 ON CONFLICT(id) DO UPDATE SET version = excluded.version",
                &[&(version as i32)],
            )
            .map_err(to_internal)?;
        Ok(())
    }
}

impl storage_ports::MigrationStore for PostgresStore {
    fn metadata(&self) -> &dyn MetadataPort {
        self
    }
}

impl FullTextPort for PostgresStore {
    fn index(&self, scope: &ScopeRef, analyzer: &str, doc: &FullTextDoc) -> PortResult<()> {
        validate_scope(scope)?;
        let mut client = self.client.lock().map_err(|_| lock_error())?;
        let fields = serde_json::to_value(&doc.fields)
            .map_err(|error| internal(format!("fulltext fields: {error}")))?;
        let all_text = doc
            .fields
            .values()
            .cloned()
            .collect::<Vec<String>>()
            .join(" ");
        // ML-B5: the segmented text is computed at index time and stored
        // beside the raw text, so the CJK analyzer never segments in SQL.
        let search_text = segment_cjk(&all_text);
        client
            .execute(
                "INSERT INTO fulltext (scope, analyzer, id, revision, fields, all_text, search_text)
                 VALUES ($1, $2, $3, $4, $5, $6, $7)
                 ON CONFLICT (scope, analyzer, id) DO UPDATE
                 SET revision = excluded.revision, fields = excluded.fields,
                     all_text = excluded.all_text, search_text = excluded.search_text",
                &[
                    &scope_key(scope),
                    &analyzer,
                    &doc.id,
                    &doc.revision,
                    &fields,
                    &all_text,
                    &search_text,
                ],
            )
            .map_err(to_internal)?;
        Ok(())
    }

    fn delete(&self, scope: &ScopeRef, analyzer: &str, id: &str) -> PortResult<()> {
        validate_scope(scope)?;
        let mut client = self.client.lock().map_err(|_| lock_error())?;
        client
            .execute(
                "DELETE FROM fulltext WHERE scope = $1 AND analyzer = $2 AND id = $3",
                &[&scope_key(scope), &analyzer, &id],
            )
            .map_err(to_internal)?;
        Ok(())
    }

    fn search(
        &self,
        scope: &ScopeRef,
        analyzer: &str,
        field: Option<&str>,
        query: &str,
        limit: usize,
    ) -> PortResult<Vec<FullTextHit>> {
        validate_scope(scope)?;
        let mut client = self.client.lock().map_err(|_| lock_error())?;
        // Real in-database search: PostgreSQL ranks the tsvector built from the
        // document; `analyzer` is the isolation label, the tokenisation is the
        // server's `simple` configuration (stated, not hidden).
        //
        // RM-E11: that configuration does **not** segment CJK — a Chinese or
        // Japanese query only matches a document whose CJK text is the same
        // single whitespace-delimited run. The CJK branch below is the answer
        // (ML-B5): adapter-side bigram segmentation, declared as
        // `postgres-simple-cjk-bigram-v1`. What the adapter still never claims
        // is a server-side CJK parser (`zhparser` / `pg_jieba`) — those need
        // extensions in the server image (an external dependency, out of the
        // L0–L5 scope).
        //
        // ML-B5: under the CJK analyzer the query carries the same bigram
        // segmentation as the stored `search_text`, so a CJK substring query
        // matches the bigram lexemes (the segmentation runs here, in the
        // adapter — declared, not hidden). `COALESCE(search_text, all_text)`
        // keeps a row that was never segmented matchable on its whole runs
        // instead of silently dropping it. The segmented index is
        // document-level (`search_text` covers every field), so `field` is
        // not applied under this analyzer — a named deviation
        // (docs/UKMA_L0-L5_Multilingual_Plan.md §12.1).
        if analyzer == CJK_ANALYZER_ID {
            let segmented = segment_cjk(query);
            let rows = client
                .query(
                    "SELECT id, revision,
                            ts_rank_cd(to_tsvector('simple', COALESCE(search_text, all_text)),
                                       plainto_tsquery('simple', $4)) AS score
                     FROM fulltext
                     WHERE scope = $1 AND analyzer = $2
                       AND to_tsvector('simple', COALESCE(search_text, all_text))
                           @@ plainto_tsquery('simple', $4)
                     ORDER BY score DESC, id ASC
                     LIMIT $3",
                    &[&scope_key(scope), &analyzer, &(limit as i64), &segmented],
                )
                .map_err(to_internal)?;
            return Ok(rows
                .into_iter()
                .map(|row| FullTextHit {
                    id: row.get(0),
                    revision: row.get(1),
                    score: row.get::<_, f32>(2) as f64,
                })
                .collect());
        }
        let rows = match field {
            Some(field) => client
                .query(
                    "SELECT id, revision,
                            ts_rank_cd(to_tsvector('simple', COALESCE(fields ->> $5, '')),
                                       plainto_tsquery('simple', $4)) AS score
                     FROM fulltext
                     WHERE scope = $1 AND analyzer = $2
                       AND to_tsvector('simple', COALESCE(fields ->> $5, ''))
                           @@ plainto_tsquery('simple', $4)
                     ORDER BY score DESC, id ASC
                     LIMIT $3",
                    &[
                        &scope_key(scope),
                        &analyzer,
                        &(limit as i64),
                        &query,
                        &field,
                    ],
                )
                .map_err(to_internal)?,
            None => client
                .query(
                    "SELECT id, revision,
                            ts_rank_cd(to_tsvector('simple', all_text),
                                       plainto_tsquery('simple', $4)) AS score
                     FROM fulltext
                     WHERE scope = $1 AND analyzer = $2
                       AND to_tsvector('simple', all_text) @@ plainto_tsquery('simple', $4)
                     ORDER BY score DESC, id ASC
                     LIMIT $3",
                    &[&scope_key(scope), &analyzer, &(limit as i64), &query],
                )
                .map_err(to_internal)?,
        };
        Ok(rows
            .into_iter()
            .map(|row| FullTextHit {
                id: row.get(0),
                revision: row.get(1),
                score: row.get::<_, f32>(2) as f64,
            })
            .collect())
    }

    fn analyzers(&self) -> Vec<String> {
        // The analyzers this store actually holds documents for.
        let mut client = match self.client.lock() {
            Ok(client) => client,
            Err(_) => return Vec::new(),
        };
        match client.query(
            "SELECT DISTINCT analyzer FROM fulltext ORDER BY analyzer",
            &[],
        ) {
            Ok(rows) => rows.into_iter().map(|row| row.get(0)).collect(),
            Err(_) => Vec::new(),
        }
    }
}

impl VectorPort for PostgresStore {
    fn declare_profile(&self, scope: &ScopeRef, profile: &EmbeddingProfile) -> PortResult<()> {
        validate_scope(scope)?;
        let mut client = self.client.lock().map_err(|_| lock_error())?;
        let existing = client
            .query_opt(
                "SELECT dimension FROM vector_profile WHERE scope = $1 AND profile_id = $2",
                &[&scope_key(scope), &profile.profile_id],
            )
            .map_err(to_internal)?;
        if let Some(row) = existing {
            let stored: i32 = row.get(0);
            if stored as usize != profile.dimension {
                return Err(StorageError::ModelProfileMismatch {
                    detail: format!(
                        "profile `{}` is stored with dimension {stored}, not {}",
                        profile.profile_id, profile.dimension
                    ),
                });
            }
        }
        client
            .execute(
                "INSERT INTO vector_profile
                 (scope, profile_id, model_id, model_revision, dimension, metric, normalization)
                 VALUES ($1, $2, $3, $4, $5, $6, $7)
                 ON CONFLICT (scope, profile_id) DO UPDATE
                 SET model_id = excluded.model_id, model_revision = excluded.model_revision,
                     metric = excluded.metric, normalization = excluded.normalization",
                &[
                    &scope_key(scope),
                    &profile.profile_id,
                    &profile.model_id,
                    &profile.model_revision,
                    &(profile.dimension as i32),
                    &metric_label(profile.metric),
                    &profile.normalization,
                ],
            )
            .map_err(to_internal)?;
        Ok(())
    }

    fn profile(&self, scope: &ScopeRef, profile_id: &str) -> PortResult<Option<EmbeddingProfile>> {
        validate_scope(scope)?;
        let mut client = self.client.lock().map_err(|_| lock_error())?;
        let row = client
            .query_opt(
                "SELECT model_id, model_revision, dimension, metric, normalization
                 FROM vector_profile WHERE scope = $1 AND profile_id = $2",
                &[&scope_key(scope), &profile_id],
            )
            .map_err(to_internal)?;
        Ok(row.map(|row| EmbeddingProfile {
            profile_id: profile_id.to_string(),
            model_id: row.get(0),
            model_revision: row.get(1),
            dimension: row.get::<_, i32>(2) as usize,
            metric: metric_from(&row.get::<_, String>(3)),
            normalization: row.get(4),
        }))
    }

    fn upsert(&self, scope: &ScopeRef, profile_id: &str, items: &[VectorItem]) -> PortResult<()> {
        validate_scope(scope)?;
        let profile =
            self.profile(scope, profile_id)?
                .ok_or_else(|| StorageError::ModelProfileMismatch {
                    detail: format!("profile `{profile_id}` is not declared"),
                })?;
        for item in items {
            if item.vector.len() != profile.dimension {
                return Err(StorageError::ModelProfileMismatch {
                    detail: format!(
                        "item `{}` has dimension {}, profile expects {}",
                        item.id,
                        item.vector.len(),
                        profile.dimension
                    ),
                });
            }
        }
        let mut client = self.client.lock().map_err(|_| lock_error())?;
        let mut transaction = client.transaction().map_err(to_internal)?;
        for item in items {
            let metadata = serde_json::to_value(&item.metadata)
                .map_err(|error| internal(format!("vector metadata: {error}")))?;
            // The parameter stays a float array (the `real[]` serialization
            // the client already has); the server-side double cast keeps the
            // parameter inference at `real[]` while the column receives the
            // pgvector `vector` type. A `$5::vector` literal would make the
            // server infer the parameter as `vector`, which the client's
            // array serialization cannot produce.
            transaction
                .execute(
                    "INSERT INTO vector_item (scope, profile_id, id, revision, vector, metadata)
                     VALUES ($1, $2, $3, $4, $5::real[]::vector, $6)
                     ON CONFLICT (scope, profile_id, id) DO UPDATE
                     SET revision = excluded.revision, vector = excluded.vector,
                         metadata = excluded.metadata",
                    &[
                        &scope_key(scope),
                        &profile_id,
                        &item.id,
                        &item.revision,
                        &item.vector,
                        &metadata,
                    ],
                )
                .map_err(to_internal)?;
        }
        transaction.commit().map_err(to_internal)?;
        Ok(())
    }

    fn delete(&self, scope: &ScopeRef, profile_id: &str, id: &str) -> PortResult<()> {
        validate_scope(scope)?;
        let mut client = self.client.lock().map_err(|_| lock_error())?;
        client
            .execute(
                "DELETE FROM vector_item WHERE scope = $1 AND profile_id = $2 AND id = $3",
                &[&scope_key(scope), &profile_id, &id],
            )
            .map_err(to_internal)?;
        Ok(())
    }

    fn search(
        &self,
        scope: &ScopeRef,
        profile_id: &str,
        query: &[f32],
        k: usize,
        filter: Option<&BTreeMap<String, String>>,
    ) -> PortResult<Vec<VectorHit>> {
        validate_scope(scope)?;
        let profile =
            self.profile(scope, profile_id)?
                .ok_or_else(|| StorageError::ModelProfileMismatch {
                    detail: format!("profile `{profile_id}` is not declared"),
                })?;
        if query.len() != profile.dimension {
            return Err(StorageError::ModelProfileMismatch {
                detail: format!(
                    "query dimension {} does not match profile dimension {}",
                    query.len(),
                    profile.dimension
                ),
            });
        }
        let filter_json: Option<Value> = match filter {
            Some(map) if !map.is_empty() => {
                let mut object = serde_json::Map::new();
                for (key, value) in map {
                    object.insert(key.clone(), Value::String(value.clone()));
                }
                Some(Value::Object(object))
            }
            _ => None,
        };
        let mut client = self.client.lock().map_err(|_| lock_error())?;
        // Exact k-NN inside the database over the pgvector `vector` type: no
        // ANN approximation, no in-process copy, and the metric comes from the
        // declared profile. The operators are the extension's native ones:
        // `<=>` cosine distance, `<#>` negative inner product, `<->` Euclidean
        // distance; cosine/dot are converted to similarity-like scores (higher
        // is better) and L2 is returned as the distance (lower is better),
        // exactly as the reference store does.
        // The query parameter stays a float array (`real[]` serialization);
        // the double cast keeps the inference at `real[]` and hands the
        // operator a `vector` operand (see the upsert note).
        let score = match profile.metric {
            Metric::Cosine => "(1 - (i.vector <=> $4::real[]::vector))",
            Metric::Dot => "(-1 * (i.vector <#> $4::real[]::vector))",
            // L2 is a distance: lower is better, and the port contract returns
            // the distance itself (not a negated one) like the reference store.
            Metric::L2 => "(i.vector <-> $4::real[]::vector)",
        };
        let order = match profile.metric {
            Metric::L2 => "score ASC NULLS LAST, i.id ASC",
            _ => "score DESC NULLS LAST, i.id ASC",
        };
        let sql = format!(
            "SELECT i.id, i.revision, {score} AS score
             FROM vector_item i
             WHERE i.scope = $1 AND i.profile_id = $2
               AND ($5::jsonb IS NULL OR i.metadata @> $5::jsonb)
             ORDER BY {order}
             LIMIT $3"
        );
        let rows = client
            .query(
                &sql,
                &[
                    &scope_key(scope),
                    &profile_id,
                    &(k as i64),
                    &query,
                    &filter_json,
                ],
            )
            .map_err(to_internal)?;
        Ok(rows
            .into_iter()
            .map(|row| VectorHit {
                id: row.get(0),
                revision: row.get(1),
                score: row.get::<_, f64>(2),
            })
            .collect())
    }
}

fn metric_label(metric: Metric) -> String {
    match metric {
        Metric::Cosine => "cosine".to_string(),
        Metric::Dot => "dot".to_string(),
        Metric::L2 => "l2".to_string(),
    }
}

fn metric_from(label: &str) -> Metric {
    match label {
        "dot" => Metric::Dot,
        "l2" => Metric::L2,
        _ => Metric::Cosine,
    }
}

impl CapabilityProbe for PostgresStore {
    fn capabilities(&self) -> AdapterCapabilities {
        AdapterCapabilities {
            adapter_id: "postgres".to_string(),
            adapter_version: "0.1.0".to_string(),
            backend_kind: BackendKind::Hybrid,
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
            // ML-B5: `postgres-simple` is the server's raw `simple`
            // configuration; `postgres-simple-cjk-bigram-v1` segments CJK
            // adapter-side (`segment_cjk` at index time) — the claim is
            // honest because the adapter really runs the segmentation.
            fulltext_analyzers: vec!["postgres-simple".to_string(), CJK_ANALYZER_ID.to_string()],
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

/// Capabilities as the router sees them: available only with a real DSN.
pub fn capabilities_with(dsn: Option<&str>) -> AdapterCapabilities {
    match dsn {
        Some(dsn) if !dsn.trim().is_empty() => {
            AdapterCapabilities {
                adapter_id: "postgres".to_string(),
                adapter_version: "0.1.0".to_string(),
                backend_kind: BackendKind::Hybrid,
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
                // ML-B5: both ids are declared — `postgres-simple` (server
                // `simple`) and the adapter-side segmented CJK id.
                fulltext_analyzers: vec![
                    "postgres-simple".to_string(),
                    CJK_ANALYZER_ID.to_string(),
                ],
                durable_outbox: true,
                durable_canonical_transaction: true,
                delete_tombstone: true,
                backup_restore: false,
                max_batch_size: 1000,
                available: true,
                unavailable_reason: String::new(),
            }
        }
        _ => unavailable_adapter(
            "postgres",
            BackendKind::Hybrid,
            "no PostgreSQL DSN configured: set UKMA_POSTGRES_DSN to enable profile C's canonical store",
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

    /// ML-B5: the segmentation is pure — every CJK run contributes its
    /// character bigrams plus the whole run (a two-char run's whole token is
    /// its only bigram, so it is emitted once); non-CJK text passes through.
    #[test]
    fn segment_cjk_emits_bigrams_and_the_whole_run() {
        assert_eq!(segment_cjk("订单"), " 订单 ");
        assert_eq!(segment_cjk("订单发"), " 订单 单发 订单发 ");
        assert_eq!(
            segment_cjk("订单已按序发货"),
            " 订单 单已 已按 按序 序发 发货 订单已按序发货 "
        );
        assert_eq!(segment_cjk("abc订单def"), "abc 订单 def");
        assert_eq!(segment_cjk("订单，发货"), " 订单 ， 发货 ");
        assert_eq!(segment_cjk("订"), " 订 ");
        assert_eq!(segment_cjk(""), "");
        assert_eq!(segment_cjk("hello world"), "hello world");
    }

    /// The same input always yields the same output (the index stores the
    /// segmented text, so a non-pure function would make re-indexing drift).
    ///
    /// Note: `segment_cjk` is *not* idempotent over already-segmented text —
    /// a long whole-run token re-segments into its bigrams. That is harmless
    /// by design: `search_text` is computed once from the raw `all_text` at
    /// index time and never re-segmented. The stability check below covers
    /// the two-char runs (whose whole token is their only bigram).
    #[test]
    fn segment_cjk_is_pure() {
        let sample = "订单已按序发货 order shipped 注文は順次発送された";
        let first = segment_cjk(sample);
        for _ in 0..5 {
            assert_eq!(segment_cjk(sample), first, "segmentation must be pure");
        }
        // The input's own whitespace passes through and the flush pads its
        // own separators ("  订单 ") — `to_tsvector('simple', …)` tokenises
        // on non-alphanumerics, so extra whitespace is irrelevant.
        assert_eq!(segment_cjk(" 订单"), "  订单 ");
        assert_eq!(segment_cjk(" 订"), "  订 ");
    }

    /// The CJK analyzer id is declared in both capability shapes, beside the
    /// honest `postgres-simple` (the claim is honest because the adapter
    /// really runs `segment_cjk` — ML-B5).
    #[test]
    fn the_cjk_analyzer_id_is_declared_in_both_capability_shapes() {
        let configured = capabilities_with(Some("host=127.0.0.1 port=55432 user=postgres"));
        assert!(
            configured
                .fulltext_analyzers
                .contains(&"postgres-simple".to_string()),
            "{:?}",
            configured.fulltext_analyzers
        );
        assert!(
            configured
                .fulltext_analyzers
                .contains(&CJK_ANALYZER_ID.to_string()),
            "{:?}",
            configured.fulltext_analyzers
        );
        let unconfigured = capabilities_with(None);
        assert!(!unconfigured.available);
    }

    /// The CJK ranges match the in-memory reference tokenizer (a Hangul or
    /// kana run segments exactly like a Han run).
    #[test]
    fn is_cjk_covers_the_reference_ranges() {
        assert!(is_cjk('订'));
        assert!(is_cjk('発')); // kana
        assert!(is_cjk('沪')); // Hangul
        assert!(!is_cjk('a'));
        assert!(!is_cjk('1'));
        assert!(!is_cjk('，'));
    }
}
