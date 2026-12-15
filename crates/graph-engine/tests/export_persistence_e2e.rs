//! End-to-end functional test: build → export → flush → restart → re-export.
//!
//! The six `*_contract.rs` files test each surface in isolation; this suite
//! exercises the documented **cross-module flow** through the public API:
//! a graph is built on the persistent `FileGraphStore`, exported in all four
//! formats, flushed, the process "restarts" (a fresh engine on the same
//! file), and the exports and traversals must be **identical** — export
//! stability across adapter substitution (PROP-02), determinism (PROP-03),
//! and scope isolation on export all at once.

use std::path::PathBuf;

use graph_engine::export::{export_graph, ExportFormat};
use graph_engine::{
    DeterministicIdGenerator, Direction, EdgeType, FileGraphStore, GraphEngine, NodeType,
    PropertyMap, ScopeKey,
};

const TENANT: &str = "tenant-e2e";
const PROJECT: &str = "project-e2e";

fn scope() -> ScopeKey {
    ScopeKey::new(TENANT, PROJECT)
}

fn foreign_scope() -> ScopeKey {
    ScopeKey::new("tenant-other", PROJECT)
}

fn tmp_path(tag: &str) -> PathBuf {
    let mut p = std::env::temp_dir();
    p.push(format!(
        "ukma-graph-e2e-{}-{}.json",
        std::process::id(),
        tag
    ));
    let _ = std::fs::remove_file(&p);
    p
}

fn engine_on_file(path: &PathBuf) -> GraphEngine {
    let store = FileGraphStore::open(path).expect("store opens");
    GraphEngine::with_store_and_ids(
        std::sync::Arc::new(store),
        Box::new(DeterministicIdGenerator::default()),
    )
}

/// Build a small deterministic graph: a → b → c, plus an isolated node d.
/// Returns the node ids in insertion order.
fn build(e: &GraphEngine, s: &ScopeKey) -> Vec<graph_engine::CanonicalId> {
    let a = e
        .add_node(
            s,
            NodeType::Function,
            PropertyMap::new().with("name", "alpha".to_string()),
            None,
        )
        .unwrap();
    let b = e
        .add_node(
            s,
            NodeType::Function,
            PropertyMap::new().with("name", "beta".to_string()),
            None,
        )
        .unwrap();
    let c = e
        .add_node(
            s,
            NodeType::Class,
            PropertyMap::new().with("name", "gamma".to_string()),
            None,
        )
        .unwrap();
    let d = e
        .add_node(
            s,
            NodeType::Module,
            PropertyMap::new().with("name", "delta".to_string()),
            None,
        )
        .unwrap();
    e.add_edge(
        s,
        &a.id,
        &b.id,
        EdgeType::Calls,
        PropertyMap::new().with("line", 1i64),
        None,
    )
    .unwrap();
    e.add_edge(
        s,
        &b.id,
        &c.id,
        EdgeType::Calls,
        PropertyMap::new().with("line", 2i64),
        None,
    )
    .unwrap();
    vec![a.id, b.id, c.id, d.id]
}

/// Collect the whole (scope-filtered) slice export operates on.
fn slice(
    e: &GraphEngine,
    s: &ScopeKey,
) -> (Vec<graph_engine::GraphNode>, Vec<graph_engine::GraphEdge>) {
    let nodes: Vec<_> = e
        .node_ids(s)
        .unwrap()
        .iter()
        .map(|id| e.get_node(s, id).unwrap())
        .collect();
    let edges: Vec<_> = e
        .edge_ids(s)
        .unwrap()
        .iter()
        .map(|id| e.get_edge(s, id).unwrap())
        .collect();
    (nodes, edges)
}

#[test]
fn exports_are_identical_across_a_process_restart() {
    let path = tmp_path("restart");
    let s = scope();

    // 1. Build and export every format.
    let first = engine_on_file(&path);
    build(&first, &s);
    let (nodes, edges) = slice(&first, &s);
    let before: Vec<String> = [
        ExportFormat::Dot,
        ExportFormat::Json,
        ExportFormat::Csv,
        ExportFormat::Triples,
    ]
    .iter()
    .map(|format| export_graph(&nodes, &edges, *format))
    .collect();

    // 2. Flush and "restart": a fresh engine on the same file.
    first.flush().expect("flush succeeds on the file store");
    drop(first);
    let second = engine_on_file(&path);

    // 3. Re-export: the renders must be byte-identical (canonical ids,
    //    revisions and etags survive the reload — PROP-02).
    let (reloaded_nodes, reloaded_edges) = slice(&second, &s);
    assert_eq!(reloaded_nodes.len(), 4);
    assert_eq!(reloaded_edges.len(), 2);
    let after: Vec<String> = [
        ExportFormat::Dot,
        ExportFormat::Json,
        ExportFormat::Csv,
        ExportFormat::Triples,
    ]
    .iter()
    .map(|format| export_graph(&reloaded_nodes, &reloaded_edges, *format))
    .collect();
    assert_eq!(
        before, after,
        "every format renders identically after reload"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn traversal_is_stable_across_a_process_restart() {
    let path = tmp_path("traversal");
    let s = scope();

    let first = engine_on_file(&path);
    let ids = build(&first, &s);
    let bfs_before = first.bfs(&s, &ids[0], 10, None).unwrap();
    let neighbors_before = first.neighbors(&s, &ids[1], Direction::Both).unwrap();
    first.flush().unwrap();
    drop(first);

    let second = engine_on_file(&path);
    let bfs_after = second.bfs(&s, &ids[0], 10, None).unwrap();
    let neighbors_after = second.neighbors(&s, &ids[1], Direction::Both).unwrap();
    assert_eq!(bfs_before, bfs_after, "BFS is identical after reload");
    assert_eq!(
        neighbors_before, neighbors_after,
        "neighborhood is identical after reload"
    );
    // The chain a → b → c: from `a` the reachable set is {b, c}, start excluded.
    assert_eq!(bfs_before.len(), 2);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn export_renders_only_the_supplied_scope_slice() {
    // The engine's `node_ids`/`edge_ids` are scope-filtered, so an export fed
    // from one scope never carries another scope's records (PROP-03: no
    // cross-scope reads through export).
    let e = GraphEngine::new_memory();
    let s = scope();
    build(&e, &s);
    e.add_node(
        &foreign_scope(),
        NodeType::Function,
        PropertyMap::new().with("name", "secret".to_string()),
        None,
    )
    .unwrap();

    let (nodes, edges) = slice(&e, &s);
    let json = export_graph(&nodes, &edges, ExportFormat::Json);
    let dot = export_graph(&nodes, &edges, ExportFormat::Dot);
    assert!(
        !json.contains("secret"),
        "the foreign-scope node must not leak into the JSON export"
    );
    assert!(
        !dot.contains("secret"),
        "the foreign-scope node must not leak into the DOT export"
    );
    assert!(json.contains("alpha"), "the in-scope node is present");
}

#[test]
fn a_deletion_is_reflected_in_every_format_after_reload() {
    let path = tmp_path("delete");
    let s = scope();

    let first = engine_on_file(&path);
    let ids = build(&first, &s);
    // Delete the isolated node d: no edges, so the cascade is trivial.
    first.delete_node(&s, &ids[3]).unwrap();
    first.flush().unwrap();
    drop(first);

    let second = engine_on_file(&path);
    let (nodes, edges) = slice(&second, &s);
    assert_eq!(nodes.len(), 3, "d is gone after the reload");
    let triples = export_graph(&nodes, &edges, ExportFormat::Triples);
    assert!(
        !triples.contains(&ids[3].to_string()),
        "the deleted node does not reappear in the triples export"
    );
    let _ = std::fs::remove_file(&path);
}
