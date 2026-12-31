//! Durable vector store for the SQLite profile.
//!
//! Vectors live in real SQL tables (`vector_profile`, `vector_item`) inside
//! real transactions, so they survive process restarts and are inspectable by
//! any SQLite tool. The search index is an in-process copy loaded from those
//! tables at open; search runs a brute-force scan (honest: no ANN
//! approximation, O(n) per query). Concurrency is the database's: WAL mode
//! plus `busy_timeout` serialize writes across connections, so several
//! processes may hold the file open without losing writes.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use rusqlite::{params, Connection};
use serde_json::Value;
use storage_ports::capabilities::{
    AdapterCapabilities, BackendKind, CapabilityProbe, TransactionScope,
};
use storage_ports::error::{io_error, PortResult, StorageError};
use storage_ports::{validate_scope, EmbeddingProfile, Metric, VectorHit, VectorItem, VectorPort};
use ukma_contracts::ScopeRef;

/// The DDL of the vector tables (idempotent).
const DDL: &str = "
CREATE TABLE IF NOT EXISTS vector_profile (
    scope          TEXT NOT NULL,
    profile_id     TEXT NOT NULL,
    dimension      INTEGER NOT NULL,
    metric         TEXT NOT NULL,
    model_id       TEXT NOT NULL,
    model_revision TEXT NOT NULL,
    normalization  TEXT NOT NULL,
    PRIMARY KEY (scope, profile_id)
);
CREATE TABLE IF NOT EXISTS vector_item (
    scope      TEXT NOT NULL,
    profile_id TEXT NOT NULL,
    id         TEXT NOT NULL,
    revision   TEXT NOT NULL,
    vector     BLOB NOT NULL,
    metadata   TEXT NOT NULL,
    PRIMARY KEY (scope, profile_id, id)
);
";

fn internal(message: impl Into<String>) -> StorageError {
    StorageError::Internal(message.into())
}

fn lock_error() -> StorageError {
    StorageError::Internal("sqlite vector store lock poisoned".to_string())
}

fn to_internal(error: rusqlite::Error) -> StorageError {
    StorageError::Internal(format!("sqlite: {error}"))
}

fn scope_key(scope: &ScopeRef) -> String {
    storage_ports::scope_key(scope)
}

fn metric_to_wire(metric: &Metric) -> &'static str {
    match metric {
        Metric::Cosine => "cosine",
        Metric::Dot => "dot",
        Metric::L2 => "l2",
    }
}

fn metric_from_wire(raw: &str) -> PortResult<Metric> {
    match raw {
        "cosine" => Ok(Metric::Cosine),
        "dot" => Ok(Metric::Dot),
        "l2" => Ok(Metric::L2),
        other => Err(internal(format!("unknown metric wire form `{other}`"))),
    }
}

/// The in-process search index: a hot copy of the durable tables.
#[derive(Default)]
struct Index {
    /// (scope, profile id) -> profile.
    profiles: HashMap<(String, String), EmbeddingProfile>,
    /// (scope, profile id) -> logical id -> item.
    items: HashMap<(String, String), BTreeMap<String, VectorItem>>,
}

/// Durable vector store: `VectorPort` over SQL tables with an in-process
/// brute-force search index.
pub struct SqliteVectorStore {
    path: PathBuf,
    connection: Mutex<Connection>,
    index: Mutex<Index>,
}

impl SqliteVectorStore {
    /// Open (creating if absent) the store and load the index from disk.
    pub fn open(path: impl AsRef<Path>) -> PortResult<Self> {
        let path = path.as_ref().to_path_buf();
        let connection = Connection::open(&path).map_err(|error| {
            io_error(
                &path,
                std::io::Error::other(format!("cannot open sqlite vector store: {error}")),
            )
        })?;
        crate::configure_connection(&connection).map_err(to_internal)?;
        connection.execute_batch(DDL).map_err(to_internal)?;
        let store = Self {
            path,
            connection: Mutex::new(connection),
            index: Mutex::new(Index::default()),
        };
        store.load_index()?;
        Ok(store)
    }

    /// The database file this store reads and writes.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Load the durable tables into the in-process index.
    fn load_index(&self) -> PortResult<()> {
        let connection = self.connection.lock().map_err(|_| lock_error())?;
        let profile_rows: Vec<(String, String, usize, String, String, String, String)> = connection
            .prepare("SELECT scope, profile_id, dimension, metric, model_id, model_revision, normalization FROM vector_profile")
            .map_err(to_internal)?
            .query_map([], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                ))
            })
            .map_err(to_internal)?
            .collect::<std::result::Result<Vec<_>, rusqlite::Error>>()
            .map_err(to_internal)?;
        let mut index = self.index.lock().map_err(|_| lock_error())?;
        for (scope, profile_id, dimension, metric_raw, model_id, model_revision, normalization) in
            profile_rows
        {
            let metric = metric_from_wire(&metric_raw)
                .map_err(|error| internal(format!("stored profile `{profile_id}`: {error}")))?;
            let profile = EmbeddingProfile {
                profile_id,
                model_id,
                model_revision,
                dimension,
                metric,
                normalization,
            };
            let items: Vec<(String, String, Vec<u8>, String)> = connection
                .prepare("SELECT id, revision, vector, metadata FROM vector_item WHERE scope = ?1 AND profile_id = ?2")
                .map_err(to_internal)?
                .query_map(
                    params![scope.clone(), profile.profile_id.clone()],
                    |row| {
                        Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                    },
                )
                .map_err(to_internal)?
                .collect::<std::result::Result<Vec<_>, rusqlite::Error>>()
                .map_err(to_internal)?;
            let profile_key = profile.profile_id.clone();
            let bucket = index
                .items
                .entry((scope.clone(), profile_key.clone()))
                .or_default();
            for (id, revision, vector, metadata) in items {
                let vector = decode_vector(&vector)?;
                let metadata: BTreeMap<String, String> = serde_json::from_str(&metadata)
                    .map_err(|error| internal(format!("stored vector `{id}`: {error}")))?;
                bucket.insert(
                    id.clone(),
                    VectorItem {
                        id,
                        revision,
                        vector,
                        metadata,
                    },
                );
            }
            index.profiles.insert((scope, profile_key), profile);
        }
        Ok(())
    }
}

fn decode_vector(bytes: &[u8]) -> PortResult<Vec<f32>> {
    if !bytes.len().is_multiple_of(4) {
        return Err(internal(format!(
            "stored vector blob has {} bytes, not a multiple of 4",
            bytes.len()
        )));
    }
    Ok((0..bytes.len() / 4)
        .map(|position| {
            let chunk = &bytes[position * 4..position * 4 + 4];
            f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]])
        })
        .collect())
}

fn encode_vector(vector: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(vector.len() * 4);
    for value in vector {
        out.extend_from_slice(&value.to_le_bytes());
    }
    out
}

/// Score of `query` against `item` for the profile metric. Same semantics as
/// the reference in-memory adapter: cosine/dot are similarities (higher is
/// better), L2 is a distance (lower is better).
fn similarity(metric: Metric, query: &[f32], item: &[f32]) -> f64 {
    match metric {
        Metric::Cosine => {
            let mut dot = 0.0f64;
            let mut query_norm = 0.0f64;
            let mut item_norm = 0.0f64;
            for (a, b) in query.iter().zip(item.iter()) {
                dot += f64::from(*a) * f64::from(*b);
                query_norm += f64::from(*a) * f64::from(*a);
                item_norm += f64::from(*b) * f64::from(*b);
            }
            if query_norm == 0.0 || item_norm == 0.0 {
                0.0
            } else {
                dot / (query_norm.sqrt() * item_norm.sqrt())
            }
        }
        Metric::Dot => query
            .iter()
            .zip(item.iter())
            .map(|(a, b)| f64::from(*a) * f64::from(*b))
            .sum(),
        Metric::L2 => {
            let sum: f64 = query
                .iter()
                .zip(item.iter())
                .map(|(a, b)| {
                    let delta = f64::from(*a) - f64::from(*b);
                    delta * delta
                })
                .sum();
            sum.sqrt()
        }
    }
}

impl VectorPort for SqliteVectorStore {
    fn declare_profile(&self, scope: &ScopeRef, profile: &EmbeddingProfile) -> PortResult<()> {
        validate_scope(scope)?;
        if profile.dimension == 0 {
            return Err(StorageError::InvalidArgument {
                field: "dimension",
                reason: "must be >= 1".into(),
            });
        }
        let key = (scope_key(scope), profile.profile_id.clone());
        let index = self.index.lock().map_err(|_| lock_error())?;
        if let Some(existing) = index.profiles.get(&key) {
            if existing.dimension != profile.dimension || existing.metric != profile.metric {
                return Err(StorageError::ModelProfileMismatch {
                    detail: format!(
                        "profile `{}` already declared with dimension {} / {:?}",
                        profile.profile_id, existing.dimension, existing.metric
                    ),
                });
            }
        }
        drop(index);
        let mut connection = self.connection.lock().map_err(|_| lock_error())?;
        let transaction = connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(to_internal)?;
        transaction
            .execute(
                "INSERT INTO vector_profile (scope, profile_id, dimension, metric, model_id, model_revision, normalization)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT(scope, profile_id) DO UPDATE SET
                     model_id = excluded.model_id,
                     model_revision = excluded.model_revision,
                     normalization = excluded.normalization",
                params![
                    scope_key(scope),
                    profile.profile_id,
                    profile.dimension as i64,
                    metric_to_wire(&profile.metric),
                    profile.model_id,
                    profile.model_revision,
                    profile.normalization
                ],
            )
            .map_err(to_internal)?;
        transaction.commit().map_err(to_internal)?;
        let mut index = self.index.lock().map_err(|_| lock_error())?;
        index.profiles.insert(key, profile.clone());
        Ok(())
    }

    fn profile(&self, scope: &ScopeRef, profile_id: &str) -> PortResult<Option<EmbeddingProfile>> {
        validate_scope(scope)?;
        let index = self.index.lock().map_err(|_| lock_error())?;
        Ok(index
            .profiles
            .get(&(scope_key(scope), profile_id.to_string()))
            .cloned())
    }

    fn upsert(&self, scope: &ScopeRef, profile_id: &str, items: &[VectorItem]) -> PortResult<()> {
        validate_scope(scope)?;
        let profile =
            self.profile(scope, profile_id)?
                .ok_or_else(|| StorageError::ModelProfileMismatch {
                    detail: format!("profile `{profile_id}` is not declared in scope"),
                })?;
        for item in items {
            if item.vector.len() != profile.dimension {
                return Err(StorageError::ModelProfileMismatch {
                    detail: format!(
                        "item `{}` has dimension {} but profile `{}` requires {}",
                        item.id,
                        item.vector.len(),
                        profile_id,
                        profile.dimension
                    ),
                });
            }
        }
        let mut connection = self.connection.lock().map_err(|_| lock_error())?;
        let transaction = connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(to_internal)?;
        for item in items {
            let metadata: Value = serde_json::to_value(&item.metadata).map_err(|error| {
                internal(format!(
                    "cannot serialize metadata for `{}`: {error}",
                    item.id
                ))
            })?;
            transaction
                .execute(
                    "INSERT INTO vector_item (scope, profile_id, id, revision, vector, metadata)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                     ON CONFLICT(scope, profile_id, id) DO UPDATE SET
                         revision = excluded.revision,
                         vector = excluded.vector,
                         metadata = excluded.metadata",
                    params![
                        scope_key(scope),
                        profile_id,
                        item.id,
                        item.revision,
                        encode_vector(&item.vector),
                        metadata.to_string()
                    ],
                )
                .map_err(to_internal)?;
        }
        transaction.commit().map_err(to_internal)?;
        let mut index = self.index.lock().map_err(|_| lock_error())?;
        let bucket = index
            .items
            .entry((scope_key(scope), profile_id.to_string()))
            .or_default();
        for item in items {
            bucket.insert(item.id.clone(), item.clone());
        }
        Ok(())
    }

    fn delete(&self, scope: &ScopeRef, profile_id: &str, id: &str) -> PortResult<()> {
        validate_scope(scope)?;
        let connection = self.connection.lock().map_err(|_| lock_error())?;
        connection
            .execute(
                "DELETE FROM vector_item WHERE scope = ?1 AND profile_id = ?2 AND id = ?3",
                params![scope_key(scope), profile_id, id],
            )
            .map_err(to_internal)?;
        let mut index = self.index.lock().map_err(|_| lock_error())?;
        if let Some(bucket) = index
            .items
            .get_mut(&(scope_key(scope), profile_id.to_string()))
        {
            bucket.remove(id);
        }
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
        if k == 0 {
            return Err(StorageError::InvalidArgument {
                field: "k",
                reason: "must be >= 1".into(),
            });
        }
        let profile =
            self.profile(scope, profile_id)?
                .ok_or_else(|| StorageError::ModelProfileMismatch {
                    detail: format!("profile `{profile_id}` is not declared in scope"),
                })?;
        if query.len() != profile.dimension {
            return Err(StorageError::ModelProfileMismatch {
                detail: format!(
                    "query dimension {} != profile `{profile_id}` dimension {}",
                    query.len(),
                    profile.dimension
                ),
            });
        }
        let index = self.index.lock().map_err(|_| lock_error())?;
        let bucket = match index.items.get(&(scope_key(scope), profile_id.to_string())) {
            Some(bucket) => bucket,
            None => return Ok(Vec::new()),
        };
        let mut hits: Vec<VectorHit> = bucket
            .values()
            .filter(|item| match filter {
                Some(required) => required
                    .iter()
                    .all(|(key, value)| item.metadata.get(key) == Some(value)),
                None => true,
            })
            .map(|item| VectorHit {
                id: item.id.clone(),
                score: similarity(profile.metric, query, &item.vector),
                revision: item.revision.clone(),
            })
            .collect();
        match profile.metric {
            Metric::L2 => hits.sort_by(|left, right| {
                left.score
                    .partial_cmp(&right.score)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| left.id.cmp(&right.id))
            }),
            _ => hits.sort_by(|left, right| {
                right
                    .score
                    .partial_cmp(&left.score)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| left.id.cmp(&right.id))
            }),
        }
        hits.truncate(k);
        Ok(hits)
    }
}

impl CapabilityProbe for SqliteVectorStore {
    fn capabilities(&self) -> AdapterCapabilities {
        AdapterCapabilities {
            adapter_id: "sqlite-vector".to_string(),
            adapter_version: "0.1.0".to_string(),
            backend_kind: BackendKind::Sql,
            logical_contract_version: "1.2.3".to_string(),
            adapter_schema_version: "1".to_string(),
            supported_ports: vec!["VectorPort".to_string()],
            transaction_scope: TransactionScope::SingleKey,
            atomic_batch: false,
            write_idempotency: false,
            compare_and_swap: false,
            typed_key_equality: false,
            snapshot_reads: false,
            acl_filtering: true,
            stable_cursor: false,
            native_graph_traversal: false,
            vector_filters: true,
            fulltext_analyzers: Vec::new(),
            durable_outbox: false,
            durable_canonical_transaction: false,
            delete_tombstone: false,
            backup_restore: false,
            max_batch_size: 1000,
            available: true,
            unavailable_reason: String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(tag: &str) -> PathBuf {
        let mut path = std::env::temp_dir();
        path.push(format!(
            "ukma-sqlite-vector-{}-{tag}.db",
            std::process::id()
        ));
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

    fn scope(tenant: &str, project: &str) -> ScopeRef {
        ScopeRef {
            tenant_id: tenant.to_string(),
            project_id: project.to_string(),
            repo_id: None,
            workspace_id: None,
            agent_id: None,
            session_id: None,
        }
    }

    fn profile() -> EmbeddingProfile {
        EmbeddingProfile {
            profile_id: "bge-m3".into(),
            model_id: "bge-m3".into(),
            model_revision: "1".into(),
            dimension: 3,
            metric: Metric::Cosine,
            normalization: "l2".into(),
        }
    }

    #[test]
    fn vectors_and_profiles_survive_a_restart() {
        let path = temp_path("persist");
        let scope = scope("tenant-a", "project-1");
        {
            let store = SqliteVectorStore::open(&path).unwrap();
            store.declare_profile(&scope, &profile()).unwrap();
            store
                .upsert(
                    &scope,
                    "bge-m3",
                    &[
                        VectorItem {
                            id: "a".into(),
                            revision: "r1".into(),
                            vector: vec![1.0, 0.0, 0.0],
                            metadata: BTreeMap::from([("topic".into(), "alpha".into())]),
                        },
                        VectorItem {
                            id: "b".into(),
                            revision: "r1".into(),
                            vector: vec![0.0, 1.0, 0.0],
                            metadata: BTreeMap::from([("topic".into(), "beta".into())]),
                        },
                    ],
                )
                .unwrap();
        }
        let store = SqliteVectorStore::open(&path).unwrap();
        assert!(store.profile(&scope, "bge-m3").unwrap().is_some());
        let hits = store
            .search(&scope, "bge-m3", &[1.0, 0.0, 0.0], 5, None)
            .unwrap();
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].id, "a");
        let filtered = store
            .search(
                &scope,
                "bge-m3",
                &[1.0, 0.0, 0.0],
                5,
                Some(&BTreeMap::from([("topic".into(), "beta".into())])),
            )
            .unwrap();
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].id, "b");
        cleanup(&path);
    }

    #[test]
    fn l2_metric_orders_by_distance_and_persists() {
        let path = temp_path("l2");
        let scope = scope("tenant-a", "project-1");
        {
            let store = SqliteVectorStore::open(&path).unwrap();
            let l2 = EmbeddingProfile {
                metric: Metric::L2,
                ..profile()
            };
            store.declare_profile(&scope, &l2).unwrap();
            store
                .upsert(
                    &scope,
                    "bge-m3",
                    &[
                        VectorItem {
                            id: "far".into(),
                            revision: "r1".into(),
                            vector: vec![9.0, 9.0, 9.0],
                            metadata: BTreeMap::new(),
                        },
                        VectorItem {
                            id: "near".into(),
                            revision: "r1".into(),
                            vector: vec![1.1, 0.0, 0.0],
                            metadata: BTreeMap::new(),
                        },
                    ],
                )
                .unwrap();
        }
        let store = SqliteVectorStore::open(&path).unwrap();
        let hits = store
            .search(&scope, "bge-m3", &[1.0, 0.0, 0.0], 5, None)
            .unwrap();
        assert_eq!(hits[0].id, "near", "L2: smaller distance first");
        cleanup(&path);
    }

    #[test]
    fn deletes_persist_across_reopen() {
        let path = temp_path("delete");
        let scope = scope("tenant-a", "project-1");
        {
            let store = SqliteVectorStore::open(&path).unwrap();
            store.declare_profile(&scope, &profile()).unwrap();
            store
                .upsert(
                    &scope,
                    "bge-m3",
                    &[VectorItem {
                        id: "gone".into(),
                        revision: "r1".into(),
                        vector: vec![1.0, 0.0, 0.0],
                        metadata: BTreeMap::new(),
                    }],
                )
                .unwrap();
            store.delete(&scope, "bge-m3", "gone").unwrap();
        }
        let store = SqliteVectorStore::open(&path).unwrap();
        assert!(store
            .search(&scope, "bge-m3", &[1.0, 0.0, 0.0], 5, None)
            .unwrap()
            .is_empty());
        cleanup(&path);
    }

    #[test]
    fn redeclaring_with_a_different_shape_is_a_mismatch() {
        let path = temp_path("mismatch");
        let scope = scope("tenant-a", "project-1");
        let store = SqliteVectorStore::open(&path).unwrap();
        store.declare_profile(&scope, &profile()).unwrap();
        let conflicting = EmbeddingProfile {
            dimension: 4,
            ..profile()
        };
        match store.declare_profile(&scope, &conflicting) {
            Err(StorageError::ModelProfileMismatch { .. }) => {}
            other => panic!("expected a profile mismatch, got {other:?}"),
        }
        // Same shape re-declares idempotently.
        store.declare_profile(&scope, &profile()).unwrap();
        cleanup(&path);
    }

    #[test]
    fn negative_paths_refuse_instead_of_degrading() {
        let path = temp_path("negative");
        let sc = scope("tenant-a", "project-1");
        let store = SqliteVectorStore::open(&path).unwrap();
        // k = 0 is an invalid argument.
        assert!(matches!(
            store.search(&sc, "bge-m3", &[1.0], 0, None),
            Err(StorageError::ModelProfileMismatch { .. })
                | Err(StorageError::InvalidArgument { .. })
        ));
        store.declare_profile(&sc, &profile()).unwrap();
        // Upsert into an undeclared profile is a mismatch.
        let other = scope("tenant-a", "project-2");
        assert!(matches!(
            store.upsert(
                &other,
                "bge-m3",
                &[VectorItem {
                    id: "x".into(),
                    revision: "r".into(),
                    vector: vec![1.0, 0.0, 0.0],
                    metadata: BTreeMap::new()
                }]
            ),
            Err(StorageError::ModelProfileMismatch { .. })
        ));
        // A dimension mismatch on upsert is a mismatch.
        assert!(matches!(
            store.upsert(
                &sc,
                "bge-m3",
                &[VectorItem {
                    id: "x".into(),
                    revision: "r".into(),
                    vector: vec![1.0],
                    metadata: BTreeMap::new()
                }]
            ),
            Err(StorageError::ModelProfileMismatch { .. })
        ));
        // A query of the wrong dimension is a mismatch.
        assert!(matches!(
            store.search(&sc, "bge-m3", &[1.0], 5, None),
            Err(StorageError::ModelProfileMismatch { .. })
        ));
        // Zero dimension is an invalid argument.
        let zero = EmbeddingProfile {
            dimension: 0,
            ..profile()
        };
        assert!(matches!(
            store.declare_profile(&sc, &zero),
            Err(StorageError::InvalidArgument { .. })
        ));
        cleanup(&path);
    }

    #[test]
    fn scopes_are_isolated_and_never_leak() {
        let path = temp_path("scope");
        let own = scope("tenant-a", "project-1");
        let foreign = scope("tenant-z", "project-1");
        let store = SqliteVectorStore::open(&path).unwrap();
        store.declare_profile(&own, &profile()).unwrap();
        store
            .upsert(
                &own,
                "bge-m3",
                &[VectorItem {
                    id: "a".into(),
                    revision: "r1".into(),
                    vector: vec![1.0, 0.0, 0.0],
                    metadata: BTreeMap::new(),
                }],
            )
            .unwrap();
        assert!(store.profile(&foreign, "bge-m3").unwrap().is_none());
        // Searching a profile the foreign scope never declared is a
        // mismatch (same contract as the reference port) — never a leak
        // of `own`'s data.
        assert!(matches!(
            store.search(&foreign, "bge-m3", &[1.0, 0.0, 0.0], 5, None),
            Err(StorageError::ModelProfileMismatch { .. })
        ));
        // A foreign scope that names the profile but has no items
        // returns no hits, never `own`'s data.
        store.declare_profile(&foreign, &profile()).unwrap();
        let hits = store
            .search(&foreign, "bge-m3", &[1.0, 0.0, 0.0], 5, None)
            .unwrap();
        assert!(hits.is_empty());
        cleanup(&path);
    }

    #[test]
    fn empty_scopes_are_refused() {
        let path = temp_path("empty-scope");
        let store = SqliteVectorStore::open(&path).unwrap();
        let empty = scope("", "project-1");
        assert!(store.declare_profile(&empty, &profile()).is_err());
        cleanup(&path);
    }
}
