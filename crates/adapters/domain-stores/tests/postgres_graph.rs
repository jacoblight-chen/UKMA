#![cfg(feature = "postgres")]
//! PostgreSQL code graph persistence contract (Phase 11 S03, ADR-092).
//!
//! The same three scenarios the SQLite graph store passes, run against a real
//! server: a save survives a reconnect, CAS + writer fencing reject stale
//! writers, and an un-acked outbox append replays idempotently after a
//! simulated crash.
//!
//! Every test needs a live server:
//!
//! ```text
//! set UKMA_POSTGRES_DSN=host=127.0.0.1 port=55432 user=postgres dbname=postgres
//! cargo test -p ukma-domain-stores --test postgres_graph
//! ```
//!
//! Without the variable the tests report a skip and pass: a machine without a
//! server must not fail the build, but it must not claim coverage either.

use std::sync::atomic::{AtomicU32, Ordering};

use code_intelligence::persistence::{
    CodeGraphStore, PersistedCodeRevision, PERSISTED_REVISION_SCHEMA,
};
use code_intelligence::{CodeAnalysisManifest, CodeError};
use ukma_adapter_postgres::DSN_ENV;
use ukma_contracts::ScopeRef;
use ukma_domain_stores::postgres_graph::PostgresCodeGraphStore;

static COUNTER: AtomicU32 = AtomicU32::new(0);

fn unique_scope(tag: &str) -> ScopeRef {
    ScopeRef {
        tenant_id: format!("tenant-graph-{}", std::process::id()),
        project_id: format!("proj-{tag}-{}", COUNTER.fetch_add(1, Ordering::SeqCst)),
        repo_id: None,
        workspace_id: None,
        agent_id: None,
        session_id: None,
    }
}

macro_rules! needs_server {
    ($tag:literal) => {{
        let dsn = match std::env::var(DSN_ENV)
            .ok()
            .filter(|dsn| !dsn.trim().is_empty())
        {
            Some(dsn) => dsn,
            None => {
                eprintln!("skipped: {} is not set", DSN_ENV);
                return;
            }
        };
        let scope = unique_scope($tag);
        let store =
            PostgresCodeGraphStore::connect(&dsn).expect("connect to the configured PostgreSQL");
        store.purge_graph_scope(&scope).expect("clean scope");
        (store, scope, dsn)
    }};
}

fn payload(
    scope: &ScopeRef,
    repository: &str,
    revision: &str,
    marker: &str,
) -> PersistedCodeRevision {
    PersistedCodeRevision {
        schema: PERSISTED_REVISION_SCHEMA,
        scope: scope.clone(),
        repository_id: repository.into(),
        revision_id: revision.into(),
        generation: "gen-test".into(),
        fingerprint: String::new(),
        stale: false,
        manifest: CodeAnalysisManifest {
            repository_id: repository.into(),
            commit_sha: revision.into(),
            parser_profile: "ukma".into(),
            indexed_files: 1,
            skipped_files: 0,
            diagnostics: Vec::new(),
            graph_generation: "gen-test".into(),
        },
        symbols: Vec::new(),
        edges: Vec::new(),
        routes: Vec::new(),
        synthesized: Vec::new(),
        synthesis_elapsed_ms: 1,
        synthesis_deferred: 0,
        sources: {
            let mut sources = std::collections::BTreeMap::new();
            sources.insert("src/main.rs".to_string(), marker.to_string());
            sources
        },
    }
}

#[test]
fn the_store_survives_a_reconnect() {
    let (store, scope, dsn) = needs_server!("reopen");
    let lease = store.claim_writer(&scope, "owner-a").expect("lease");
    let revision = payload(&scope, "repo-a", "rev-1", "one");
    let etag = store
        .save_revision(&scope, &lease, &revision, None)
        .expect("save");
    let count = store.revision_count(&scope, None).expect("count");
    assert_eq!(count, 1);

    // Drop the store (process exit) and reconnect to the same scope.
    drop(store);
    let store = PostgresCodeGraphStore::connect(&dsn).expect("reconnect");
    let loaded = store
        .load_revision(&scope, "repo-a", "rev-1")
        .expect("load")
        .expect("persisted revision");
    assert_eq!(loaded.revision_id, "rev-1");
    assert_eq!(
        store
            .revision_etag(&scope, "repo-a", "rev-1")
            .expect("etag"),
        Some(etag)
    );
}

#[test]
fn the_store_is_cas_and_fenced() {
    let (store, scope, _dsn) = needs_server!("fencing");
    let first = store.claim_writer(&scope, "owner-a").expect("first lease");
    assert_eq!(first.token, 1);
    let second = store.claim_writer(&scope, "owner-b").expect("second lease");
    assert_eq!(second.token, 2);

    let revision = payload(&scope, "repo-a", "rev-1", "one");
    store
        .save_revision(&scope, &second, &revision, None)
        .expect("save with current lease");

    // A save with the older lease is fenced.
    let fenced = store
        .save_revision(&scope, &first, &revision, None)
        .expect_err("stale lease must be fenced");
    assert!(matches!(fenced, CodeError::WriterFenced { .. }));

    // A save with the wrong expected etag conflicts.
    let conflict = store
        .save_revision(&scope, &second, &revision, Some("not-the-etag"))
        .expect_err("wrong etag must conflict");
    assert!(matches!(conflict, CodeError::EtagMismatch { .. }));
}

#[test]
fn the_outbox_replays_after_a_crash() {
    let (store, scope, dsn) = needs_server!("outbox");
    let revision = payload(&scope, "repo-a", "rev-9", "nine");
    let etag = store.revision_etag(&scope, "repo-a", "rev-9");
    assert_eq!(etag.expect("no etag before the save"), None);

    // Append without an ack: the writer is killed before the ack lands.
    store.outbox_append(&scope, &revision).expect("append");
    drop(store);

    // Reconnect to the same scope: the pending set contains the append.
    let store = PostgresCodeGraphStore::connect(&dsn).expect("reconnect");
    let pending = store.outbox_pending(&scope).expect("pending");
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].revision_id, "rev-9");

    // Re-apply idempotently: same content ⇒ same etag.
    let lease = store.claim_writer(&scope, "owner-a").expect("lease");
    let replayed = store
        .save_revision(&scope, &lease, &pending[0], None)
        .expect("replay save");
    let stored_etag = store
        .revision_etag(&scope, "repo-a", "rev-9")
        .expect("etag");
    assert_eq!(replayed, stored_etag.unwrap());

    // Ack, and the pending set is empty; a re-append of an acked revision is a no-op.
    store.outbox_ack(&scope, "rev-9").expect("ack");
    assert!(store.outbox_pending(&scope).expect("pending").is_empty());
    store.outbox_append(&scope, &revision).expect("re-append");
    assert!(store.outbox_pending(&scope).expect("pending").is_empty());
}
