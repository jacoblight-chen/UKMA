//! The `embedded` profile: a single-host JSON canonical store.
//!
//! Split out of the composition root so the root stays a thin aggregator. This
//! module owns everything the reduced profile needs and nothing else:
//!
//! - [`build`] — wires `EmbeddedStore` (Metadata/Outbox/FullText/Vector), a
//!   development-grade [`FileGraphStore`] (Graph), and filesystem artifacts
//!   into a [`Composed`], asserting the four canonical ports (not Graph).
//! - [`FlushAfterSaveBackend`] — the post-save commit hook that makes the
//!   embedded adapter's buffered writes durable (see its doc).
//!
//! The embedded adapter buffers canonical writes in memory and persists only at
//! `EmbeddedStore::flush()` (a full-snapshot temp+rename). The composition root
//! runs [`FlushAfterSaveBackend`] after each memory-persistence save batch, so
//! a gateway mutation becomes durable without paying a full-file rewrite per
//! individual `put_cas`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use graph_engine::FileGraphStore;
use memory_domain::persistence::{PersistedState, PersistenceBackend};
use storage_ports::capabilities::{AdapterCapabilities, BackendKind, TransactionScope};
use storage_ports::{ArtifactPort, FullTextPort, MetadataPort, OutboxPort, VectorPort};
use storage_router::{Port, StorageRouter};
use ukma_adapter_embedded::EmbeddedStore;
use ukma_adapter_filesystem::FilesystemArtifacts;

use crate::{artifact_root, Composed, PostSaveFlush};

/// Build the `embedded` profile's [`Composed`]: one authoritative writer, no
/// cross-process safety.
///
/// `state` / `note` are the encryption posture resolved by the caller
/// (`encryption_state`); `path` is the JSON store file. The graph is served by
/// a development-grade file store beside it, so only the four canonical ports
/// are asserted — Graph is wired but deliberately not (it is not
/// canonical-grade; the warnings say so).
pub(crate) fn build(
    path: &str,
    state: &'static str,
    note: Vec<String>,
) -> Result<Composed, String> {
    let embedded = Arc::new(EmbeddedStore::open(path).map_err(|error| error.to_string())?);
    // The graph is served by a development-grade JSON file store (single
    // writer, durability via `flush()`). That is the honest posture of
    // this reduced profile: the canonical adapter has no native graph,
    // so the build asserts the four canonical ports below and does not
    // assert Graph readiness — the warnings say so plainly.
    let graph_path = embedded_graph_path(path);
    let graph = Arc::new(
        FileGraphStore::open(&graph_path)
            .map_err(|error| format!("opening {}: {error}", graph_path.display()))?,
    );
    let artifact_root = artifact_root(path)?;
    let artifacts =
        Arc::new(FilesystemArtifacts::open(&artifact_root).map_err(|error| error.to_string())?);
    // The file graph store's declaration: it serves GraphPort and is
    // available, but it is not canonical-grade (no durable canonical
    // transaction / outbox of its own), which is why Graph is not in the
    // asserted set below.
    let graph_capabilities = AdapterCapabilities {
        adapter_id: "embedded-file-graph".to_string(),
        adapter_version: "0.1.0".to_string(),
        backend_kind: BackendKind::Embedded,
        logical_contract_version: "1.2.3".to_string(),
        adapter_schema_version: "1".to_string(),
        supported_ports: vec!["GraphPort".to_string()],
        transaction_scope: TransactionScope::MultiAggregate,
        atomic_batch: true,
        write_idempotency: true,
        compare_and_swap: false,
        typed_key_equality: false,
        snapshot_reads: false,
        acl_filtering: false,
        stable_cursor: false,
        native_graph_traversal: true,
        vector_filters: false,
        fulltext_analyzers: Vec::new(),
        durable_outbox: false,
        durable_canonical_transaction: false,
        delete_tombstone: false,
        backup_restore: false,
        max_batch_size: 0,
        available: true,
        unavailable_reason: String::new(),
    };
    let metadata: Arc<dyn MetadataPort> = embedded.clone() as Arc<dyn MetadataPort>;
    let fulltext: Arc<dyn FullTextPort> = embedded.clone() as Arc<dyn FullTextPort>;
    let vector: Arc<dyn VectorPort> = embedded.clone() as Arc<dyn VectorPort>;
    let outbox: Arc<dyn OutboxPort> = embedded.clone() as Arc<dyn OutboxPort>;
    let artifact: Arc<dyn ArtifactPort> = artifacts.clone() as Arc<dyn ArtifactPort>;
    // The two canonical adapters answer for themselves (probes); the file graph
    // store has no probe yet, so its declaration stays a declaration — and is
    // deliberately not asserted below.
    let probes: Vec<&dyn storage_ports::capabilities::CapabilityProbe> =
        vec![embedded.as_ref(), artifacts.as_ref()];
    let router = StorageRouter::new(graph, metadata, fulltext, vector, artifact, outbox)
        .with_probes(&probes)
        .with_capabilities(vec![graph_capabilities]);
    // The reduced profile asserts the four canonical ports the embedded
    // adapter serves canonically. Graph is wired (development-grade file
    // store) but deliberately not asserted: it is not canonical-grade.
    router
        .assert_ready(&[Port::Metadata, Port::Outbox, Port::FullText, Port::Vector])
        .map_err(|error| error.to_string())?;
    // The embedded adapter buffers canonical writes in memory and
    // persists at `flush()` (a full-snapshot temp+rename). Wiring that
    // flush as the post-save commit hook is what makes each gateway
    // mutation durable: `memory_service_on` runs it once after the
    // whole memory state has been written, instead of paying a
    // full-file rewrite per individual `put_cas`.
    let flush_store = Arc::clone(&embedded);
    let post_save_flush: PostSaveFlush = Arc::new(move || flush_store.flush());
    Ok(Composed {
        router: Arc::new(router),
        profile: "embedded-single-host",
        encryption: state,
        warnings: {
            let mut warnings = vec![
                "embedded profile: single authoritative writer, no cross-process safety; \
                 the graph is a development-grade JSON file store (durability via \
                 flush()); artifacts are filesystem-backed under the profile's artifact \
                 root; Graph readiness is not asserted (the graph store is not \
                 canonical-grade)"
                    .to_string(),
            ];
            warnings.extend(note);
            warnings
        },
        adapters: vec![
            "embedded-json".to_string(),
            "embedded-file-graph".to_string(),
            "filesystem-artifacts".to_string(),
        ],
        post_save_flush: Some(post_save_flush),
    })
}

/// The graph file for the embedded profile: beside the canonical store, same
/// stem, `-graph.json` suffix (the `<stem>.artifacts` / `<stem>-documents.sqlite`
/// convention). `FileGraphStore::open` reads when the file exists and creates it
/// on the first `flush()`, so no directory is created here.
fn embedded_graph_path(db_path: &str) -> PathBuf {
    let path = Path::new(db_path);
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("ukma");
    parent.join(format!("{stem}-graph.json"))
}

/// A persistence backend that commits buffered canonical state after each
/// save batch.
///
/// The embedded adapter buffers writes in memory and persists at
/// `EmbeddedStore::flush()` (a full-snapshot temp+rename). `MemoryPersistence::save`
/// writes the whole service state as a batch of `put_cas` calls; this decorator
/// runs the profile's commit hook once *after* that batch, so a gateway mutation
/// becomes durable without paying a full-file rewrite per individual `put_cas`.
/// Profiles whose port writes already commit per write leave the hook unset and
/// are not wrapped.
pub(crate) struct FlushAfterSaveBackend {
    pub(crate) inner: Arc<dyn PersistenceBackend>,
    pub(crate) flush: PostSaveFlush,
}

impl PersistenceBackend for FlushAfterSaveBackend {
    fn save(&self, state: &PersistedState) -> storage_ports::PortResult<usize> {
        let written = self.inner.save(state)?;
        // Commit the buffered canonical state only after the whole batch is
        // written: a failed save leaves the store untouched (nothing to flush),
        // and a failed flush surfaces as a save error so the caller knows the
        // mutation did not become durable.
        (self.flush)()?;
        Ok(written)
    }

    fn load(&self) -> storage_ports::PortResult<Option<PersistedState>> {
        self.inner.load()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use memory_domain::domain::{
        DetailLevel, EpisodeInput, EpisodeOutcome, EpisodeType, MemoryQuery, SearchMemory,
        StoreEpisode,
    };
    use ukma_contracts::{Consistency, RequestContext, ScopeRef};

    /// A JSON store path for the embedded profile (the parent dir must exist;
    /// the store creates the file at its first flush).
    fn embedded_db(name: &str) -> String {
        let dir = std::env::temp_dir().join(format!("ukma-embedded-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir.join(format!("{name}.json"))
            .to_string_lossy()
            .into_owned()
    }

    fn embedded_config(path: &str) -> crate::AdapterProfileConfig {
        crate::AdapterProfileConfig {
            kind: crate::AdapterProfileKind::Embedded {
                path: path.to_string(),
            },
            tenant_id: "t1".into(),
            project_id: "p1".into(),
        }
    }

    fn context() -> RequestContext {
        RequestContext {
            request_id: "req-1".into(),
            trace_id: "trace-1".into(),
            scope: ScopeRef {
                tenant_id: "t1".into(),
                project_id: "p1".into(),
                repo_id: None,
                workspace_id: None,
                agent_id: Some("a1".into()),
                session_id: Some("s1".into()),
            },
            principal_id: "tester".into(),
            scopes: vec![
                "memory:read".into(),
                "memory:write".into(),
                "memory:review".into(),
            ],
            deadline_at: None,
            consistency: Consistency::ReadYourWrites,
            required_generation: None,
            snapshot_id: None,
            idempotency_key: None,
            expected_etag: None,
            delegation_token: None,
        }
    }

    fn episode() -> StoreEpisode {
        StoreEpisode {
            input: EpisodeInput {
                session_id: "s1".into(),
                agent_id: "a1".into(),
                agent_depth: 0,
                episode_type: EpisodeType::ConversationTurn,
                summary: "the build uses sqlite wal".into(),
                full_text_ref: None,
                key_facts: vec!["sqlite".into()],
                outcome: EpisodeOutcome::Success,
                source_refs: Vec::new(),
                importance_score: 0.8,
                language: "en".into(),
                evidence: Vec::new(),
            },
        }
    }

    fn query() -> SearchMemory {
        SearchMemory {
            query: MemoryQuery {
                query: "sqlite".into(),
                kinds: Vec::new(),
                language: None,
                after: None,
                before: None,
                min_trust: None,
                max_results: 10,
                detail: DetailLevel::Summary,
                max_tokens: 1000,
                rerank: None,
                namespaces: Vec::new(),
                plan: false,
                tenant_wide: false,
            },
        }
    }

    /// Locks the crate-wide env lock (serializes every `UKMA_*`-mutating test).
    fn lock_env_tests() -> std::sync::MutexGuard<'static, ()> {
        crate::TEST_ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The embedded profile builds a single-host composition: the canonical
    /// adapter serves Metadata/Outbox/FullText/Vector, a development-grade
    /// file store serves Graph (not asserted), artifacts are filesystem-backed,
    /// and the post-save commit hook is wired so a mutation becomes durable.
    #[test]
    fn embedded_profile_builds_a_single_host_composition() {
        let path = embedded_db("composition");
        let _ = std::fs::remove_file(&path);
        let composed = crate::build(&embedded_config(&path)).expect("embedded build");
        assert_eq!(composed.profile, "embedded-single-host");
        assert_eq!(
            composed.adapters,
            vec![
                "embedded-json".to_string(),
                "embedded-file-graph".to_string(),
                "filesystem-artifacts".to_string(),
            ],
            "the adapter ids must name the canonical store, the file graph, and the artifacts"
        );
        assert!(
            composed
                .warnings
                .iter()
                .any(|w| w.contains("single authoritative writer")),
            "the warnings must state the single-writer posture"
        );
        assert!(
            composed.post_save_flush.is_some(),
            "the embedded profile must wire the post-save commit hook (its writes are buffered)"
        );
        // The four canonical ports resolve and are ready.
        let _ = composed.router.metadata();
        let _ = composed.router.outbox();
        let _ = composed.router.fulltext();
        let _ = composed.router.vector();
    }

    /// M9-S01 acceptance for the embedded profile: canonical memory survives a
    /// new service instance over the same JSON file. This is the end-to-end
    /// proof of the post-save commit hook — the embedded adapter buffers writes
    /// in memory, so without the hook firing after `save()` the episode would
    /// never reach the file and the reopen would see nothing.
    #[test]
    fn embedded_profile_restores_memory_across_instances() {
        let path = embedded_db("restore");
        let _ = std::fs::remove_file(&path);
        let ctx = context();

        {
            let service = crate::memory_service(&embedded_config(&path)).expect("first service");
            service
                .store_episode(&ctx, &episode())
                .expect("store episode");
            let written = service.flush().expect("flush");
            assert!(written > 0, "flush must persist at least one key");
        }

        let reopened = crate::memory_service(&embedded_config(&path)).expect("second service");
        let page = reopened
            .search(&ctx, &query())
            .expect("search after restore");
        assert_eq!(page.items.len(), 1, "the episode must survive a restart");
    }

    /// Failure path: a corrupt embedded store is a named refusal, never a
    /// silent empty start (mirrors the sqlite arm's corrupt-file rule).
    #[test]
    fn embedded_profile_refuses_a_corrupt_store() {
        let path = embedded_db("corrupt");
        let _ = std::fs::remove_file(&path);
        std::fs::write(&path, b"{ not valid json").expect("write corrupt store");
        let error = match crate::build(&embedded_config(&path)) {
            Ok(_) => panic!("a corrupt store must be refused"),
            Err(error) => error,
        };
        assert!(
            error.contains("corrupt") || error.contains("embedded"),
            "the refusal must name the corrupt embedded store, got: {error}"
        );
        let _ = std::fs::remove_file(&path);
    }

    /// The `embedded` profile kind resolves from the environment and requires a
    /// store path (the sqlite arm's rule, mirrored).
    #[test]
    fn embedded_profile_resolves_from_env_and_requires_a_path() {
        let _guard = lock_env_tests();
        // (a) A stated embedded profile without a path is a named refusal.
        std::env::set_var("UKMA_PROFILE", "embedded");
        std::env::remove_var("UKMA_DB_PATH");
        let missing =
            crate::profile_from_env().expect_err("embedded without a path must be refused");
        assert!(
            missing.contains("embedded"),
            "the refusal must name the profile, got: {missing}"
        );
        // (b) With the path set, the profile resolves to the Embedded kind.
        let path = embedded_db("env");
        std::env::set_var("UKMA_DB_PATH", &path);
        let config = crate::profile_from_env()
            .expect("embedded must resolve")
            .expect("embedded is a profile");
        match &config.kind {
            crate::AdapterProfileKind::Embedded { path: resolved } => assert_eq!(
                resolved, &path,
                "the store path must come from UKMA_DB_PATH"
            ),
            other => panic!("expected the Embedded kind, got {other:?}"),
        }
        std::env::remove_var("UKMA_DB_PATH");
    }

    /// The embedded profile has no live-document persistence store: its
    /// document knowledge stays in memory (the sqlite arm owns the durable
    /// document store).
    #[test]
    fn embedded_profile_has_no_document_persistence() {
        let _guard = lock_env_tests();
        let path = embedded_db("docs");
        std::env::set_var("UKMA_PROFILE", "embedded");
        std::env::set_var("UKMA_DB_PATH", &path);
        let port =
            crate::shared_document_persistence_from_env().expect("the embedded profile resolves");
        assert!(
            port.is_none(),
            "the embedded profile must not claim a durable document store"
        );
        std::env::remove_var("UKMA_DB_PATH");
    }

    /// The post-save commit hook fires exactly once per save batch, after the
    /// inner backend has written the whole state — not per individual write.
    /// A flush failure surfaces as a save error so the caller knows the
    /// mutation did not become durable.
    #[test]
    fn flush_after_save_backend_commits_once_per_batch() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        struct CountingBackend {
            saves: AtomicUsize,
        }
        impl PersistenceBackend for CountingBackend {
            fn save(&self, _state: &PersistedState) -> storage_ports::PortResult<usize> {
                Ok(self.saves.fetch_add(1, Ordering::SeqCst) + 1)
            }
            fn load(&self) -> storage_ports::PortResult<Option<PersistedState>> {
                Ok(None)
            }
        }

        let inner = Arc::new(CountingBackend {
            saves: AtomicUsize::new(0),
        });
        let flushes = Arc::new(AtomicUsize::new(0));
        let backend = FlushAfterSaveBackend {
            inner: Arc::clone(&inner) as Arc<dyn PersistenceBackend>,
            flush: {
                let counter = Arc::clone(&flushes);
                Arc::new(move || {
                    counter.fetch_add(1, Ordering::SeqCst);
                    Ok(())
                }) as PostSaveFlush
            },
        };

        let state = PersistedState::default();
        let written = backend.save(&state).expect("save succeeds");
        assert_eq!(written, 1, "the inner save count is returned");
        assert_eq!(
            flushes.load(Ordering::SeqCst),
            1,
            "exactly one flush per save batch"
        );

        // A failing flush is reported as a save failure.
        let backend = FlushAfterSaveBackend {
            inner: Arc::clone(&inner) as Arc<dyn PersistenceBackend>,
            flush: Arc::new(|| Err(storage_ports::StorageError::Internal("flush failed".into())))
                as PostSaveFlush,
        };
        let error = backend
            .save(&state)
            .expect_err("a failed flush must fail the save");
        assert!(
            format!("{error}").contains("flush failed"),
            "the flush error must surface, got: {error}"
        );
    }
}
