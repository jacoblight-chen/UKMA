//! Durable graph store for the SQLite profile.
//!
//! Nodes and edges live in real SQL tables (`graph_node`, `graph_edge`)
//! inside real transactions, so the graph survives process restarts and is
//! inspectable by any SQLite tool. The adjacency state (`StoreInner`) is an
//! in-process copy kept in lockstep with the tables; every mutation writes
//! the table first and then the hot state, so a crash mid-write cannot leave
//! the index ahead of the database. Concurrency is the database's: WAL mode
//! plus `busy_timeout` serialize writes across connections, so several
//! processes may hold the file open without losing writes.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use graph_engine::error::{GraphError, Result};
use graph_engine::ids::CanonicalId;
use graph_engine::state::{Snapshot, StoreInner, SNAPSHOT_FORMAT_V1};
use graph_engine::store::{GraphStore, ScopeKey, StoreCapabilities};
use graph_engine::types::{GraphEdge, GraphNode};
use rusqlite::{params, Connection};

/// The DDL of the graph tables (idempotent).
const DDL: &str = "
CREATE TABLE IF NOT EXISTS graph_node (
    scope   TEXT NOT NULL,
    id      TEXT NOT NULL,
    payload TEXT NOT NULL,
    PRIMARY KEY (scope, id)
);
CREATE TABLE IF NOT EXISTS graph_edge (
    scope   TEXT NOT NULL,
    id      TEXT NOT NULL,
    payload TEXT NOT NULL,
    PRIMARY KEY (scope, id)
);
";

fn internal(message: impl Into<String>) -> GraphError {
    GraphError::Internal(message.into())
}

fn lock_error() -> GraphError {
    GraphError::Internal("sqlite graph store lock poisoned".to_string())
}

fn to_internal(error: rusqlite::Error) -> GraphError {
    GraphError::Internal(format!("sqlite: {error}"))
}

/// RM-B5: the ONE canonical scope key (the six-component
/// `storage_ports::scope_key` with the four optional dimensions empty), so a
/// graph row and a canonical row of the same tenant/project share one key
/// shape and a scope purge reaches the graph projections too.
fn scope_column(scope: &ScopeKey) -> String {
    storage_ports::tenant_project_scope_key(&scope.tenant_id, &scope.project_id)
}

/// Rewrite the legacy two-component `tenant␟project` scope of graph rows to
/// the canonical six-component key (one-time, idempotent).
///
/// A row whose canonical target already exists is left alone (`OR IGNORE`),
/// the same discipline as the main store's legacy rekey: merging two rows
/// would have to pick a winner, and dropping data silently is worse.
fn rekey_legacy_graph_scopes(
    connection: &Connection,
) -> std::result::Result<usize, rusqlite::Error> {
    let mut migrated = 0;
    for table in ["graph_node", "graph_edge"] {
        let legacy: Vec<String> = {
            let mut statement =
                connection.prepare(&format!("SELECT DISTINCT scope FROM {table}"))?;
            let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
            rows.filter_map(std::result::Result::ok)
                .filter(|scope| storage_ports::rekey_legacy_tenant_project_key(scope).is_some())
                .collect()
        };
        for old in legacy {
            let Some(new) = storage_ports::rekey_legacy_tenant_project_key(&old) else {
                continue;
            };
            migrated += connection.execute(
                &format!("UPDATE OR IGNORE {table} SET scope = ?1 WHERE scope = ?2"),
                params![new, old],
            )?;
        }
    }
    Ok(migrated)
}

fn validate_scope(scope: &ScopeKey) -> Result<()> {
    if scope.tenant_id.trim().is_empty() || scope.project_id.trim().is_empty() {
        return Err(GraphError::InvalidArgument {
            field: "scope",
            reason: "tenant_id and project_id must be non-empty".into(),
        });
    }
    Ok(())
}

/// Durable graph store: `graph_engine::GraphStore` over SQL tables with an
/// in-process adjacency index.
pub struct SqliteGraphStore {
    path: PathBuf,
    connection: Mutex<Connection>,
    inner: Mutex<StoreInner>,
}

impl SqliteGraphStore {
    /// Open (creating if absent) the store and load the graph from disk.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        let connection = match Connection::open(&path) {
            Ok(connection) => connection,
            Err(error) => {
                return Err(GraphError::Internal(format!(
                    "cannot open sqlite graph store {}: {error}",
                    path.display()
                )));
            }
        };
        crate::configure_connection(&connection).map_err(to_internal)?;
        connection.execute_batch(DDL).map_err(to_internal)?;
        rekey_legacy_graph_scopes(&connection).map_err(to_internal)?;
        let store = Self {
            path,
            connection: Mutex::new(connection),
            inner: Mutex::new(StoreInner::default()),
        };
        store.load_graph()?;
        Ok(store)
    }

    /// The database file this store reads and writes.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Load the durable tables into the in-process index.
    fn load_graph(&self) -> Result<()> {
        let connection = self.connection.lock().map_err(|_| lock_error())?;
        let nodes: Vec<(String, String)> = connection
            .prepare("SELECT scope, payload FROM graph_node")
            .map_err(to_internal)?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .map_err(to_internal)?
            .collect::<std::result::Result<Vec<_>, rusqlite::Error>>()
            .map_err(to_internal)?;
        let edges: Vec<(String, String)> = connection
            .prepare("SELECT scope, payload FROM graph_edge")
            .map_err(to_internal)?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .map_err(to_internal)?
            .collect::<std::result::Result<Vec<_>, rusqlite::Error>>()
            .map_err(to_internal)?;
        drop(connection);

        let mut snapshot = Snapshot::default();
        for (scope, payload) in nodes {
            let node: GraphNode = serde_json::from_str(&payload)
                .map_err(|error| internal(format!("stored graph node is not JSON: {error}")))?;
            let key = unpack_scope(&scope)?;
            snapshot.nodes.push((key, node));
        }
        for (scope, payload) in edges {
            let edge: GraphEdge = serde_json::from_str(&payload)
                .map_err(|error| internal(format!("stored graph edge is not JSON: {error}")))?;
            let key = unpack_scope(&scope)?;
            snapshot.edges.push((key, edge));
        }
        snapshot.format = SNAPSHOT_FORMAT_V1;
        self.inner.lock().map_err(|_| lock_error())?.load(&snapshot);
        Ok(())
    }

    /// Number of nodes in scope (test helper).
    pub fn node_count(&self, scope: &ScopeKey) -> usize {
        self.inner
            .lock()
            .expect("store lock poisoned")
            .node_count(scope)
    }

    /// Number of edges in scope (test helper).
    pub fn edge_count(&self, scope: &ScopeKey) -> usize {
        self.inner
            .lock()
            .expect("store lock poisoned")
            .edge_count(scope)
    }
}

fn unpack_scope(raw: &str) -> Result<ScopeKey> {
    // RM-B5: the canonical key is six components (only tenant/project are
    // populated for a graph scope); a legacy two-part row is still readable
    // so a snapshot written before the migration does not become invisible.
    if let Some(scope) = storage_ports::scope_from_key(raw) {
        return Ok(ScopeKey {
            tenant_id: scope.tenant_id,
            project_id: scope.project_id,
        });
    }
    let parts: Vec<&str> = raw.split('\u{1f}').collect();
    if parts.len() != 2 {
        return Err(internal(format!(
            "stored graph scope `{raw}` does not carry tenant/project"
        )));
    }
    Ok(ScopeKey {
        tenant_id: parts[0].to_string(),
        project_id: parts[1].to_string(),
    })
}

impl GraphStore for SqliteGraphStore {
    fn capabilities(&self) -> StoreCapabilities {
        StoreCapabilities {
            persistent: true,
            atomic_batches: true,
        }
    }

    fn put_node(&self, scope: &ScopeKey, node: &GraphNode) -> Result<()> {
        validate_scope(scope)?;
        let payload = serde_json::to_string(node)
            .map_err(|error| internal(format!("cannot serialize node: {error}")))?;
        let mut connection = self.connection.lock().map_err(|_| lock_error())?;
        let transaction = connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(to_internal)?;
        transaction
            .execute(
                "INSERT INTO graph_node (scope, id, payload) VALUES (?1, ?2, ?3)
                 ON CONFLICT(scope, id) DO UPDATE SET payload = excluded.payload",
                params![scope_column(scope), node.id.as_str(), payload],
            )
            .map_err(to_internal)?;
        transaction.commit().map_err(to_internal)?;
        drop(connection);
        self.inner
            .lock()
            .map_err(|_| lock_error())?
            .put_node(scope, node);
        Ok(())
    }

    fn get_node(&self, scope: &ScopeKey, id: &CanonicalId) -> Result<Option<GraphNode>> {
        validate_scope(scope)?;
        Ok(self
            .inner
            .lock()
            .map_err(|_| lock_error())?
            .get_node(scope, id))
    }

    fn delete_node(&self, scope: &ScopeKey, id: &CanonicalId) -> Result<()> {
        validate_scope(scope)?;
        // The cascaded edge set is read from the hot state (in lockstep with
        // the tables), persisted first, then applied to the hot state.
        // `StoreInner`'s methods return plain values (the trait impls are
        // what wrap them in `Result`).
        let incident: Vec<CanonicalId> = {
            let inner = self.inner.lock().map_err(|_| lock_error())?;
            let outgoing = inner.outgoing_edge_ids(scope, id);
            let incoming = inner.incoming_edge_ids(scope, id);
            let mut union: Vec<CanonicalId> = outgoing;
            for edge in incoming {
                if !union.contains(&edge) {
                    union.push(edge);
                }
            }
            union
        };
        let mut connection = self.connection.lock().map_err(|_| lock_error())?;
        let transaction = connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(to_internal)?;
        transaction
            .execute(
                "DELETE FROM graph_node WHERE scope = ?1 AND id = ?2",
                params![scope_column(scope), id.as_str()],
            )
            .map_err(to_internal)?;
        for edge in &incident {
            transaction
                .execute(
                    "DELETE FROM graph_edge WHERE scope = ?1 AND id = ?2",
                    params![scope_column(scope), edge.as_str()],
                )
                .map_err(to_internal)?;
        }
        transaction.commit().map_err(to_internal)?;
        drop(connection);
        self.inner
            .lock()
            .map_err(|_| lock_error())?
            .delete_node(scope, id);
        Ok(())
    }

    fn node_ids(&self, scope: &ScopeKey) -> Result<Vec<CanonicalId>> {
        validate_scope(scope)?;
        Ok(self.inner.lock().map_err(|_| lock_error())?.node_ids(scope))
    }

    fn put_edge(&self, scope: &ScopeKey, edge: &GraphEdge) -> Result<()> {
        validate_scope(scope)?;
        let payload = serde_json::to_string(edge)
            .map_err(|error| internal(format!("cannot serialize edge: {error}")))?;
        let mut connection = self.connection.lock().map_err(|_| lock_error())?;
        let transaction = connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(to_internal)?;
        transaction
            .execute(
                "INSERT INTO graph_edge (scope, id, payload) VALUES (?1, ?2, ?3)
                 ON CONFLICT(scope, id) DO UPDATE SET payload = excluded.payload",
                params![scope_column(scope), edge.id.as_str(), payload],
            )
            .map_err(to_internal)?;
        transaction.commit().map_err(to_internal)?;
        drop(connection);
        self.inner
            .lock()
            .map_err(|_| lock_error())?
            .put_edge(scope, edge);
        Ok(())
    }

    fn get_edge(&self, scope: &ScopeKey, id: &CanonicalId) -> Result<Option<GraphEdge>> {
        validate_scope(scope)?;
        Ok(self
            .inner
            .lock()
            .map_err(|_| lock_error())?
            .get_edge(scope, id))
    }

    fn delete_edge(&self, scope: &ScopeKey, id: &CanonicalId) -> Result<()> {
        validate_scope(scope)?;
        let connection = self.connection.lock().map_err(|_| lock_error())?;
        connection
            .execute(
                "DELETE FROM graph_edge WHERE scope = ?1 AND id = ?2",
                params![scope_column(scope), id.as_str()],
            )
            .map_err(to_internal)?;
        drop(connection);
        self.inner
            .lock()
            .map_err(|_| lock_error())?
            .delete_edge(scope, id);
        Ok(())
    }

    fn edge_ids(&self, scope: &ScopeKey) -> Result<Vec<CanonicalId>> {
        validate_scope(scope)?;
        Ok(self.inner.lock().map_err(|_| lock_error())?.edge_ids(scope))
    }

    fn outgoing_edge_ids(&self, scope: &ScopeKey, node: &CanonicalId) -> Result<Vec<CanonicalId>> {
        validate_scope(scope)?;
        Ok(self
            .inner
            .lock()
            .map_err(|_| lock_error())?
            .outgoing_edge_ids(scope, node))
    }

    fn incoming_edge_ids(&self, scope: &ScopeKey, node: &CanonicalId) -> Result<Vec<CanonicalId>> {
        validate_scope(scope)?;
        Ok(self
            .inner
            .lock()
            .map_err(|_| lock_error())?
            .incoming_edge_ids(scope, node))
    }

    /// Every write is a committed SQL transaction, so the durable state is
    /// already on disk; the flush is an acknowledged no-op (a persistent
    /// store never refuses, unlike the in-memory store).
    fn flush(&self) -> Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use graph_engine::ids::{IdGenerator, IdKind};
    use graph_engine::types::{EdgeType, NodeType, PropertyMap};

    fn temp_path(tag: &str) -> PathBuf {
        let mut path = std::env::temp_dir();
        path.push(format!("ukma-sqlite-graph-{}-{tag}.db", std::process::id()));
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

    fn scope(tenant: &str, project: &str) -> ScopeKey {
        ScopeKey::new(tenant, project)
    }

    fn id_generator() -> graph_engine::ids::DeterministicIdGenerator {
        graph_engine::ids::DeterministicIdGenerator::default()
    }

    #[test]
    fn graph_survives_a_restart() {
        let path = temp_path("persist");
        let scope = scope("tenant-a", "project-1");
        {
            let store = SqliteGraphStore::open(&path).unwrap();
            let mut ids = id_generator();
            let file = GraphNode::new(
                ids.next(IdKind::Node),
                NodeType::CodeFile,
                PropertyMap::new().with("name", "engine.rs"),
            );
            let function = GraphNode::new(
                ids.next(IdKind::Node),
                NodeType::Function,
                PropertyMap::new().with("name", "search"),
            );
            store.put_node(&scope, &file).unwrap();
            store.put_node(&scope, &function).unwrap();
            let edge = GraphEdge::new(
                ids.next(IdKind::Edge),
                file.id.clone(),
                function.id.clone(),
                EdgeType::Contains,
                PropertyMap::new(),
            );
            store.put_edge(&scope, &edge).unwrap();
            assert_eq!(store.node_count(&scope), 2);
            assert_eq!(store.edge_count(&scope), 1);
        }
        let store = SqliteGraphStore::open(&path).unwrap();
        assert_eq!(store.node_count(&scope), 2, "nodes must survive a restart");
        assert_eq!(store.edge_count(&scope), 1, "edges must survive a restart");
        let nodes = store.node_ids(&scope).unwrap();
        assert_eq!(nodes.len(), 2);
        cleanup(&path);
    }

    #[test]
    fn node_deletion_cascades_to_edges_and_persists() {
        let path = temp_path("cascade");
        let scope = scope("tenant-a", "project-1");
        {
            let store = SqliteGraphStore::open(&path).unwrap();
            let mut ids = id_generator();
            let file = GraphNode::new(
                ids.next(IdKind::Node),
                NodeType::CodeFile,
                PropertyMap::new().with("name", "engine.rs"),
            );
            let function = GraphNode::new(
                ids.next(IdKind::Node),
                NodeType::Function,
                PropertyMap::new().with("name", "search"),
            );
            store.put_node(&scope, &file).unwrap();
            store.put_node(&scope, &function).unwrap();
            store
                .put_edge(
                    &scope,
                    &GraphEdge::new(
                        ids.next(IdKind::Edge),
                        file.id.clone(),
                        function.id.clone(),
                        EdgeType::Contains,
                        PropertyMap::new(),
                    ),
                )
                .unwrap();
            store.delete_node(&scope, &file.id).unwrap();
        }
        let store = SqliteGraphStore::open(&path).unwrap();
        assert_eq!(store.node_count(&scope), 1);
        assert_eq!(
            store.edge_count(&scope),
            0,
            "the incident edge must be cascaded away"
        );
        cleanup(&path);
    }

    #[test]
    fn edge_deletion_persists() {
        let path = temp_path("edge-delete");
        let scope = scope("tenant-a", "project-1");
        {
            let store = SqliteGraphStore::open(&path).unwrap();
            let mut ids = id_generator();
            let a = GraphNode::new(
                ids.next(IdKind::Node),
                NodeType::CodeFile,
                PropertyMap::new(),
            );
            let b = GraphNode::new(
                ids.next(IdKind::Node),
                NodeType::CodeFile,
                PropertyMap::new(),
            );
            let edge = GraphEdge::new(
                ids.next(IdKind::Edge),
                a.id.clone(),
                b.id.clone(),
                EdgeType::Imports,
                PropertyMap::new(),
            );
            store.put_node(&scope, &a).unwrap();
            store.put_node(&scope, &b).unwrap();
            store.put_edge(&scope, &edge).unwrap();
            store.delete_edge(&scope, &edge.id).unwrap();
        }
        let store = SqliteGraphStore::open(&path).unwrap();
        assert_eq!(store.edge_count(&scope), 0);
        cleanup(&path);
    }

    #[test]
    fn scopes_are_isolated_and_never_leak() {
        let path = temp_path("scope");
        let own = scope("tenant-a", "project-1");
        let foreign = scope("tenant-z", "project-1");
        let store = SqliteGraphStore::open(&path).unwrap();
        let mut ids = id_generator();
        let node = GraphNode::new(
            ids.next(IdKind::Node),
            NodeType::CodeFile,
            PropertyMap::new().with("name", "secret.rs"),
        );
        store.put_node(&own, &node).unwrap();
        assert!(store.get_node(&foreign, &node.id).unwrap().is_none());
        assert!(store.node_ids(&foreign).unwrap().is_empty());
        cleanup(&path);
    }

    #[test]
    fn empty_scopes_are_refused() {
        let path = temp_path("empty-scope");
        let store = SqliteGraphStore::open(&path).unwrap();
        let mut ids = id_generator();
        let node = GraphNode::new(
            ids.next(IdKind::Node),
            NodeType::CodeFile,
            PropertyMap::new(),
        );
        assert!(store.put_node(&scope("", "project-1"), &node).is_err());
        assert!(store.get_node(&scope("tenant-a", ""), &node.id).is_err());
        cleanup(&path);
    }

    #[test]
    fn flush_is_acknowledged_on_the_persistent_store() {
        let path = temp_path("flush");
        let store = SqliteGraphStore::open(&path).unwrap();
        assert!(
            store.flush().is_ok(),
            "a persistent store must never refuse a flush"
        );
        let caps = store.capabilities();
        assert!(caps.persistent);
        assert!(caps.atomic_batches);
        cleanup(&path);
    }

    #[test]
    fn adjacency_queries_deterministic_after_restart() {
        let path = temp_path("adjacency");
        let scope = scope("tenant-a", "project-1");
        {
            let store = SqliteGraphStore::open(&path).unwrap();
            let mut ids = id_generator();
            let a = GraphNode::new(
                ids.next(IdKind::Node),
                NodeType::CodeFile,
                PropertyMap::new(),
            );
            let b = GraphNode::new(
                ids.next(IdKind::Node),
                NodeType::CodeFile,
                PropertyMap::new(),
            );
            let c = GraphNode::new(
                ids.next(IdKind::Node),
                NodeType::CodeFile,
                PropertyMap::new(),
            );
            for node in [&a, &b, &c] {
                store.put_node(&scope, node).unwrap();
            }
            let e1 = GraphEdge::new(
                ids.next(IdKind::Edge),
                a.id.clone(),
                b.id.clone(),
                EdgeType::Imports,
                PropertyMap::new(),
            );
            let e2 = GraphEdge::new(
                ids.next(IdKind::Edge),
                c.id.clone(),
                a.id.clone(),
                EdgeType::References,
                PropertyMap::new(),
            );
            store.put_edge(&scope, &e1).unwrap();
            store.put_edge(&scope, &e2).unwrap();
        }
        let store = SqliteGraphStore::open(&path).unwrap();
        let nodes = store.node_ids(&scope).unwrap();
        assert_eq!(nodes.len(), 3);
        // The deterministic generator reproduces the first store's first node
        // id, so the adjacency queries address the persisted `a`.
        let mut ids = id_generator();
        let a = GraphNode::new(
            ids.next(IdKind::Node),
            NodeType::CodeFile,
            PropertyMap::new(),
        );
        let outgoing = store.outgoing_edge_ids(&scope, &a.id).unwrap();
        let incoming = store.incoming_edge_ids(&scope, &a.id).unwrap();
        assert_eq!(outgoing.len(), 1, "a -> b is the only outgoing edge");
        assert_eq!(incoming.len(), 1, "c -> a is the only incoming edge");
        cleanup(&path);
    }
}
