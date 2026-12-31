//! Cross-connection safety of the SQLite profile (ADR-021 follow-up):
//! WAL + `busy_timeout` + the `writer`-table fencing token.
//!
//! These tests use a *raw* second connection to hold the write lock:
//! the application-level writer fence is a per-`(scope, aggregate)`
//! lease, so a raw connection exercises the engine-level guarantees
//! (queueing writers, concurrent readers) the profile now claims.

use std::collections::BTreeMap;
use std::sync::mpsc;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use graph_engine::ids::{DeterministicIdGenerator, IdGenerator, IdKind};
use graph_engine::store::ScopeKey;
use graph_engine::types::{GraphNode, NodeType, PropertyMap};
use graph_engine::GraphStore;
use storage_ports::error::StorageError;
use storage_ports::{
    EmbeddingProfile, FullTextDoc, FullTextPort, MetadataPort, Metric, VectorItem, VectorPort,
};
use ukma_adapter_sqlite::SqliteStore;
use ukma_contracts::ScopeRef;

fn temp_dir() -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cross.db");
    (dir, path)
}

fn scope(tenant: &str, project: &str) -> ScopeRef {
    ScopeRef {
        tenant_id: tenant.into(),
        project_id: project.into(),
        repo_id: None,
        workspace_id: None,
        agent_id: None,
        session_id: None,
    }
}

/// The scope key the metadata table is partitioned by: the adapter's
/// canonical six-field key (empty optional fields here).
fn scope_key(tenant: &str, project: &str) -> String {
    storage_ports::scope_key(&scope(tenant, project))
}

/// A raw connection that opens a write transaction and holds it.
fn foreign_writer(path: &std::path::Path) -> rusqlite::Connection {
    let foreign = rusqlite::Connection::open(path).unwrap();
    // Generous: these tests hold the lock for < 15s total, so the
    // foreign writer itself must never queue.
    foreign.pragma_update(None, "busy_timeout", 60_000).unwrap();
    foreign.execute_batch("BEGIN IMMEDIATE").unwrap();
    foreign
}

#[test]
fn a_write_held_by_a_foreign_connection_blocks_then_succeeds_after_commit() {
    let (_dir, path) = temp_dir();
    let sc = scope("tenant-a", "project-1");
    let store = SqliteStore::open(&path).unwrap();
    store
        .put_cas(&sc, "mem/block", serde_json::json!(1), None)
        .unwrap();

    let foreign = foreign_writer(&path);

    let store = Arc::new(store);
    let (tx, rx) = mpsc::channel();
    let started = Instant::now();
    let worker_scope = sc.clone();
    let handle = thread::spawn(move || {
        let result = store.put_cas(&worker_scope, "mem/block-2", serde_json::json!(2), None);
        let _ = tx.send(result);
    });

    // While the foreign transaction holds the write lock, the put must
    // not complete: it queues on the `busy_timeout` (5s) instead of
    // failing with `SQLITE_BUSY`.
    thread::sleep(Duration::from_millis(500));
    assert!(
        rx.try_recv().is_err(),
        "put completed while a foreign write transaction was held"
    );

    // Releasing the write lock lets the queued put proceed.
    foreign.execute_batch("COMMIT").unwrap();
    let result = rx
        .recv_timeout(Duration::from_secs(15))
        .expect("put did not complete after the foreign commit");
    result.expect("the queued put succeeds after the writer releases");
    assert!(
        started.elapsed() >= Duration::from_millis(400),
        "the put did not queue on the held write lock"
    );
    handle.join().unwrap();

    // The write was persisted: a fresh store sees the new value.
    let reopened = SqliteStore::open(&path).unwrap();
    let entry = reopened.get(&sc, "mem/block-2").unwrap().expect("entry");
    assert_eq!(entry.revision, 1);
}

#[test]
fn readers_proceed_while_a_write_transaction_is_held() {
    let (_dir, path) = temp_dir();
    let sc = scope("tenant-a", "project-1");
    let gscope = ScopeKey::new("tenant-a", "project-1");
    let store = SqliteStore::open(&path).unwrap();
    store
        .put_cas(&sc, "mem/read", serde_json::json!("v1"), None)
        .unwrap();
    // Seed the dedicated stores (writes, before the lock is held).
    store
        .fulltext_store()
        .index(
            &sc,
            "icu-v1",
            &FullTextDoc {
                id: "d1".into(),
                revision: "r1".into(),
                fields: BTreeMap::from([("content".to_string(), "wal concurrency".to_string())]),
            },
        )
        .unwrap();
    store
        .vector_store()
        .declare_profile(
            &sc,
            &EmbeddingProfile {
                profile_id: "bge-m3".into(),
                model_id: "bge-m3".into(),
                model_revision: "1".into(),
                dimension: 2,
                metric: Metric::Cosine,
                normalization: "l2".into(),
            },
        )
        .unwrap();
    store
        .vector_store()
        .upsert(
            &sc,
            "bge-m3",
            &[VectorItem {
                id: "a".into(),
                revision: "r1".into(),
                vector: vec![1.0, 0.0],
                metadata: BTreeMap::new(),
            }],
        )
        .unwrap();
    let node = GraphNode::new(
        DeterministicIdGenerator::default().next(IdKind::Node),
        NodeType::CodeFile,
        PropertyMap::new().with("name", "engine.rs"),
    );
    store.graph_store().put_node(&gscope, &node).unwrap();

    // The reader is opened *before* the write lock is held: opening a
    // store runs DDL (a write), which must queue behind the lock —
    // this test is about reads, not about opening.
    let reader = SqliteStore::open(&path).unwrap();
    assert!(reader.get(&sc, "mem/read").unwrap().is_some());

    // A foreign connection holds the write lock.
    let foreign = foreign_writer(&path);

    // WAL: an open store — and its dedicated stores — can still READ
    // while the write lock is held.
    assert!(reader.get(&sc, "mem/read").unwrap().is_some());
    let hits = reader
        .fulltext_store()
        .search(&sc, "icu-v1", Some("content"), "wal", 10)
        .unwrap();
    assert_eq!(hits.len(), 1);
    let hits = reader
        .vector_store()
        .search(&sc, "bge-m3", &[1.0, 0.0], 1, None)
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(reader.graph_store().node_ids(&gscope).unwrap().len(), 1);

    // WAL snapshot reads: the uncommitted foreign write is invisible…
    foreign
        .execute(
            "UPDATE metadata SET value = ?2 WHERE scope = ?1 AND key = ?3",
            rusqlite::params![
                scope_key("tenant-a", "project-1"),
                serde_json::json!("v2").to_string(),
                "mem/read"
            ],
        )
        .unwrap();
    let entry = reader.get(&sc, "mem/read").unwrap().expect("entry");
    assert_eq!(
        entry.value,
        serde_json::json!("v1"),
        "an uncommitted foreign write must not be visible to a concurrent reader"
    );

    // …and the committed one is.
    foreign.execute_batch("COMMIT").unwrap();
    let entry = reader.get(&sc, "mem/read").unwrap().expect("entry");
    assert_eq!(entry.value, serde_json::json!("v2"));
}

#[test]
fn the_writer_fence_token_is_a_per_aggregate_lease() {
    let (_dir, path) = temp_dir();
    let sc = scope("tenant-a", "project-1");
    let store = SqliteStore::open(&path).unwrap();
    // A lease is per (scope, aggregate): a different token on the same
    // aggregate is refused…
    store.acquire_writer(&sc, "agg:1", "writer-a").unwrap();
    assert!(matches!(
        store.acquire_writer(&sc, "agg:1", "writer-b"),
        Err(StorageError::Conflict { .. })
    ));
    // …while a different aggregate under the same token is fine…
    store.acquire_writer(&sc, "agg:2", "writer-a").unwrap();
    // …and the token is durable across a reopen (the fencing token is
    // the cross-process single-writer protocol for each aggregate).
    drop(store);
    let store = SqliteStore::open(&path).unwrap();
    assert!(matches!(
        store.acquire_writer(&sc, "agg:1", "writer-b"),
        Err(StorageError::Conflict { .. })
    ));
    store.acquire_writer(&sc, "agg:1", "writer-a").unwrap();
}
