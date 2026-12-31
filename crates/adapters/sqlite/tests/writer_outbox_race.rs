//! RM-C4 / RM-C5: the writer lease and the outbox sequence allocation are
//! atomic under concurrency.
//!
//! - RM-C4: `acquire_writer` on a lease that does not exist yet. The old
//!   `SELECT` (no row — locks nothing) then `INSERT` accepted two first-time
//!   holders, so the single-writer fence did not exclude.
//! - RM-C5: `enqueue` allocated `MAX(seq)+1` in a separate query and inserted
//!   with `INSERT OR IGNORE`, so two concurrent enqueues picked the same
//!   number and the second event was silently dropped.

use std::sync::{Arc, Barrier};
use std::thread;

use storage_ports::{MetadataPort, OutboxEvent, OutboxPort};
use ukma_adapter_sqlite::SqliteStore;
use ukma_contracts::ScopeRef;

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

fn temp_db(name: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join(name);
    (dir, path)
}

fn event(id: &str) -> OutboxEvent {
    OutboxEvent {
        event_id: id.into(),
        event_type: "memory.episode.committed".into(),
        event_version: 1,
        aggregate_ref: format!("mem:{id}"),
        aggregate_revision: 1,
        payload: serde_json::json!({ "id": id }),
        idempotency_key: None,
    }
}

/// Positive: the first holder wins and a second holder is refused.
#[test]
fn the_first_writer_wins_and_the_second_is_refused() {
    let (_dir, path) = temp_db("writer-first.db");
    let store = SqliteStore::open(&path).expect("open");
    let sc = scope("tenant-a", "project-1");
    store
        .acquire_writer(&sc, "agg-1", "token-a")
        .expect("first");
    let error = store
        .acquire_writer(&sc, "agg-1", "token-b")
        .expect_err("second holder");
    assert_eq!(error.code(), "ETAG_MISMATCH");
    // The holder may renew its own lease.
    store
        .acquire_writer(&sc, "agg-1", "token-a")
        .expect("renew");
}

/// Concurrency: two threads racing on the first acquire — exactly one wins.
#[test]
fn two_threads_racing_the_first_acquire_leave_exactly_one_winner() {
    let (_dir, path) = temp_db("writer-race.db");
    let store = Arc::new(SqliteStore::open(&path).expect("open"));
    let sc = scope("tenant-a", "project-1");
    let barrier = Arc::new(Barrier::new(2));
    let mut handles = Vec::new();
    for index in 0..2 {
        let store = Arc::clone(&store);
        let barrier = Arc::clone(&barrier);
        let sc = sc.clone();
        handles.push(thread::spawn(move || {
            barrier.wait();
            store.acquire_writer(&sc, "agg-race", &format!("token-{index}"))
        }));
    }
    let results: Vec<_> = handles
        .into_iter()
        .map(|handle| handle.join().expect("thread"))
        .collect();
    let winners = results.iter().filter(|result| result.is_ok()).count();
    assert_eq!(
        winners, 1,
        "exactly one first-time holder may win the lease: {results:?}"
    );
    // The stored token is the winner's own token, never a blend.
    let winner_token = (0..2)
        .map(|index| format!("token-{index}"))
        .find(|token| store.acquire_writer(&sc, "agg-race", token).is_ok())
        .expect("the winner still holds the lease");
    assert!(
        winner_token == "token-0" || winner_token == "token-1",
        "unexpected token {winner_token}"
    );
}

/// Positive: sequences increase without gaps for one scope.
#[test]
fn sequences_are_contiguous_for_one_scope() {
    let (_dir, path) = temp_db("outbox-seq.db");
    let store = SqliteStore::open(&path).expect("open");
    let sc = scope("tenant-a", "project-1");
    for index in 0..5 {
        store
            .enqueue(&sc, event(&format!("e{index}")))
            .expect("enqueue");
    }
    let seqs = stored_sequences(&path);
    assert_eq!(seqs, vec![1, 2, 3, 4, 5]);
}

/// Concurrency: N threads enqueue at once — N events stored, N distinct
/// sequences, nothing silently dropped.
#[test]
fn concurrent_enqueues_never_lose_an_event_or_duplicate_a_sequence() {
    let (_dir, path) = temp_db("outbox-race.db");
    let store = Arc::new(SqliteStore::open(&path).expect("open"));
    let sc = scope("tenant-a", "project-1");
    let threads = 8usize;
    let barrier = Arc::new(Barrier::new(threads));
    let mut handles = Vec::new();
    for index in 0..threads {
        let store = Arc::clone(&store);
        let barrier = Arc::clone(&barrier);
        let sc = sc.clone();
        handles.push(thread::spawn(move || {
            barrier.wait();
            store.enqueue(&sc, event(&format!("race-{index}")))
        }));
    }
    for handle in handles {
        handle.join().expect("thread").expect("enqueue");
    }

    let pending = store.pending(&sc, "consumer-1", 64).expect("pending");
    assert_eq!(
        pending.len(),
        threads,
        "every concurrent enqueue is a stored event"
    );
    let seqs = stored_sequences(&path);
    let mut unique = seqs.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(
        unique.len(),
        threads,
        "sequences are unique under concurrency: {seqs:?}"
    );
}

/// Negative: two scopes keep independent sequences.
#[test]
fn another_scopes_sequence_is_independent() {
    let (_dir, path) = temp_db("outbox-scopes.db");
    let store = SqliteStore::open(&path).expect("open");
    let a = scope("tenant-a", "project-1");
    let b = scope("tenant-b", "project-1");
    store.enqueue(&a, event("a1")).expect("a1");
    store.enqueue(&a, event("a2")).expect("a2");
    store.enqueue(&b, event("b1")).expect("b1");
    let pending_b = store.pending(&b, "consumer-1", 10).expect("b pending");
    assert_eq!(pending_b.len(), 1);
    assert_eq!(pending_b[0].event_id, "b1");
}

/// A repeated event id is an idempotent no-op, not a second row.
#[test]
fn a_duplicate_event_id_is_not_stored_twice() {
    let (_dir, path) = temp_db("outbox-duplicate.db");
    let store = SqliteStore::open(&path).expect("open");
    let sc = scope("tenant-a", "project-1");
    store.enqueue(&sc, event("dup")).expect("first");
    store.enqueue(&sc, event("dup")).expect("replay");
    let pending = store.pending(&sc, "consumer-1", 10).expect("pending");
    assert_eq!(pending.len(), 1);
}

fn stored_sequences(path: &std::path::Path) -> Vec<i64> {
    let connection = rusqlite::Connection::open(path).expect("raw connection");
    let mut statement = connection
        .prepare("SELECT seq FROM outbox ORDER BY seq")
        .expect("prepare");
    let rows = statement
        .query_map([], |row| row.get::<_, i64>(0))
        .expect("query");
    rows.filter_map(std::result::Result::ok).collect()
}
