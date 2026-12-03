//! Composition root for Phase 9 (M9-S01).
//!
//! This crate is the **only** place allowed to know which concrete adapters
//! exist. Domains and the gateway depend on ports; the CLI, the HTTP server and
//! the worker ask this crate for a wired runtime.
//!
//! Profiles (ADR-021 / ADR-057):
//! - `memory`  — in-process ports, not durable; tests and benchmarks only.
//! - `sqlite`  — canonical metadata + outbox in SQLite (WAL, full sync) and
//!   content-addressed artifacts on the filesystem. Full-text and vector are
//!   rebuildable projections held in memory (ADR-021).
//! - `postgres` — declared but not built in this binary (`CAPABILITY_UNAVAILABLE`).

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use graph_engine::InMemoryGraphStore;
use memory_domain::persistence::{MetadataBackend, PersistenceBackend};
use memory_domain::service::MemoryService;
use storage_ports::capabilities::CapabilityProbe;
use storage_ports::testing::{
    InMemoryArtifact, InMemoryFullText, InMemoryMetadata, InMemoryOutbox, InMemoryVector,
};
use storage_ports::{ArtifactPort, FullTextPort, MetadataPort, OutboxPort, VectorPort};
use storage_router::{Port, StorageRouter};
use ukma_adapter_filesystem::FilesystemArtifacts;
use ukma_adapter_sqlite::SqliteStore;
use ukma_contracts::{ScopeRef, StorageStatus};

pub use memory_domain::persistence::{AdapterProfileConfig, AdapterProfileKind};

/// The scope a profile reads and writes.
///
/// A process that builds two ports of the same profile (the worker keeps the
/// domain and the queue side by side) must scope them identically, or the queue
/// would live in a different partition from the data it maintains.
pub fn scope_of(config: &AdapterProfileConfig) -> ScopeRef {
    Composed::scope(config)
}

// -- extraction (ADR-065) ----------------------------------------------------

/// Why an extractor could not be built. Mirrors the registered error codes the
/// MCP surface reports, so a caller never has to translate.
pub type ExtractorBuildError = memory_extraction::ExtractionFailure;

/// Build the extraction service from the environment.
///
/// Fails closed: missing `UKMA_LLM_BASE_URL` / `UKMA_LLM_API_KEY` /
/// `UKMA_LLM_MODEL` is `MODEL_UNAVAILABLE`, and a build without a model adapter
/// says so instead of substituting a fake that answers nothing.
#[cfg(feature = "openai")]
pub fn extraction_service_from_env(
    config: memory_extraction::ExtractionConfig,
) -> Result<memory_extraction::ExtractionService, ExtractorBuildError> {
    use intelligence_core::llm_provider::OpenAiLlm;
    memory_extraction::ExtractionService::from_env(
        |settings| {
            std::sync::Arc::new(OpenAiLlm::new(
                &settings.base_url,
                &settings.api_key,
                &settings.model,
            ))
        },
        config,
    )
}

/// Build the extraction service from the environment.
#[cfg(not(feature = "openai"))]
pub fn extraction_service_from_env(
    _config: memory_extraction::ExtractionConfig,
) -> Result<memory_extraction::ExtractionService, ExtractorBuildError> {
    Err(ExtractorBuildError::ModelUnavailable {
        detail: "this build has no model adapter (enable the `openai` feature)".to_string(),
    })
}

/// A wired storage stack plus the facts a status surface must report.
pub struct Composed {
    /// The router every domain port resolves through.
    pub router: Arc<StorageRouter>,
    /// Stable profile token (`memory`, `sqlite`).
    pub profile: &'static str,
    /// Encryption state: `on`, `off`, or `unavailable` (ADR-069).
    pub encryption: &'static str,
    /// Honest non-fatal notes (e.g. non-durable profile).
    pub warnings: Vec<String>,
    /// Adapter ids serving the ports, in a stable order.
    pub adapters: Vec<String>,
}

impl Composed {
    /// The scope this composition persists under.
    pub fn scope(config: &AdapterProfileConfig) -> ScopeRef {
        ScopeRef {
            tenant_id: config.tenant_id.clone(),
            project_id: config.project_id.clone(),
            repo_id: None,
            workspace_id: None,
            agent_id: None,
            session_id: None,
        }
    }
}

/// Environment flag that makes a missing key a reported failure instead of a
/// silent fallback to plaintext.
const ENV_ENCRYPTION_REQUIRED: &str = "UKMA_ENCRYPTION_REQUIRED";

/// Report the at-rest encryption state honestly.
///
/// A key that cannot be used is `unavailable`, never `on`: claiming encryption
/// while writing plaintext is worse than admitting it is off.
pub fn encryption_state() -> (&'static str, Option<String>) {
    match ukma_crypto::Cipher::from_env() {
        Ok(Some(_)) => ("on", None),
        Ok(None) => {
            if required() {
                (
                    "unavailable",
                    Some("at-rest encryption is required but no key is configured".to_string()),
                )
            } else {
                ("off", None)
            }
        }
        Err(error) => (
            "unavailable",
            Some(format!("at-rest encryption is misconfigured: {error}")),
        ),
    }
}

fn required() -> bool {
    std::env::var(ENV_ENCRYPTION_REQUIRED)
        .map(|value| matches!(value.trim(), "1" | "true" | "yes"))
        .unwrap_or(false)
}

/// Build a storage router from a profile descriptor.
pub fn build(config: &AdapterProfileConfig) -> Result<Composed, String> {
    config.validate()?;
    let (state, note) = encryption_state();
    let note = note.into_iter().collect::<Vec<_>>();
    match &config.kind {
        AdapterProfileKind::Memory => {
            let router = StorageRouter::new(
                Arc::new(InMemoryGraphStore::new()),
                Arc::new(InMemoryMetadata::new()),
                Arc::new(InMemoryFullText::new()),
                Arc::new(InMemoryVector::new()),
                Arc::new(InMemoryArtifact::new()),
                Arc::new(InMemoryOutbox::new()),
            );
            Ok(Composed {
                router: Arc::new(router),
                profile: "memory",
                encryption: state,
                warnings: {
                    let mut warnings =
                        vec!["memory profile is not durable (tests/benchmarks only)".to_string()];
                    warnings.extend(note);
                    warnings
                },
                adapters: vec!["in-memory".to_string()],
            })
        }
        AdapterProfileKind::Sqlite { path } => {
            let sqlite = Arc::new(SqliteStore::open(path).map_err(|error| error.to_string())?);
            let artifact_root = artifact_root(path)?;
            let artifacts = Arc::new(
                FilesystemArtifacts::open(&artifact_root).map_err(|error| error.to_string())?,
            );
            let capabilities = vec![sqlite.capabilities(), artifacts.capabilities()];
            let metadata: Arc<dyn MetadataPort> = sqlite.clone() as Arc<dyn MetadataPort>;
            let fulltext: Arc<dyn FullTextPort> = sqlite.clone() as Arc<dyn FullTextPort>;
            let vector: Arc<dyn VectorPort> = sqlite.clone() as Arc<dyn VectorPort>;
            let outbox: Arc<dyn OutboxPort> = sqlite.clone() as Arc<dyn OutboxPort>;
            let artifact: Arc<dyn ArtifactPort> = artifacts.clone() as Arc<dyn ArtifactPort>;
            let router = StorageRouter::new(
                Arc::new(InMemoryGraphStore::new()),
                metadata,
                fulltext,
                vector,
                artifact,
                outbox,
            )
            .with_capabilities(capabilities);
            // S01 requires the ports the memory domain actually uses. The
            // artifact port is wired but not asserted here: the filesystem
            // adapter does not claim the canonical minimum profile (§40.5) and
            // memory persistence does not depend on it yet.
            router
                .assert_ready(&[Port::Metadata, Port::Outbox, Port::FullText, Port::Vector])
                .map_err(|error| error.to_string())?;
            Ok(Composed {
                router: Arc::new(router),
                profile: "sqlite",
                encryption: state,
                warnings: {
                    let mut warnings = vec![
                        "full-text and vector are in-memory projections rebuilt on restart"
                            .to_string(),
                    ];
                    warnings.extend(note);
                    warnings
                },
                adapters: vec!["sqlite".to_string(), "filesystem-artifacts".to_string()],
            })
        }
        AdapterProfileKind::Postgres { .. } => Err(
            "profile `postgres` (PostgreSQL + Qdrant + Neo4j) is declared but not built in this \
             binary; see ADR-061/ADR-062"
                .to_string(),
        ),
    }
}

static SHARED_PACKS: std::sync::OnceLock<Option<std::sync::Arc<ukma_pack::PackStore>>> =
    std::sync::OnceLock::new();

/// A durable pack store built from the configured profile (M9-S17-T9).
///
/// The pack store must not open the profile a second time (SQLite takes a
/// writer lock per file), so the router is built once and only the metadata
/// port is retained. `None` means no durable profile is configured: an
/// in-memory pack store is honest then, and the caller keeps it.
pub fn shared_pack_store_from_env() -> Option<std::sync::Arc<ukma_pack::PackStore>> {
    SHARED_PACKS
        .get_or_init(|| {
            let config = profile_from_env().ok()??;
            let composed = build(&config).ok()?;
            if composed.profile == "memory" {
                return None;
            }
            Some(std::sync::Arc::new(ukma_pack::PackStore::on(
                scope_of(&config),
                std::sync::Arc::clone(composed.router.metadata()),
            )))
        })
        .clone()
}

/// The wire-visible status of a composition (SYS-06).
pub fn storage_status(composed: &Composed) -> StorageStatus {
    StorageStatus {
        profile: composed.profile.to_string(),
        durable: composed.profile != "memory",
        encryption: composed.encryption.to_string(),
        adapters: composed.adapters.clone(),
        warnings: composed.warnings.clone(),
    }
}

/// Build a `MemoryService` restored from the profile's storage.
///
/// The returned service keeps the persistence backend attached, so `flush()`
/// writes the canonical state and `restore()` (already executed here) reloads it.
pub fn memory_service(config: &AdapterProfileConfig) -> Result<MemoryService, String> {
    let composed = build(config)?;
    memory_service_on(&composed, config)
}

/// Build a `MemoryService` on an already-composed router.
///
/// A process that needs both the domain and another port of the same storage
/// (the worker needs the metadata port for its queue) must not open the profile
/// twice: SQLite takes a writer lock per file.
pub fn memory_service_on(
    composed: &Composed,
    config: &AdapterProfileConfig,
) -> Result<MemoryService, String> {
    let scope = Composed::scope(config);
    // M9-S08-T9: seal every persisted value when a key is configured. A key
    // that is required but missing refuses to start rather than write
    // plaintext, because a silent fallback would be a false encryption claim.
    let mut metadata_backend =
        MetadataBackend::new(scope.clone(), Arc::clone(composed.router.metadata()));
    match ukma_crypto::Cipher::from_env() {
        Ok(Some(cipher)) => metadata_backend = metadata_backend.with_cipher(Arc::new(cipher)),
        Ok(None) if required() => {
            return Err(
                "UKMA_ENCRYPTION_REQUIRED is set but no encryption key is configured".to_string(),
            );
        }
        Ok(None) => {}
        Err(error) => {
            return Err(format!("at-rest encryption is misconfigured: {error}"));
        }
    }
    let backend: Arc<dyn PersistenceBackend> = Arc::new(metadata_backend);
    // ADR-066: the same durable outbox the router owns is where the domain
    // records its events, so a restart neither loses nor duplicates them.
    // ADR-064: the same durable artifact store is where archived turn bodies
    // are written before they are scrubbed from the live session.
    let service = MemoryService::new()
        .with_persistence(backend)
        .with_artifacts(Arc::clone(composed.router.artifact()))
        .with_outbox(Arc::clone(composed.router.outbox()), scope);
    service.restore().map_err(|error| error.to_string())?;
    Ok(service)
}

/// Profile selection from the environment.
///
/// - `UKMA_PROFILE` = `memory` (default) | `sqlite` | `postgres`
/// - `UKMA_DB_PATH` = SQLite file (required for `sqlite`)
/// - `UKMA_TENANT_ID` / `UKMA_PROJECT_ID` (default `default/default`)
pub fn profile_from_env() -> Result<Option<AdapterProfileConfig>, String> {
    let profile = std::env::var("UKMA_PROFILE").unwrap_or_default();
    if profile.is_empty() || profile == "memory" {
        return Ok(None);
    }
    let tenant_id = std::env::var("UKMA_TENANT_ID").unwrap_or_else(|_| "default".to_string());
    let project_id = std::env::var("UKMA_PROJECT_ID").unwrap_or_else(|_| "default".to_string());
    match profile.as_str() {
        "sqlite" => {
            let path = std::env::var("UKMA_DB_PATH").map_err(|_| {
                "UKMA_PROFILE=sqlite requires UKMA_DB_PATH=<file>.sqlite".to_string()
            })?;
            Ok(Some(AdapterProfileConfig {
                kind: AdapterProfileKind::Sqlite { path },
                tenant_id,
                project_id,
            }))
        }
        "postgres" => Ok(Some(AdapterProfileConfig {
            kind: AdapterProfileKind::Postgres {
                url: std::env::var("UKMA_PG_URL").unwrap_or_default(),
                qdrant_url: std::env::var("UKMA_QDRANT_URL").unwrap_or_default(),
            },
            tenant_id,
            project_id,
        })),
        other => Err(format!(
            "unknown UKMA_PROFILE `{other}`; expected memory|sqlite|postgres"
        )),
    }
}

struct SharedRuntime {
    memory: Arc<MemoryService>,
    status: StorageStatus,
}

static SHARED: OnceLock<SharedRuntime> = OnceLock::new();

fn shared() -> Result<Option<&'static SharedRuntime>, String> {
    if let Some(runtime) = SHARED.get() {
        return Ok(Some(runtime));
    }
    let Some(config) = profile_from_env()? else {
        return Ok(None);
    };
    let composed = build(&config)?;
    let status = storage_status(&composed);
    let scope = Composed::scope(&config);
    let backend: Arc<dyn PersistenceBackend> = Arc::new(MetadataBackend::new(
        scope.clone(),
        Arc::clone(composed.router.metadata()),
    ));
    let service = MemoryService::new()
        .with_persistence(backend)
        .with_artifacts(Arc::clone(composed.router.artifact()))
        .with_outbox(Arc::clone(composed.router.outbox()), scope);
    service.restore().map_err(|error| error.to_string())?;
    // A concurrent first call may have won the race; both runtimes are
    // equivalent, so prefer the installed one to keep a single writer owner.
    let installed = SHARED.get_or_init(|| SharedRuntime {
        memory: Arc::new(service),
        status,
    });
    Ok(Some(installed))
}

/// One `MemoryService` per process, built from `UKMA_PROFILE`.
///
/// Returning `None` means "no persistence configured" (development default).
/// An error is reported rather than silently falling back, so a misconfigured
/// deployment cannot lose data by accident.
pub fn shared_memory_from_env() -> Result<Option<Arc<MemoryService>>, String> {
    Ok(shared()?.map(|runtime| Arc::clone(&runtime.memory)))
}

/// The storage status of the process-wide runtime, when one is configured.
pub fn shared_storage_status_from_env() -> Result<Option<StorageStatus>, String> {
    Ok(shared()?.map(|runtime| runtime.status.clone()))
}

fn artifact_root(db_path: &str) -> Result<PathBuf, String> {
    let path = Path::new(db_path);
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("ukma");
    let root = parent.join(format!("{stem}.artifacts"));
    std::fs::create_dir_all(&root)
        .map_err(|error| format!("cannot create artifact root {}: {error}", root.display()))?;
    Ok(root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use memory_domain::domain::{
        DetailLevel, EpisodeInput, EpisodeOutcome, EpisodeType, MemoryQuery, SearchMemory,
        StoreEpisode,
    };
    use ukma_contracts::{Consistency, RequestContext};

    fn temp_db(name: &str) -> String {
        let dir = std::env::temp_dir().join(format!("ukma-s01-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir.join(format!("{name}.sqlite"))
            .to_string_lossy()
            .into_owned()
    }

    fn config(path: &str) -> AdapterProfileConfig {
        AdapterProfileConfig {
            kind: AdapterProfileKind::Sqlite {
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
            },
        }
    }

    /// M9-S01 acceptance: state survives a new service instance over the same file.
    #[test]
    fn sqlite_profile_restores_memory_across_instances() {
        let path = temp_db("restore");
        let _ = std::fs::remove_file(&path);
        let ctx = context();

        {
            let service = memory_service(&config(&path)).expect("first service");
            service
                .store_episode(&ctx, &episode())
                .expect("store episode");
            let written = service.flush().expect("flush");
            assert!(written > 0, "flush must persist at least one key");
        }

        let reopened = memory_service(&config(&path)).expect("second service");
        let page = reopened
            .search(&ctx, &query())
            .expect("search after restore");
        assert_eq!(page.items.len(), 1, "the episode must survive a restart");
    }

    /// The metadata port receives canonical keys and a *fresh connection* can
    /// read them back (the restart boundary, checked below the service).
    #[test]
    fn metadata_port_receives_item_keys() {
        let path = temp_db("keys");
        let _ = std::fs::remove_file(&path);
        let cfg = config(&path);
        let composed = build(&cfg).expect("build");
        let scope = Composed::scope(&cfg);
        let backend: Arc<dyn PersistenceBackend> = Arc::new(MetadataBackend::new(
            scope.clone(),
            Arc::clone(composed.router.metadata()),
        ));
        let service = MemoryService::new().with_persistence(backend);
        service
            .store_episode(&context(), &episode())
            .expect("store");
        assert!(service.flush().expect("flush") > 0);

        let (entries, _) = composed
            .router
            .metadata()
            .list(&scope, "mem/", 100, None)
            .expect("list");
        assert!(
            entries
                .iter()
                .any(|entry| entry.key.starts_with("mem/item/")),
            "the item key must be written"
        );

        drop(composed);
        let reopened = build(&cfg).expect("rebuild over the same file");
        let persistence = memory_domain::persistence::MemoryPersistence::new(scope);
        let loaded = persistence
            .load(reopened.router.metadata().as_ref())
            .expect("load")
            .expect("state exists");
        assert_eq!(loaded.items.len(), 1, "fresh connection must see the item");
    }

    #[test]
    fn memory_profile_is_not_durable_and_says_so() {
        let composed = build(&AdapterProfileConfig {
            kind: AdapterProfileKind::Memory,
            tenant_id: "t".into(),
            project_id: "p".into(),
        })
        .expect("memory profile builds");
        assert_eq!(composed.profile, "memory");
        assert!(!composed.warnings.is_empty());
    }

    #[test]
    fn postgres_profile_is_declared_unavailable() {
        let result = build(&AdapterProfileConfig {
            kind: AdapterProfileKind::Postgres {
                url: "postgres://x".into(),
                qdrant_url: "http://x".into(),
            },
            tenant_id: "t".into(),
            project_id: "p".into(),
        });
        let error = match result {
            Ok(_) => panic!("postgres must not silently degrade"),
            Err(error) => error,
        };
        assert!(error.contains("not built"), "got: {error}");
    }

    #[test]
    fn extraction_fails_closed_without_configuration() {
        for name in [
            memory_extraction::ENV_BASE_URL,
            memory_extraction::ENV_API_KEY,
            memory_extraction::ENV_MODEL,
        ] {
            std::env::remove_var(name);
        }
        let error = match extraction_service_from_env(memory_extraction::ExtractionConfig::default())
        {
            Ok(_) => panic!("an unconfigured build must not produce an extractor"),
            Err(error) => error,
        };
        assert_eq!(error.code(), "MODEL_UNAVAILABLE");
    }

    #[test]
    fn empty_tenant_is_rejected() {
        let result = build(&AdapterProfileConfig {
            kind: AdapterProfileKind::Memory,
            tenant_id: " ".into(),
            project_id: "p".into(),
        });
        let error = match result {
            Ok(_) => panic!("empty tenant must be refused"),
            Err(error) => error,
        };
        assert!(error.contains("tenant_id"));
    }
}
