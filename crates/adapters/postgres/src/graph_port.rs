//! `GraphPort` for the PostgreSQL canonical adapter (profile C).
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

use super::PostgresStore;

fn ginternal(message: impl Into<String>) -> GraphError {
    GraphError::Internal(message.into())
}

fn gpostgres(error: postgres::Error) -> GraphError {
    GraphError::Internal(format!("postgres: {error}"))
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

/// One read on the store's connection, errors mapped to the graph error.
fn rows_of(
    store: &PostgresStore,
    sql: &str,
    params: &[&(dyn postgres::types::ToSql + Sync)],
) -> Result<Vec<postgres::Row>> {
    let mut client = store
        .client
        .lock()
        .map_err(|_| ginternal("postgres store lock poisoned"))?;
    client.query(sql, params).map_err(gpostgres)
}

/// One write on the store's connection, errors mapped to the graph error.
fn execute_of(
    store: &PostgresStore,
    sql: &str,
    params: &[&(dyn postgres::types::ToSql + Sync)],
) -> Result<()> {
    let mut client = store
        .client
        .lock()
        .map_err(|_| ginternal("postgres store lock poisoned"))?;
    client.execute(sql, params).map_err(gpostgres)?;
    Ok(())
}

/// Sorted canonical ids from the first column of a query result.
fn sorted_ids(rows: Vec<postgres::Row>) -> Result<Vec<CanonicalId>> {
    let mut ids: Vec<CanonicalId> = Vec::with_capacity(rows.len());
    for row in rows {
        let raw: String = row.get(0);
        ids.push(CanonicalId::parse(&raw)?);
    }
    ids.sort();
    Ok(ids)
}

impl GraphStore for PostgresStore {
    fn capabilities(&self) -> StoreCapabilities {
        StoreCapabilities {
            persistent: true,
            atomic_batches: true,
        }
    }

    fn put_node(&self, scope: &ScopeKey, node: &GraphNode) -> Result<()> {
        validate_scope(scope)?;
        let payload =
            serde_json::to_string(node).map_err(|e| ginternal(format!("node payload: {e}")))?;
        execute_of(
            self,
            "INSERT INTO graph_node (scope, id, payload) VALUES ($1, $2, $3)
             ON CONFLICT (scope, id) DO UPDATE SET payload = excluded.payload",
            &[&graph_scope(scope), &node.id.as_str().to_string(), &payload],
        )
    }

    fn get_node(&self, scope: &ScopeKey, id: &CanonicalId) -> Result<Option<GraphNode>> {
        validate_scope(scope)?;
        let rows = rows_of(
            self,
            "SELECT payload FROM graph_node WHERE scope = $1 AND id = $2",
            &[&graph_scope(scope), &id.as_str().to_string()],
        )?;
        let Some(row) = rows.first() else {
            return Ok(None);
        };
        let raw: String = row.get(0);
        serde_json::from_str(&raw)
            .map_err(|e| ginternal(format!("node payload: {e}")))
            .map(Some)
    }

    fn delete_node(&self, scope: &ScopeKey, id: &CanonicalId) -> Result<()> {
        validate_scope(scope)?;
        // One transaction: the node and every incident edge (either endpoint)
        // go together, so a crash cannot leave an orphaned edge behind.
        let mut client = self
            .client
            .lock()
            .map_err(|_| ginternal("postgres store lock poisoned"))?;
        let mut transaction = client.transaction().map_err(gpostgres)?;
        transaction
            .execute(
                "DELETE FROM graph_node WHERE scope = $1 AND id = $2",
                &[&graph_scope(scope), &id.as_str().to_string()],
            )
            .map_err(gpostgres)?;
        transaction
            .execute(
                "DELETE FROM graph_edge WHERE scope = $1 AND (src = $2 OR dst = $2)",
                &[&graph_scope(scope), &id.as_str().to_string()],
            )
            .map_err(gpostgres)?;
        transaction.commit().map_err(gpostgres)?;
        Ok(())
    }

    fn node_ids(&self, scope: &ScopeKey) -> Result<Vec<CanonicalId>> {
        validate_scope(scope)?;
        let rows = rows_of(
            self,
            "SELECT id FROM graph_node WHERE scope = $1",
            &[&graph_scope(scope)],
        )?;
        sorted_ids(rows)
    }

    fn put_edge(&self, scope: &ScopeKey, edge: &GraphEdge) -> Result<()> {
        validate_scope(scope)?;
        let payload =
            serde_json::to_string(edge).map_err(|e| ginternal(format!("edge payload: {e}")))?;
        execute_of(
            self,
            "INSERT INTO graph_edge (scope, id, src, dst, payload) VALUES ($1, $2, $3, $4, $5)
             ON CONFLICT (scope, id) DO UPDATE SET src = excluded.src, dst = excluded.dst,
               payload = excluded.payload",
            &[
                &graph_scope(scope),
                &edge.id.as_str().to_string(),
                &edge.source_id.as_str().to_string(),
                &edge.target_id.as_str().to_string(),
                &payload,
            ],
        )
    }

    fn get_edge(&self, scope: &ScopeKey, id: &CanonicalId) -> Result<Option<GraphEdge>> {
        validate_scope(scope)?;
        let rows = rows_of(
            self,
            "SELECT payload FROM graph_edge WHERE scope = $1 AND id = $2",
            &[&graph_scope(scope), &id.as_str().to_string()],
        )?;
        let Some(row) = rows.first() else {
            return Ok(None);
        };
        let raw: String = row.get(0);
        serde_json::from_str(&raw)
            .map_err(|e| ginternal(format!("edge payload: {e}")))
            .map(Some)
    }

    fn delete_edge(&self, scope: &ScopeKey, id: &CanonicalId) -> Result<()> {
        validate_scope(scope)?;
        execute_of(
            self,
            "DELETE FROM graph_edge WHERE scope = $1 AND id = $2",
            &[&graph_scope(scope), &id.as_str().to_string()],
        )
    }

    fn edge_ids(&self, scope: &ScopeKey) -> Result<Vec<CanonicalId>> {
        validate_scope(scope)?;
        let rows = rows_of(
            self,
            "SELECT id FROM graph_edge WHERE scope = $1",
            &[&graph_scope(scope)],
        )?;
        sorted_ids(rows)
    }

    fn outgoing_edge_ids(&self, scope: &ScopeKey, node: &CanonicalId) -> Result<Vec<CanonicalId>> {
        validate_scope(scope)?;
        let rows = rows_of(
            self,
            "SELECT id FROM graph_edge WHERE scope = $1 AND src = $2",
            &[&graph_scope(scope), &node.as_str().to_string()],
        )?;
        sorted_ids(rows)
    }

    fn incoming_edge_ids(&self, scope: &ScopeKey, node: &CanonicalId) -> Result<Vec<CanonicalId>> {
        validate_scope(scope)?;
        let rows = rows_of(
            self,
            "SELECT id FROM graph_edge WHERE scope = $1 AND dst = $2",
            &[&graph_scope(scope), &node.as_str().to_string()],
        )?;
        sorted_ids(rows)
    }

    fn flush(&self) -> Result<()> {
        // Every mutation commits inside its transaction; there is no write
        // buffer to flush. A persistent store must never refuse a flush.
        Ok(())
    }
}
