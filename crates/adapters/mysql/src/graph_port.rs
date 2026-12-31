//! `GraphPort` for the MySQL canonical adapter (profile C's SQL alternative).
//!
//! Nodes and edges live in real SQL tables (`graph_node`, `graph_edge`) with
//! the endpoint columns (`src`, `dst`) extracted, so the cascading delete and
//! the adjacency queries are plain indexed SQL instead of an in-process copy.
//! The graph contract (graph_engine::GraphStore) is served directly:
//! tenant isolation is a storage invariant (the scope column leads every key
//! and every predicate), foreign-scope reads yield `None`, iteration is
//! deterministic (canonical ids sorted), and `delete_node` cascades to
//! incident edges in one transaction.
//!
//! There is no in-process adjacency state: the database is the single source
//! of truth, so a reconnect sees exactly what was committed (no load step to
//! drift). Payloads are the store's own `serde_json` of the engine types.

use graph_engine::error::{GraphError, Result};
use graph_engine::ids::CanonicalId;
use graph_engine::store::{GraphStore, ScopeKey, StoreCapabilities};
use graph_engine::types::{GraphEdge, GraphNode};
use mysql::prelude::*;

use super::{MySqlValue, MysqlStore};

fn internal(message: impl Into<String>) -> GraphError {
    GraphError::Internal(message.into())
}

fn to_graph(error: super::StorageError) -> GraphError {
    GraphError::Internal(format!("{error}"))
}

/// RM-B5 / RM-C3: the graph rows use the ONE canonical scope key (the
/// six-component `storage_ports::scope_key` with the four optional
/// dimensions empty), so `purge_scope` — which deletes by that key — reaches
/// the graph projections instead of leaving them behind.
fn graph_scope(scope: &ScopeKey) -> String {
    storage_ports::tenant_project_scope_key(&scope.tenant_id, &scope.project_id)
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

fn bytes(value: &str) -> MySqlValue {
    MySqlValue::Bytes(value.as_bytes().to_vec())
}

/// One read on the store's connection, errors mapped to the graph error.
fn rows_of(store: &MysqlStore, sql: &str, params: Vec<MySqlValue>) -> Result<Vec<Vec<MySqlValue>>> {
    let mut client = store
        .client
        .lock()
        .map_err(|_| internal("mysql store lock poisoned"))?;
    super::query_rows(&mut client, sql, params).map_err(to_graph)
}

/// One write (or write batch) through the store's transaction helper, errors
/// mapped to the graph error. The body is `FnMut` because the helper may run
/// it again on a transient lock abort; every statement here is idempotent
/// (upserts and deletes), so a retry re-applies the same intent.
fn write_of(
    store: &MysqlStore,
    body: impl FnMut(&mut mysql::Conn) -> super::PortResult<()>,
) -> Result<()> {
    store.transaction(body).map_err(to_graph)
}

/// Sorted canonical ids from the first column of a query result.
fn sorted_ids(rows: Vec<Vec<MySqlValue>>) -> Result<Vec<CanonicalId>> {
    let mut ids: Vec<CanonicalId> = Vec::with_capacity(rows.len());
    for row in rows {
        let raw = match row.first() {
            Some(value) => super::mysql_text(value).map_err(to_graph)?,
            None => continue,
        };
        ids.push(CanonicalId::parse(&raw)?);
    }
    ids.sort();
    Ok(ids)
}

impl GraphStore for MysqlStore {
    fn capabilities(&self) -> StoreCapabilities {
        StoreCapabilities {
            persistent: true,
            atomic_batches: true,
        }
    }

    fn put_node(&self, scope: &ScopeKey, node: &GraphNode) -> Result<()> {
        validate_scope(scope)?;
        let payload =
            serde_json::to_string(node).map_err(|e| internal(format!("node payload: {e}")))?;
        let scope_key = graph_scope(scope);
        let id = node.id.as_str().to_string();
        write_of(self, move |client| {
            client
                .exec_drop(
                    "INSERT INTO graph_node (scope, id, payload) VALUES (?, ?, ?)
                 ON DUPLICATE KEY UPDATE payload = VALUES(payload)",
                    (scope_key.as_str(), id.as_str(), payload.as_str()),
                )
                .map_err(super::to_internal)?;
            Ok(())
        })
    }

    fn get_node(&self, scope: &ScopeKey, id: &CanonicalId) -> Result<Option<GraphNode>> {
        validate_scope(scope)?;
        let rows = rows_of(
            self,
            "SELECT payload FROM graph_node WHERE scope = ? AND id = ?",
            vec![bytes(&graph_scope(scope)), bytes(id.as_str())],
        )?;
        let Some(row) = rows.first() else {
            return Ok(None);
        };
        let raw = super::mysql_text(
            row.first()
                .ok_or_else(|| internal("graph_node payload column is missing"))?,
        )
        .map_err(to_graph)?;
        serde_json::from_str(&raw)
            .map_err(|e| internal(format!("node payload: {e}")))
            .map(Some)
    }

    fn delete_node(&self, scope: &ScopeKey, id: &CanonicalId) -> Result<()> {
        validate_scope(scope)?;
        let scope_key = graph_scope(scope);
        let id = id.as_str().to_string();
        // One transaction: the node and every incident edge (either endpoint)
        // go together, so a crash cannot leave an orphaned edge behind.
        write_of(self, move |client| {
            client
                .exec_drop(
                    "DELETE FROM graph_node WHERE scope = ? AND id = ?",
                    (scope_key.as_str(), id.as_str()),
                )
                .map_err(super::to_internal)?;
            client
                .exec_drop(
                    "DELETE FROM graph_edge WHERE scope = ? AND (src = ? OR dst = ?)",
                    (scope_key.as_str(), id.as_str(), id.as_str()),
                )
                .map_err(super::to_internal)?;
            Ok(())
        })
    }

    fn node_ids(&self, scope: &ScopeKey) -> Result<Vec<CanonicalId>> {
        validate_scope(scope)?;
        let rows = rows_of(
            self,
            "SELECT id FROM graph_node WHERE scope = ?",
            vec![bytes(&graph_scope(scope))],
        )?;
        sorted_ids(rows)
    }

    fn put_edge(&self, scope: &ScopeKey, edge: &GraphEdge) -> Result<()> {
        validate_scope(scope)?;
        let payload =
            serde_json::to_string(edge).map_err(|e| internal(format!("edge payload: {e}")))?;
        let scope_key = graph_scope(scope);
        let id = edge.id.as_str().to_string();
        let src = edge.source_id.as_str().to_string();
        let dst = edge.target_id.as_str().to_string();
        write_of(self, move |client| {
            client
                .exec_drop(
                    "INSERT INTO graph_edge (scope, id, src, dst, payload)
                 VALUES (?, ?, ?, ?, ?)
                 ON DUPLICATE KEY UPDATE src = VALUES(src), dst = VALUES(dst),
                   payload = VALUES(payload)",
                    (
                        scope_key.as_str(),
                        id.as_str(),
                        src.as_str(),
                        dst.as_str(),
                        payload.as_str(),
                    ),
                )
                .map_err(super::to_internal)?;
            Ok(())
        })
    }

    fn get_edge(&self, scope: &ScopeKey, id: &CanonicalId) -> Result<Option<GraphEdge>> {
        validate_scope(scope)?;
        let rows = rows_of(
            self,
            "SELECT payload FROM graph_edge WHERE scope = ? AND id = ?",
            vec![bytes(&graph_scope(scope)), bytes(id.as_str())],
        )?;
        let Some(row) = rows.first() else {
            return Ok(None);
        };
        let raw = super::mysql_text(
            row.first()
                .ok_or_else(|| internal("graph_edge payload column is missing"))?,
        )
        .map_err(to_graph)?;
        serde_json::from_str(&raw)
            .map_err(|e| internal(format!("edge payload: {e}")))
            .map(Some)
    }

    fn delete_edge(&self, scope: &ScopeKey, id: &CanonicalId) -> Result<()> {
        validate_scope(scope)?;
        let scope_key = graph_scope(scope);
        let id = id.as_str().to_string();
        write_of(self, move |client| {
            client
                .exec_drop(
                    "DELETE FROM graph_edge WHERE scope = ? AND id = ?",
                    (scope_key.as_str(), id.as_str()),
                )
                .map_err(super::to_internal)?;
            Ok(())
        })
    }

    fn edge_ids(&self, scope: &ScopeKey) -> Result<Vec<CanonicalId>> {
        validate_scope(scope)?;
        let rows = rows_of(
            self,
            "SELECT id FROM graph_edge WHERE scope = ?",
            vec![bytes(&graph_scope(scope))],
        )?;
        sorted_ids(rows)
    }

    fn outgoing_edge_ids(&self, scope: &ScopeKey, node: &CanonicalId) -> Result<Vec<CanonicalId>> {
        validate_scope(scope)?;
        let rows = rows_of(
            self,
            "SELECT id FROM graph_edge WHERE scope = ? AND src = ?",
            vec![bytes(&graph_scope(scope)), bytes(node.as_str())],
        )?;
        sorted_ids(rows)
    }

    fn incoming_edge_ids(&self, scope: &ScopeKey, node: &CanonicalId) -> Result<Vec<CanonicalId>> {
        validate_scope(scope)?;
        let rows = rows_of(
            self,
            "SELECT id FROM graph_edge WHERE scope = ? AND dst = ?",
            vec![bytes(&graph_scope(scope)), bytes(node.as_str())],
        )?;
        sorted_ids(rows)
    }

    fn flush(&self) -> Result<()> {
        // Every mutation commits inside its transaction; there is no write
        // buffer to flush. A persistent store must never refuse a flush.
        Ok(())
    }
}
