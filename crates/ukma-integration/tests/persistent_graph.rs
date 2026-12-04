//! G-103: the persistent code graph (S03, ADR-092), end to end through the
//! public API with a real SQLite file behind the service.
//!
//! The scenarios prove: (1) a revision restores across a process restart
//! without re-parsing; (2) the outbox is at-least-once across a crash and
//! replays idempotently; (3) a dirty snapshot is analyzed and persisted while
//! the base revision is retained; (4) the writer lease is fenced and saves are
//! etag-CAS; (5) a dirty worktree is rejected with `DirtyPolicy::Reject` even
//! with a store wired; (6) `code.graph_status` reports the graph (and is
//! `CAPABILITY_UNAVAILABLE` without one).

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use code_intelligence::domain::SourceFile;
use code_intelligence::parsers::engine::UnifiedParser;
use code_intelligence::persistence::{
    CodeGraphStore, PersistedCodeRevision, PERSISTED_REVISION_SCHEMA,
};
use code_intelligence::service::{CodeIntelligenceService, InMemorySources};
use code_intelligence::{CodeAnalysisManifest, CodeResult, ParsedSource, ParserPort, SupportLevel};
use serde_json::json;
use ukma_adapter_sqlite::graph_persistence::SqliteCodeGraphStore;
use ukma_contracts::ScopeRef;
use ukma_integration::{ctx, env, env_with_code_service, PROJECT, TENANT};

const COMMIT: &str = "c0ffee1234567890abcdef1234567890abcdef12";
const DIRTY: &str = "deadbeef00000000000000000000000000000000";
const REPO: &str = "repo-1";

/// The test scope: what `ctx()` dispatches as.
fn scope() -> ScopeRef {
    ScopeRef {
        tenant_id: TENANT.to_string(),
        project_id: PROJECT.to_string(),
        repo_id: None,
        workspace_id: None,
        agent_id: None,
        session_id: None,
    }
}

fn temp_path(tag: &str) -> PathBuf {
    let mut path = std::env::temp_dir();
    path.push(format!("ukma-s03-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(format!("{}-wal", path.display()));
    let _ = std::fs::remove_file(format!("{}-shm", path.display()));
    path
}

/// Counts every parse attempt; delegates support/parse to the real parser.
#[derive(Default)]
struct CountingParser {
    inner: UnifiedParser,
    parses: AtomicUsize,
}

impl CountingParser {
    fn new() -> Self {
        Self::default()
    }

    fn parses(&self) -> usize {
        self.parses.load(Ordering::SeqCst)
    }
}

impl ParserPort for CountingParser {
    fn support(&self, language: &str) -> SupportLevel {
        self.inner.support(language)
    }

    fn parse(&self, path: &str, language: &str, source: &str) -> CodeResult<ParsedSource> {
        self.parses.fetch_add(1, Ordering::SeqCst);
        self.inner.parse(path, language, source)
    }
}

fn analyze(
    env: &ukma_integration::Env,
    context: &ukma_contracts::RequestContext,
    commit: &str,
    dirty_policy: &str,
) {
    let job = env.ok(
        "code.analyze_repository",
        context,
        json!({
            "revision": {
                "repository_id": REPO,
                "vcs": "git",
                "commit_sha": commit,
                "tree_sha": null,
                "dirty_policy": dirty_policy
            },
            "parser_profile": "default",
            "include_globs": [],
            "exclude_globs": [],
            "asynchronous": true
        }),
    );
    assert_eq!(
        job["stage"], "ready",
        "analysis of {commit} must complete: {job}"
    );
}

fn graph_status(env: &ukma_integration::Env) -> serde_json::Value {
    env.ok("code.graph_status", &ctx(), json!({}))
}

fn clean_sources() -> InMemorySources {
    InMemorySources::new().with_commit(
        COMMIT,
        vec![
            SourceFile::new(
                "src/lib.rs",
                "pub fn alpha_order() -> u32 { 1 }\n\nfn beta_order() { let _ = alpha_order(); }\n",
            ),
            SourceFile::new(
                "src/util.rs",
                "pub fn gamma_helper(value: u32) -> u32 { value + 1 }\n",
            ),
        ],
    )
}

// ---------------------------------------------------------------------------
// G-103.1: a revision restores across a process restart without re-parsing
// ---------------------------------------------------------------------------

#[test]
fn g103_01_restart_restores_the_revision_without_reparse() {
    let path = temp_path("restart.db");
    let store = SqliteCodeGraphStore::open(&path).expect("open graph db");

    // First "process": parses the two files and commits the revision.
    let store = Arc::new(store);
    let parser = Arc::new(CountingParser::new());
    let code = CodeIntelligenceService::new(parser.clone(), Arc::new(clean_sources()))
        .with_graph_store(store.clone());
    let env = env_with_code_service(Arc::new(code));
    let context = ctx();
    analyze(&env, &context, COMMIT, "reject");
    assert_eq!(parser.parses(), 2, "first build parses both files");

    // How many nodes the build produced; the restore must bring all of them
    // back.
    let expected_nodes: u64 = store
        .list_revisions(&scope(), REPO)
        .expect("list revisions")
        .into_iter()
        .map(|payload| payload.symbols.len() as u64)
        .sum();
    assert!(
        expected_nodes >= 3,
        "the build indexes the symbols: {expected_nodes}"
    );

    let status = graph_status(&env);
    assert_eq!(status["backend"], "sqlite");
    assert_eq!(status["persisted_revisions"], 1);
    assert_eq!(status["in_memory_revisions"], 1);
    assert_eq!(status["restored_revisions"], 0);
    assert_eq!(status["outbox_pending"], 0);

    drop(env); // the process dies; only the file survives.

    // Second "process": a fresh service on the reopened file. The parser must
    // never be invoked — the revision is restored from the shared graph.
    let store = SqliteCodeGraphStore::open(&path).expect("reopen graph db");
    let parser = Arc::new(CountingParser::new());
    let code = CodeIntelligenceService::new(parser.clone(), Arc::new(clean_sources()))
        .with_graph_store(Arc::new(store));
    let env = env_with_code_service(Arc::new(code));

    analyze(&env, &ctx(), COMMIT, "reject");
    assert_eq!(parser.parses(), 0, "restore must not re-parse");

    let status = graph_status(&env);
    assert_eq!(status["persisted_revisions"], 1);
    assert_eq!(status["in_memory_revisions"], 1);
    assert_eq!(status["pending_restore"], 0);
    assert_eq!(status["restored_revisions"], 1);
    assert_eq!(
        status["restored_nodes"], expected_nodes,
        "every node the build produced comes back"
    );
    assert!(status["restored_edges"].as_u64().unwrap() >= 1);
    // The restored index is servable.
    let page = env.ok(
        "code.find_symbols",
        &ctx(),
        json!({
            "repository_id": REPO,
            "revision": COMMIT,
            "query": "order",
            "kinds": [],
            "path_glob": null,
            "language": null,
            "page": { "cursor": null, "limit": 20 }
        }),
    );
    let items = page["items"].as_array().expect("items");
    assert!(items.len() >= 2, "restored symbols are searchable: {page}");
}

// ---------------------------------------------------------------------------
// G-103.2: the outbox is at-least-once across a crash (kill -9 drill)
// ---------------------------------------------------------------------------

#[test]
fn g103_02_outbox_survives_a_crash_and_replays_idempotently() {
    let path = temp_path("outbox.db");
    let store = SqliteCodeGraphStore::open(&path).expect("open graph db");
    let scope = scope();

    // A writer appends the outbox entry, then dies before the ack.
    let payload = minimal_payload(&scope, "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
    store.outbox_append(&scope, &payload).expect("append");
    assert_eq!(store.outbox_pending(&scope).expect("pending").len(), 1);
    drop(store); // kill -9

    // The new process finds the pending entry: it is durable.
    let store = SqliteCodeGraphStore::open(&path).expect("reopen graph db");
    let pending = store.outbox_pending(&scope).expect("pending");
    assert_eq!(pending.len(), 1, "the un-acked append survives the crash");
    assert_eq!(pending[0].revision_id, payload.revision_id);

    // Replay: re-applying the same content-addressed payload is a no-op (the
    // revision is not yet acked, so the entry is rewritten identically).
    store
        .outbox_append(&scope, &payload)
        .expect("replay append");
    let replayed = store.outbox_pending(&scope).expect("pending");
    assert_eq!(replayed.len(), 1);
    // The revision itself was never saved, so there is no etag to drift.
    assert_eq!(
        store
            .revision_etag(&scope, &payload.repository_id, &payload.revision_id)
            .expect("etag"),
        None
    );
    // The consumer acks; the replay set empties.
    store.outbox_ack(&scope, &payload.revision_id).expect("ack");
    assert!(store.outbox_pending(&scope).expect("pending").is_empty());
    // Acks are idempotent: re-acking is harmless.
    store
        .outbox_ack(&scope, &payload.revision_id)
        .expect("re-ack");
    assert!(store.outbox_pending(&scope).expect("pending").is_empty());
}

// ---------------------------------------------------------------------------
// G-103.3: a dirty snapshot is analyzed and persisted; the base is retained
// ---------------------------------------------------------------------------

#[test]
fn g103_03_dirty_snapshot_persists_and_retains_the_base() {
    let path = temp_path("dirty.db");
    let store = SqliteCodeGraphStore::open(&path).expect("open graph db");
    let parser = Arc::new(CountingParser::new());
    let sources = InMemorySources::new()
        .with_commit(
            COMMIT,
            vec![SourceFile::new(
                "src/lib.rs",
                "pub fn alpha_base() -> u32 { 1 }\n",
            )],
        )
        .with_dirty_commit(
            DIRTY,
            vec![SourceFile::new(
                "src/util.rs",
                "pub fn delta_dirty() -> u32 { 2 }\n",
            )],
        );
    let code = CodeIntelligenceService::new(parser.clone(), Arc::new(sources))
        .with_graph_store(Arc::new(store));
    let env = env_with_code_service(Arc::new(code));
    let context = ctx();

    analyze(&env, &context, COMMIT, "reject");
    assert_eq!(parser.parses(), 1);
    // The dirty worktree is analyzed under `snapshot` and persisted too.
    analyze(&env, &context, DIRTY, "snapshot");
    assert_eq!(parser.parses(), 2, "the dirty file is parsed exactly once");

    let status = graph_status(&env);
    assert_eq!(status["persisted_revisions"], 2);
    assert_eq!(status["in_memory_revisions"], 2);
    // The base revision is retained: its symbols are still served.
    let page = env.ok(
        "code.find_symbols",
        &context,
        json!({
            "repository_id": REPO,
            "revision": COMMIT,
            "query": "alpha_base",
            "kinds": [],
            "path_glob": null,
            "language": null,
            "page": { "cursor": null, "limit": 20 }
        }),
    );
    let items = page["items"].as_array().expect("items");
    assert!(
        !items.is_empty(),
        "the base revision stays servable after the dirty analysis: {page}"
    );
}

// ---------------------------------------------------------------------------
// G-103.4: the writer lease is fenced and saves are etag-CAS
// ---------------------------------------------------------------------------

#[test]
fn g103_04_writer_lease_is_fenced_and_saves_are_cas() {
    let path = temp_path("fence.db");
    let store = SqliteCodeGraphStore::open(&path).expect("open graph db");
    let scope = scope();

    // Lease tokens are strictly monotonic: 1, then 2.
    let first = store.claim_writer(&scope, "writer-1").expect("claim 1");
    let second = store.claim_writer(&scope, "writer-2").expect("claim 2");
    assert_eq!(first.token, 1);
    assert_eq!(second.token, 2);

    // A save with the older lease is fenced: the newer lease has superseded it.
    let payload = minimal_payload(&scope, COMMIT);
    let fenced = store
        .save_revision(&scope, &first, &payload, None)
        .expect_err("a stale lease must be fenced");
    assert!(
        matches!(fenced, code_intelligence::CodeError::WriterFenced { .. }),
        "stale lease: {fenced:?}"
    );
    // The current lease saves.
    let etag = store
        .save_revision(&scope, &second, &payload, None)
        .expect("save with the current lease");

    // CAS: a wrong expected etag is rejected; the stored etag is unchanged.
    let mismatch = store
        .save_revision(&scope, &second, &payload, Some("not-the-etag"))
        .expect_err("a wrong expected etag must be rejected");
    assert!(
        matches!(mismatch, code_intelligence::CodeError::EtagMismatch { .. }),
        "wrong etag: {mismatch:?}"
    );
    assert_eq!(
        store
            .revision_etag(&scope, &payload.repository_id, &payload.revision_id)
            .expect("etag"),
        Some(etag.clone())
    );
    // A matching expected etag passes (content-addressed: same content, same
    // etag, so a replay is a no-op).
    store
        .save_revision(&scope, &second, &payload, Some(&etag))
        .expect("replay with the matching etag");
}

// ---------------------------------------------------------------------------
// G-103.5: `DirtyPolicy::Reject` refuses a dirty worktree even with a store
// ---------------------------------------------------------------------------

#[test]
fn g103_05_dirty_reject_is_source_unavailable_with_a_store_wired() {
    let path = temp_path("reject.db");
    let store = Arc::new(SqliteCodeGraphStore::open(&path).expect("open graph db"));
    let parser = Arc::new(CountingParser::new());
    let sources = InMemorySources::new().with_dirty_commit(
        DIRTY,
        vec![SourceFile::new(
            "src/util.rs",
            "pub fn delta_dirty() -> u32 { 2 }\n",
        )],
    );
    let code = CodeIntelligenceService::new(parser.clone(), Arc::new(sources))
        .with_graph_store(store.clone());
    let env = env_with_code_service(Arc::new(code));

    let code_ = env.error(
        "code.analyze_repository",
        &ctx(),
        json!({
            "revision": {
                "repository_id": REPO,
                "vcs": "git",
                "commit_sha": DIRTY,
                "tree_sha": null,
                "dirty_policy": "reject"
            },
            "parser_profile": "default",
            "include_globs": [],
            "exclude_globs": [],
            "asynchronous": true
        }),
    );
    assert_eq!(code_, "SOURCE_UNAVAILABLE");
    assert_eq!(parser.parses(), 0, "the rejection happens before parsing");
    assert_eq!(
        store.revision_count(&scope(), None).expect("count"),
        0,
        "nothing is persisted on rejection"
    );
}

// ---------------------------------------------------------------------------
// G-103.6: `code.graph_status` reports the graph; without one it is
// `CAPABILITY_UNAVAILABLE`
// ---------------------------------------------------------------------------

#[test]
fn g103_06_graph_status_reports_the_backend_and_is_unavailable_without_one() {
    // Without a store the capability is honestly unavailable.
    let env = env();
    let code = env.error("code.graph_status", &ctx(), json!({}));
    assert_eq!(code, "CAPABILITY_UNAVAILABLE");

    // With a SQLite store the status reports the backend and the counts.
    let path = temp_path("status.db");
    let store = SqliteCodeGraphStore::open(&path).expect("open graph db");
    let sources = InMemorySources::new().with_commit(
        COMMIT,
        vec![SourceFile::new(
            "src/lib.rs",
            "pub fn alpha_status() -> u32 { 1 }\n",
        )],
    );
    let code = CodeIntelligenceService::new(Arc::new(CountingParser::new()), Arc::new(sources))
        .with_graph_store(Arc::new(store));
    let env = env_with_code_service(Arc::new(code));
    analyze(&env, &ctx(), COMMIT, "reject");

    let status = graph_status(&env);
    assert_eq!(status["backend"], "sqlite");
    assert_eq!(status["persisted_revisions"], 1);
    assert_eq!(status["in_memory_revisions"], 1);
    assert_eq!(status["pending_restore"], 0);
    assert_eq!(status["restored_revisions"], 0);
    assert_eq!(status["outbox_pending"], 0);

    // The per-repository filter counts the same revision.
    let filtered = env.ok(
        "code.graph_status",
        &ctx(),
        json!({ "repository_id": REPO }),
    );
    assert_eq!(filtered["repository_id"], REPO);
    assert_eq!(filtered["persisted_revisions"], 1);
    // …and an unknown repository counts zero.
    let missing = env.ok(
        "code.graph_status",
        &ctx(),
        json!({ "repository_id": "repo-missing" }),
    );
    assert_eq!(missing["persisted_revisions"], 0);
    assert_eq!(missing["pending_restore"], 0);
}

// ---------------------------------------------------------------------------
// helpers
// ---------------------------------------------------------------------------

/// A minimal valid payload for direct store-level assertions.
fn minimal_payload(scope: &ScopeRef, revision_id: &str) -> PersistedCodeRevision {
    PersistedCodeRevision {
        schema: PERSISTED_REVISION_SCHEMA,
        scope: scope.clone(),
        repository_id: REPO.to_string(),
        revision_id: revision_id.to_string(),
        generation: "gen-test".to_string(),
        fingerprint: String::new(),
        stale: false,
        manifest: CodeAnalysisManifest {
            repository_id: REPO.to_string(),
            commit_sha: revision_id.to_string(),
            parser_profile: "default".to_string(),
            indexed_files: 0,
            skipped_files: 0,
            diagnostics: Vec::new(),
            graph_generation: "gen-test".to_string(),
        },
        symbols: Vec::new(),
        edges: Vec::new(),
        routes: Vec::new(),
        synthesized: Vec::new(),
        synthesis_elapsed_ms: 0,
        synthesis_deferred: 0,
        sources: BTreeMap::new(),
    }
    .with_fingerprint()
}
