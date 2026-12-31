//! RM-B5 / RM-C3: the SQLite graph store keys its rows by the ONE canonical
//! scope key (the six-component `storage_ports::scope_key` with the four
//! optional dimensions empty), and rows written under the legacy two-part
//! `tenant␟project` key are rekeyed when the store opens.
//!
//! Without the rekey a pre-upgrade row would answer under a `scope` value
//! nobody reads — the node would silently disappear from every query, and
//! `purge_scope` would report zero rows deleted.

use graph_engine::ids::{CanonicalId, IdKind, Ulid};
use graph_engine::store::ScopeKey;
use graph_engine::types::{GraphNode, NodeType, PropertyMap};
use graph_engine::GraphStore;
use ukma_adapter_sqlite::SqliteGraphStore;

fn node_id(n: u8) -> CanonicalId {
    CanonicalId::from_parts(IdKind::Node, Ulid([n; 16]))
}

fn temp_db() -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("graph-scope.db");
    (dir, path)
}

fn legacy_scope() -> String {
    "tenant-a\u{1f}project-1".to_string()
}

/// Positive: a node written by the store lives under the canonical key, so a
/// per-scope purge keyed by that same key reaches it.
#[test]
fn a_graph_node_is_stored_under_the_canonical_scope_key() {
    let (_dir, path) = temp_db();
    let store = SqliteGraphStore::open(&path).expect("open");
    let scope = ScopeKey::new("tenant-a", "project-1");
    let node = GraphNode::new(node_id(1), NodeType::CodeFile, PropertyMap::new());
    store.put_node(&scope, &node).expect("put node");
    assert_eq!(store.node_ids(&scope).expect("ids"), vec![node_id(1)]);

    let connection = rusqlite::Connection::open(&path).expect("raw connection");
    let stored: String = connection
        .query_row("SELECT scope FROM graph_node", [], |row| row.get(0))
        .expect("one row");
    assert_eq!(
        stored,
        storage_ports::tenant_project_scope_key("tenant-a", "project-1"),
        "the row is keyed by the canonical six-component key"
    );
}

/// Negative: a legacy two-part row is rekeyed on open and answered by the
/// canonical scope, and a reopen does not rekey it a second time.
#[test]
fn a_legacy_two_part_graph_scope_is_rekeyed_on_open() {
    let (_dir, path) = temp_db();
    let legacy = legacy_scope();
    // Write the legacy row the old way, before the store has ever opened.
    {
        let connection = rusqlite::Connection::open(&path).expect("raw connection");
        connection
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS graph_node (
                     scope   TEXT NOT NULL,
                     id      TEXT NOT NULL,
                     payload TEXT NOT NULL,
                     PRIMARY KEY (scope, id)
                 );",
            )
            .expect("legacy DDL");
        let node = GraphNode::new(node_id(2), NodeType::CodeFile, PropertyMap::new());
        connection
            .execute(
                "INSERT INTO graph_node (scope, id, payload) VALUES (?1, ?2, ?3)",
                rusqlite::params![
                    legacy,
                    node.id.as_str(),
                    serde_json::to_string(&node).expect("payload")
                ],
            )
            .expect("legacy insert");
    }

    let scope = ScopeKey::new("tenant-a", "project-1");
    let store = SqliteGraphStore::open(&path).expect("open");
    assert_eq!(
        store.node_ids(&scope).expect("ids"),
        vec![node_id(2)],
        "the legacy row is visible under the canonical scope after the rekey"
    );

    // The row itself now carries the canonical key …
    let canonical = storage_ports::tenant_project_scope_key("tenant-a", "project-1");
    let connection = rusqlite::Connection::open(&path).expect("raw connection");
    let stored: String = connection
        .query_row("SELECT scope FROM graph_node", [], |row| row.get(0))
        .expect("one row");
    assert_eq!(stored, canonical);
    drop(connection);
    drop(store);

    // … and a second open is idempotent (the same single row, same key).
    let reopened = SqliteGraphStore::open(&path).expect("reopen");
    assert_eq!(reopened.node_ids(&scope).expect("ids"), vec![node_id(2)]);
    let connection = rusqlite::Connection::open(&path).expect("raw connection");
    let rows: i64 = connection
        .query_row("SELECT COUNT(*) FROM graph_node", [], |row| row.get(0))
        .expect("count");
    assert_eq!(rows, 1, "the rekey neither duplicates nor drops the row");
}
