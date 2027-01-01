//! Composition root for Phase 9 (M9-S01).
//!
//! This crate is the **only** place allowed to know which concrete adapters
//! exist. Domains and the gateway depend on ports; the CLI, the HTTP server and
//! the worker ask this crate for a wired runtime.
//!
//! Profiles (ADR-021 / ADR-057):
//! - `memory`  — in-process ports, not durable; tests and benchmarks only.
//! - `embedded` — single-host JSON canonical store (`EmbeddedStore`): Metadata/
//!   Outbox/FullText/Vector canonically, Graph via a development-grade file
//!   store. One authoritative writer, no cross-process safety; the reduced
//!   profile tier (build asserts the four canonical ports, not Graph).
//! - `sqlite`  — canonical metadata + outbox in SQLite (WAL, full sync) and
//!   content-addressed artifacts on the filesystem. Full-text, vector and the
//!   graph are **durable dedicated stores** in the same file (own tables, own
//!   connections, WAL + `busy_timeout` for cross-process writer safety); their
//!   search indexes are in-process copies loaded at open (brute-force vector
//!   scan — no ANN approximation).
//! - `postgres` — PostgreSQL (Metadata/Outbox/FullText/Graph) + Qdrant
//!   (Vector) over REST, filesystem artifacts; built with the `pgqdrant`
//!   feature (ADR-061/ADR-062). Without it the profile stays a fail-closed
//!   reachability probe.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use graph_engine::InMemoryGraphStore;
use memory_domain::persistence::{MetadataBackend, PersistenceBackend};
use memory_domain::service::MemoryService;
use storage_ports::testing::{
    InMemoryArtifact, InMemoryFullText, InMemoryMetadata, InMemoryOutbox, InMemoryVector,
};
use storage_ports::{ArtifactPort, FullTextPort, GraphPort, MetadataPort, OutboxPort, VectorPort};
use storage_router::{Port, StorageRouter};
use ukma_adapter_filesystem::FilesystemArtifacts;
use ukma_adapter_sqlite::SqliteStore;
use ukma_contracts::{ScopeRef, StorageStatus};

pub use memory_domain::persistence::{AdapterProfileConfig, AdapterProfileKind};

/// The process-wide LLM runtime (S11-S01, ADR-090).
pub mod llm;

/// The CJK analysis adapter for the domain's `CjkAnalyzer` port (FC-C4).
pub mod cjk;

/// The append-only LLM usage audit (ADR-090 follow-on).
pub mod usage;

/// The `embedded` single-host profile: its composition build, its post-save
/// durability decorator, and its tests (split out of the root so the root
/// stays a thin aggregator).
mod embedded;

/// The live-document persistence wiring: which profiles get a durable document
/// store and where it sits (split out of the root; re-exported below).
mod document_persistence;

pub use document_persistence::shared_document_persistence_from_env;

/// The deployment attachment family: the opt-in ports (reranker, embedder,
/// CJK analyser, LLM ports) wired onto the persistent service from the
/// unified configuration (split out of the root; re-exported below).
mod attach;

pub use attach::{
    attach_cjk_analyzer, attach_diacritic_fold, attach_embedder, attach_llm_ports, attach_reranker,
};

/// The process-wide shared runtime: one durable memory service (plus its
/// storage status and event outbox) per process (split out of the root;
/// re-exported below).
mod shared;

pub use shared::{
    shared_event_outbox_from_env, shared_memory_from_env, shared_storage_status_from_env,
    SharedEventOutbox,
};

/// Serializes every test in this crate that mutates the process-global
/// `UKMA_*` environment: `std::env` is shared across the harness's parallel
/// threads *and* across the test modules (lib, llm, usage), so per-module
/// locks cannot prevent a config-writing test in one module from leaking
/// `UKMA_USER_CONFIG` into a fail-closed test in another. One crate-wide
/// lock covers all of them.
#[cfg(test)]
pub(crate) static TEST_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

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

/// A durable-commit callback: flushes canonical state that the backing
/// adapter buffers in memory to stable storage. Returns a typed storage error
/// on failure. The embedded profile buffers writes and persists at
/// `EmbeddedStore::flush`; this hook is what makes a gateway mutation durable
/// without paying a full-snapshot rewrite per individual `put_cas`.
pub type PostSaveFlush = Arc<dyn Fn() -> storage_ports::PortResult<()> + Send + Sync>;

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
    /// Optional commit hook fired after a memory-persistence save batch.
    ///
    /// `None` for profiles whose port writes are already durable (sqlite,
    /// postgres, mysql commit per write). `Some` for the embedded profile,
    /// whose canonical adapter buffers writes in memory and only persists at
    /// `flush()`; [`memory_service_on`] wraps the persistence backend so the
    /// hook runs once per save batch, making each gateway mutation durable.
    pub post_save_flush: Option<PostSaveFlush>,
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

/// Report the at-rest encryption state honestly.
///
/// A key that cannot be used is `unavailable`, never `on`: claiming encryption
/// while writing plaintext is worse than admitting it is off.
pub fn encryption_state() -> (&'static str, Option<String>) {
    match cipher_from_config() {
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

/// The at-rest encryption key, resolved from the unified configuration
/// (ADR-105): the environment variable the `[encryption]` section names
/// (default `UKMA_ENCRYPTION_KEY`) wins over the file layer by reading the
/// live environment at use time. An unset (or empty) variable is "no key",
/// never an error — the `required` check decides what that state means.
fn cipher_from_config() -> Result<Option<ukma_crypto::Cipher>, ukma_crypto::CryptoError> {
    let config = ukma_config::load();
    let key = config.encryption.key_if_set();
    let key_id = config
        .encryption
        .key_id
        .value
        .clone()
        .filter(|value| !value.trim().is_empty());
    match (key, key_id) {
        (None, None) => Ok(None),
        (Some(key), Some(id)) => Ok(Some(ukma_crypto::Cipher::new(id, &key)?)),
        (Some(_), None) => Err(ukma_crypto::CryptoError::InvalidKey(
            "UKMA_ENCRYPTION_KEY_ID is required".to_string(),
        )),
        (None, Some(_)) => Err(ukma_crypto::CryptoError::InvalidKey(
            "UKMA_ENCRYPTION_KEY is required".to_string(),
        )),
    }
}

fn required() -> bool {
    ukma_config::load().encryption.required.value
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
                post_save_flush: None,
            })
        }
        AdapterProfileKind::Sqlite { path } => {
            let sqlite = Arc::new(SqliteStore::open(path).map_err(|error| error.to_string())?);
            let artifact_root = artifact_root(path)?;
            let artifacts = Arc::new(
                FilesystemArtifacts::open(&artifact_root).map_err(|error| error.to_string())?,
            );
            let metadata: Arc<dyn MetadataPort> = sqlite.clone() as Arc<dyn MetadataPort>;
            // Full-text, vector and the graph are dedicated durable stores in
            // the same file (own tables, own connections). The router gets
            // the dedicated stores directly; `SqliteStore` keeps its port
            // impls as a facade over the same stores.
            let fulltext: Arc<dyn FullTextPort> = sqlite.fulltext_store().clone();
            let vector: Arc<dyn VectorPort> = sqlite.vector_store().clone();
            let graph: Arc<dyn GraphPort> = sqlite.graph_store().clone();
            let outbox: Arc<dyn OutboxPort> = sqlite.clone() as Arc<dyn OutboxPort>;
            let artifact: Arc<dyn ArtifactPort> = artifacts.clone() as Arc<dyn ArtifactPort>;
            let probes: Vec<&dyn storage_ports::capabilities::CapabilityProbe> =
                vec![sqlite.as_ref(), artifacts.as_ref()];
            let router = StorageRouter::new(graph, metadata, fulltext, vector, artifact, outbox)
                .with_probes(&probes);
            // S01 requires the ports the memory domain actually uses. The
            // artifact port is wired but not asserted here: the filesystem
            // adapter does not claim the canonical minimum profile (§40.5) and
            // memory persistence does not depend on it yet. The graph port is
            // asserted: the sqlite adapter now serves it durably.
            router
                .assert_ready(&[
                    Port::Metadata,
                    Port::Outbox,
                    Port::FullText,
                    Port::Vector,
                    Port::Graph,
                ])
                .map_err(|error| error.to_string())?;
            Ok(Composed {
                router: Arc::new(router),
                profile: "sqlite",
                encryption: state,
                warnings: {
                    let mut warnings = vec![
                        "vector search runs a brute-force scan over the durable store (no ANN approximation); full-text search runs BM25 over the durable index"
                            .to_string(),
                    ];
                    warnings.extend(note);
                    warnings
                },
                adapters: vec!["sqlite".to_string(), "filesystem-artifacts".to_string()],
                post_save_flush: None,
            })
        }
        AdapterProfileKind::Embedded { path } => embedded::build(path, state, note),
        AdapterProfileKind::Postgres { url, qdrant_url } => {
            // The optional Neo4j graph add-on (profile.neo4j_url /
            // UKMA_NEO4J_URL). A stated add-on that this binary cannot serve
            // is a build-time refusal, checked before the service probes: an
            // operator's declared intent must not be masked by an unrelated
            // reachability error.
            let neo4j_url = ukma_config::load().profile.neo4j_url.value.clone();
            if !neo4j_url.trim().is_empty() {
                #[cfg(not(feature = "neo4jprofile"))]
                {
                    let _ = (url, qdrant_url);
                    return Err(
                        "profile `postgres` declares a Neo4j graph add-on (UKMA_NEO4J_URL or \
                         profile.neo4j_url) but the storage build is not wired with it in this \
                         binary; build with `--features pgqdrant,neo4jprofile` to attach the \
                         Neo4j graph adapter; see ADR-061/ADR-062"
                            .to_string(),
                    );
                }
            }
            // Fail closed (ADR-061/ADR-062): every service of the profile must
            // answer before one of them is handed to the stack. The probe
            // refuses with `CAPABILITY_UNAVAILABLE` naming the first service
            // that did not answer, in the order they are asked.
            if !probe_reachable(url, 5432) {
                return Err(capability_unavailable("postgres", "PostgreSQL", url));
            }
            if !probe_reachable(qdrant_url, 6333) {
                return Err(capability_unavailable("qdrant", "Qdrant", qdrant_url));
            }
            // Both services answered: with the `pgqdrant` feature the storage
            // build is wired — PostgreSQL serves Metadata/Outbox/FullText/Graph
            // and Qdrant serves Vector, over the canonical minimum profile the
            // memory domain asserts. Without the feature the build refuses
            // honestly instead of pretending the adapters exist.
            #[cfg(feature = "pgqdrant")]
            {
                let postgres = Arc::new(
                    ukma_adapter_postgres::PostgresStore::connect(url)
                        .map_err(|error| error.to_string())?,
                );
                let api_key = std::env::var("UKMA_QDRANT_API_KEY")
                    .ok()
                    .filter(|value| !value.trim().is_empty());
                let qdrant = Arc::new(
                    ukma_adapter_qdrant::QdrantStore::connect(qdrant_url, api_key)
                        .map_err(|error| error.to_string())?,
                );
                // The artifact port has no database owner in profile C; the
                // filesystem adapter serves it durably, as in the sqlite arm.
                let artifacts = Arc::new(
                    FilesystemArtifacts::open(pgqdrant_artifact_root()?)
                        .map_err(|error| error.to_string())?,
                );
                // The graph add-on: with `profile.neo4j_url` stated, Neo4j
                // serves the Graph port (the adapter's own probe runs inside
                // `connect`); otherwise the PostgreSQL graph tables do.
                let (graph, graph_adapters, graph_warnings): (
                    Arc<dyn GraphPort>,
                    Vec<String>,
                    Vec<String>,
                ) = if neo4j_url.trim().is_empty() {
                    (
                        Arc::clone(&postgres) as Arc<dyn GraphPort>,
                        Vec::new(),
                        Vec::new(),
                    )
                } else {
                    // The build-time refusal at the top of this arm guarantees
                    // that a stated Neo4j add-on never reaches here when the
                    // `neo4jprofile` feature is absent, so the branch below
                    // cannot compile against an adapter that is not a
                    // dependency of this build.
                    #[cfg(not(feature = "neo4jprofile"))]
                    unreachable!(
                        "a stated UKMA_NEO4J_URL is refused above when `neo4jprofile` is absent"
                    );
                    #[cfg(feature = "neo4jprofile")]
                    {
                        let user = std::env::var("UKMA_NEO4J_USER")
                            .unwrap_or_else(|_| "neo4j".to_string());
                        let password = std::env::var("UKMA_NEO4J_PASSWORD").unwrap_or_default();
                        let database = std::env::var("UKMA_NEO4J_DATABASE")
                            .unwrap_or_else(|_| "neo4j".to_string());
                        match ukma_adapter_neo4j::Neo4jStore::connect(
                            &neo4j_url, &user, &password, &database,
                        ) {
                            Ok(store) => (
                                Arc::new(store) as Arc<dyn GraphPort>,
                                vec!["neo4j".to_string()],
                                vec![
                                    "the graph port is served by Neo4j (add-on); the PostgreSQL \
                                 graph tables stay unused, so a postgres-only backup misses \
                                 graph data"
                                        .to_string(),
                                ],
                            ),
                            Err(error) => {
                                return Err(format!(
                                    "CAPABILITY_UNAVAILABLE: the `postgres` profile declares the \
                                 Neo4j graph add-on but it is unreachable (Neo4j at \
                                 {neo4j_url}); the adapter probe failed: {error}"
                                ));
                            }
                        }
                    }
                };
                let metadata: Arc<dyn MetadataPort> = postgres.clone();
                let fulltext: Arc<dyn FullTextPort> = postgres.clone();
                let vector: Arc<dyn VectorPort> = qdrant.clone();
                let outbox: Arc<dyn OutboxPort> = postgres.clone();
                let artifact: Arc<dyn ArtifactPort> = artifacts.clone() as Arc<dyn ArtifactPort>;
                let probes: Vec<&dyn storage_ports::capabilities::CapabilityProbe> =
                    vec![postgres.as_ref(), qdrant.as_ref()];
                let router =
                    StorageRouter::new(graph, metadata, fulltext, vector, artifact, outbox)
                        .with_probes(&probes);
                // The same canonical minimum the sqlite arm asserts (§40.5):
                // Metadata, Outbox, FullText, Vector and Graph must answer.
                router
                    .assert_ready(&[
                        Port::Metadata,
                        Port::Outbox,
                        Port::FullText,
                        Port::Vector,
                        Port::Graph,
                    ])
                    .map_err(|error| error.to_string())?;
                let mut warnings = vec![
                    "artifacts are filesystem-backed under the profile's artifact root; a \
                     postgres-only backup misses them"
                        .to_string(),
                ];
                warnings.extend(graph_warnings);
                warnings.extend(note);
                let mut adapters = vec!["postgres".to_string(), "qdrant".to_string()];
                adapters.extend(graph_adapters);
                adapters.push("filesystem-artifacts".to_string());
                Ok(Composed {
                    router: Arc::new(router),
                    profile: "postgres",
                    encryption: state,
                    warnings,
                    adapters,
                    post_save_flush: None,
                })
            }
            #[cfg(not(feature = "pgqdrant"))]
            {
                let _ = (url, qdrant_url);
                Err(
                    "profile `postgres` passed the reachability probes but the storage build \
                     is declared but not wired in this binary; build with `--features pgqdrant` \
                     to attach the PostgreSQL + Qdrant adapters; see ADR-061/ADR-062"
                        .to_string(),
                )
            }
        }
        AdapterProfileKind::Mysql { url } => {
            // Same fail-closed shape as `postgres`: the reachability probe
            // runs first, and the build then refuses honestly. With the
            // `mysqlprofile` feature the MySQL canonical adapter serves every
            // canonical port (Metadata/Outbox in SQL, native ngram full-text,
            // brute-force vector k-NN, and the graph tables), so the canonical
            // minimum the memory domain asserts is satisfied. Without the
            // feature the build refuses instead of pretending the adapter
            // exists.
            if !probe_reachable(url, 3306) {
                return Err(capability_unavailable("mysql", "MySQL", url));
            }
            #[cfg(feature = "mysqlprofile")]
            {
                let mysql = Arc::new(
                    ukma_adapter_mysql::MysqlStore::connect(url)
                        .map_err(|error| error.to_string())?,
                );
                let artifacts = Arc::new(
                    FilesystemArtifacts::open(mysql_artifact_root()?)
                        .map_err(|error| error.to_string())?,
                );

                let graph: Arc<dyn GraphPort> = mysql.clone();
                let metadata: Arc<dyn MetadataPort> = mysql.clone();
                let fulltext: Arc<dyn FullTextPort> = mysql.clone();
                let vector: Arc<dyn VectorPort> = mysql.clone();
                let outbox: Arc<dyn OutboxPort> = mysql.clone();
                let artifact: Arc<dyn ArtifactPort> = artifacts.clone() as Arc<dyn ArtifactPort>;
                let probes: Vec<&dyn storage_ports::capabilities::CapabilityProbe> =
                    vec![mysql.as_ref(), artifacts.as_ref()];
                let router =
                    StorageRouter::new(graph, metadata, fulltext, vector, artifact, outbox)
                        .with_probes(&probes);
                router
                    .assert_ready(&[
                        Port::Metadata,
                        Port::Outbox,
                        Port::FullText,
                        Port::Vector,
                        Port::Graph,
                    ])
                    .map_err(|error| error.to_string())?;
                let mut warnings = vec![
                    "the vector index is an exact brute-force k-NN computed in-process over the \
                     MySQL rows (no ANN approximation)"
                        .to_string(),
                    "artifacts are filesystem-backed under the profile's artifact root; a \
                     mysql-only backup misses them"
                        .to_string(),
                ];
                warnings.extend(note);
                Ok(Composed {
                    router: Arc::new(router),
                    profile: "mysql",
                    encryption: state,
                    warnings,
                    adapters: vec!["mysql".to_string(), "filesystem-artifacts".to_string()],
                    post_save_flush: None,
                })
            }
            #[cfg(not(feature = "mysqlprofile"))]
            {
                let _ = url;
                Err(
                    "profile `mysql` passed the reachability probe but the storage build is \
                     declared but not wired in this binary; build with `--features mysqlprofile` \
                     to attach the MySQL canonical adapter; see ADR-061/ADR-062"
                        .to_string(),
                )
            }
        }
    }
}

/// Probe a service URL (ADR-062): a TCP connect with a short deadline.
///
/// A URL that cannot even be parsed, or a connect that times out or is
/// refused, is unreachable; only an established connection counts.
fn probe_reachable(url: &str, default_port: u16) -> bool {
    if url.trim().is_empty() {
        return false;
    }
    let (host, port) = split_host_port(url, default_port);
    use std::net::ToSocketAddrs;
    let deadline = std::time::Duration::from_secs(2);
    let first = (host.as_str(), port)
        .to_socket_addrs()
        .map(|addrs| addrs.into_iter().next())
        .unwrap_or(None);
    match first {
        Some(socket_addr) => std::net::TcpStream::connect_timeout(&socket_addr, deadline).is_ok(),
        None => false,
    }
}

fn split_host_port(url: &str, default_port: u16) -> (String, u16) {
    let without_scheme = url.split_once("://").map(|(_, rest)| rest).unwrap_or(url);
    let hostport = without_scheme.split(['/', '?', '#']).next().unwrap_or("");
    // A URL may carry userinfo (`postgres://user:pass@host:5432/db`); the
    // probe addresses the host, so the credentials must be stripped or the
    // "host" would include them and never resolve.
    let hostport = hostport
        .rsplit_once('@')
        .map(|(_, host)| host)
        .unwrap_or(hostport);
    match hostport.rsplit_once(':') {
        Some((host, port)) => (
            host.to_string(),
            port.parse::<u16>().unwrap_or(default_port),
        ),
        None => (hostport.to_string(), default_port),
    }
}

fn capability_unavailable(service: &str, name: &str, target: &str) -> String {
    format!(
        "CAPABILITY_UNAVAILABLE: the `postgres` profile is declared but its services are \
         unreachable; the first unreachable service is {name} (`{service}`, at {target})"
    )
}

static SHARED_PACKS: std::sync::OnceLock<Option<std::sync::Arc<ukma_pack::PackStore>>> =
    std::sync::OnceLock::new();

/// A durable pack store built from the configured profile (M9-S17-T9).
///
/// The pack store must not open the profile a second time (SQLite takes a
/// writer lock per file), so the router is built once and only the metadata
/// port is retained. `None` means no durable profile is configured: an
/// in-memory pack store is honest then, and the caller keeps it. A
/// *malformed* profile is reported on stderr before the fallback (ADR-022:
/// a configuration failure must not silently degrade).
pub fn shared_pack_store_from_env() -> Option<std::sync::Arc<ukma_pack::PackStore>> {
    SHARED_PACKS
        .get_or_init(|| {
            let config = match profile_from_env() {
                Ok(Some(config)) => config,
                Ok(None) => return None,
                Err(message) => {
                    eprintln!("ukma-composition: ignoring malformed UKMA profile: {message}");
                    return None;
                }
            };
            let composed = match build(&config) {
                Ok(composed) => composed,
                Err(message) => {
                    eprintln!("ukma-composition: refusing profile build failure: {message}");
                    return None;
                }
            };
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
    // The gateway port seals upstream/API secrets at rest (INV-18) with the
    // same key material. Without this attachment every gateway secret write
    // fails closed (`GATEWAY_UNAVAILABLE`, INV-06) even with a configured key
    // (K5 browser test finding): the fail-closed message then names a key the
    // deployment *did* set, which is a lie about the deployment, not about the
    // environment.
    let mut gateway_encryption: Option<Arc<dyn memory_domain::service::AtRestEncryption>> = None;
    match cipher_from_config() {
        Ok(Some(cipher)) => {
            // One key, two owners: the persistence backend seals stored
            // values, the gateway port seals gateway secrets. `Cipher` is not
            // `Clone`; the resolved configuration is stable for the process,
            // so the gateway consumer loads its own instance. A second load
            // that no longer yields a key is a misconfiguration — named,
            // never a silent fallback to the unwired (fail-closed) state.
            let gateway_cipher = match cipher_from_config() {
                Ok(Some(cipher)) => cipher,
                Ok(None) => {
                    return Err(
                        "the encryption configuration changed between loads; refusing to start"
                            .to_string(),
                    );
                }
                Err(error) => {
                    return Err(format!("at-rest encryption is misconfigured: {error}"));
                }
            };
            metadata_backend = metadata_backend.with_cipher(Arc::new(cipher));
            gateway_encryption = Some(Arc::new(memory_domain::service::CipherEncryption::new(
                gateway_cipher,
            )));
        }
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
    let backend: Arc<dyn PersistenceBackend> = match composed.post_save_flush.clone() {
        Some(flush) => Arc::new(embedded::FlushAfterSaveBackend {
            inner: Arc::new(metadata_backend),
            flush,
        }),
        None => Arc::new(metadata_backend),
    };
    // ADR-066: the same durable outbox the router owns is where the domain
    // records its events, so a restart neither loses nor duplicates them.
    // ADR-064: the same durable artifact store is where archived turn bodies
    // are written before they are scrubbed from the live session.
    let mut service = MemoryService::new()
        .with_persistence(backend)
        .with_artifacts(Arc::clone(composed.router.artifact()))
        // ADR-080 INV-12: the namespace ops synchronise their vectors against
        // the profile's vector store (write re-embeds, move updates the uri,
        // remove deletes). Without this attachment every profile ran the
        // namespace ops with the sync silently skipped — the integration
        // tests always attached it, the composition root had forgotten to.
        .with_vector(Arc::clone(composed.router.vector()))
        .with_outbox(Arc::clone(composed.router.outbox()), scope);
    if let Some(port) = gateway_encryption {
        service = service.with_at_rest_encryption(port);
    }
    let config = ukma_config::load();
    let service = attach_llm_ports(
        service,
        llm::llm_runtime(),
        config
            .extraction
            .compile_model
            .value
            .as_deref()
            .is_some_and(|model| !model.trim().is_empty()),
    );
    let service = attach_cjk_analyzer(service)?;
    // ML-B7 (docs/UKMA_L0-L5_Multilingual_Plan.md): `[language] folding`
    // (default off) upgrades index and query tokenization together so an
    // accented document meets a plain query. Off keeps the historical tokens
    // exactly, so this is a pure opt-in.
    let service = attach_diacritic_fold(service);
    // ML-A6 (docs/UKMA_L0-L5_Multilingual_Plan.md): the in-process translation
    // cache — fed by `memory.review_extraction`'s accepted translations, so
    // `translation_cache_warm` is runnable in every composition build. The
    // cache is a derived projection: a put refusal never fails a review.
    let service = service.with_translation_cache(Arc::new(
        memory_domain::translation_cache::InMemoryTranslationCache::new(),
    ));
    let service = attach_reranker(service)?;
    let service = attach_embedder(service)?;
    service.restore().map_err(|error| error.to_string())?;
    Ok(service)
}

/// Profile selection from the unified configuration (ADR-105).
///
/// Resolution: environment (`UKMA_PROFILE`, `UKMA_DB_PATH`, `UKMA_TENANT_ID`,
/// `UKMA_PROJECT_ID`, `UKMA_PG_URL`, `UKMA_QDRANT_URL`) > the
/// `[profile]` section of `<cwd>/.ukma/ukma.json` / `~/.ukma/ukma.json` >
/// the built-in defaults (`default`/`default` ids; empty kind).
///
/// An unset profile resolves to `None` — the library wiring stays
/// hermetic so test suites (which never run a binary's `main`) keep their
/// isolation even under workspace-wide feature unification. The *factory*
/// default (durable `sqlite`) is applied by the deployment entry points via
/// [`apply_factory_storage_default`], never here.
pub fn profile_from_env() -> Result<Option<AdapterProfileConfig>, String> {
    let config = ukma_config::load();
    let kind = config.profile.kind.value.clone();
    if kind.is_empty() || kind == "memory" {
        return Ok(None);
    }
    let tenant_id = config.profile.tenant_id.value.clone();
    let project_id = config.profile.project_id.value.clone();
    match kind.as_str() {
        "sqlite" => {
            let path = config.profile.db_path.value.clone();
            if path.trim().is_empty() {
                return Err("profile `sqlite` requires the SQLite file path (UKMA_DB_PATH or [profile] db_path)".to_string());
            }
            Ok(Some(AdapterProfileConfig {
                kind: AdapterProfileKind::Sqlite { path },
                tenant_id,
                project_id,
            }))
        }
        "embedded" => {
            let path = config.profile.db_path.value.clone();
            if path.trim().is_empty() {
                return Err("profile `embedded` requires the JSON store path (UKMA_DB_PATH or [profile] db_path)".to_string());
            }
            Ok(Some(AdapterProfileConfig {
                kind: AdapterProfileKind::Embedded { path },
                tenant_id,
                project_id,
            }))
        }
        "postgres" => Ok(Some(AdapterProfileConfig {
            kind: AdapterProfileKind::Postgres {
                url: config.profile.postgres_url.value.clone(),
                qdrant_url: config.profile.qdrant_url.value.clone(),
            },
            tenant_id,
            project_id,
        })),
        "mysql" => {
            let url = config.profile.mysql_url.value.clone();
            if url.trim().is_empty() {
                return Err(
                    "profile `mysql` requires the MySQL DSN (UKMA_MYSQL_URL or profile.mysql_url)"
                        .to_string(),
                );
            }
            Ok(Some(AdapterProfileConfig {
                kind: AdapterProfileKind::Mysql { url },
                tenant_id,
                project_id,
            }))
        }
        other => Err(format!(
            "unknown UKMA_PROFILE `{other}`; expected memory|embedded|sqlite|postgres|mysql"
        )),
    }
}

/// The factory-default SQLite location: `<cwd>/.ukma/ukma.sqlite`.
///
/// `.ukma/` is the project's tool directory (the one `ukma init` creates and
/// `uninit` removes); it is created here when absent because the default must
/// work before `ukma init` has run. A user-supplied `UKMA_DB_PATH` keeps the
/// strict behavior: a missing parent directory is an error, never a silent
/// `mkdir -p` that would mask a typo.
pub fn default_sqlite_path() -> Result<String, String> {
    let cwd = std::env::current_dir().map_err(|error| {
        format!("cannot resolve the working directory for the default UKMA_DB_PATH: {error}")
    })?;
    let dir = cwd.join(".ukma");
    std::fs::create_dir_all(&dir)
        .map_err(|error| format!("cannot create {}: {error}", dir.display()))?;
    Ok(dir.join("ukma.sqlite").to_string_lossy().into_owned())
}

/// Apply the factory storage default at a deployment entry point.
///
/// When the environment states no profile, the shipped binaries run the
/// durable `sqlite` profile: `UKMA_PROFILE=sqlite` is set, and
/// `UKMA_DB_PATH` is filled with [`default_sqlite_path`] unless the operator
/// already named one. `UKMA_PROFILE=memory` remains the explicit opt-out
/// (tests and benchmarks), and an operator-stated profile is never
/// overwritten.
///
/// This lives here — called from each binary's `main` — so the factory
/// default reaches every deployment surface (MCP stdio, HTTP, hooks, worker)
/// through the existing environment-driven wiring, while library-level test
/// suites (which never run `main`) stay hermetic.
///
/// A profile stated in *any* layer (environment or config file, per ADR-105)
/// is never overwritten: an operator who pinned `kind = "memory"` in
/// `ukma.json` keeps the hermetic opt-out even though no environment
/// variable names a profile.
pub fn apply_factory_storage_default() {
    let config = ukma_config::load();
    if !config.profile.kind.value.trim().is_empty() {
        return;
    }
    std::env::set_var("UKMA_PROFILE", "sqlite");
    if config.profile.db_path.value.trim().is_empty() {
        match default_sqlite_path() {
            Ok(path) => std::env::set_var("UKMA_DB_PATH", path),
            Err(error) => {
                // Loud, not silent: without a resolvable path the sqlite
                // profile refuses below (`profile sqlite requires the
                // SQLite file path`), so a deployment cannot accidentally
                // fall back to in-memory and lose data.
                eprintln!("ukma: {error}");
            }
        }
    }
}

/// Profile-C startup probe (ADR-061/ADR-062): fail closed before the stack
/// is handed to the domains.
///
/// The services are asked in the order the stack needs them — PostgreSQL
/// first, Qdrant second — and the refusal names the *first* service that
/// did not answer. A missing DSN is an unreachable PostgreSQL; there is no
/// silent fallback to an in-memory profile.
pub fn profile_c_probe(dsn: Option<&str>, qdrant_url: Option<&str>) -> Result<(), String> {
    let dsn = dsn
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_default();
    if dsn.is_empty() || !probe_reachable(dsn, 5432) {
        return Err(capability_unavailable(
            "postgres",
            "PostgreSQL",
            if dsn.is_empty() {
                "(no DSN configured)"
            } else {
                dsn
            },
        ));
    }
    let qdrant = qdrant_url
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_default();
    if qdrant.is_empty() || !probe_reachable(qdrant, 6333) {
        return Err(capability_unavailable(
            "qdrant",
            "Qdrant",
            if qdrant.is_empty() {
                "(no url configured)"
            } else {
                qdrant
            },
        ));
    }
    Err(
        "profile C passed the reachability probes but the storage build is declared but \
         not wired in this binary; see ADR-061/ADR-062"
            .to_string(),
    )
}

pub(crate) fn artifact_root(db_path: &str) -> Result<PathBuf, String> {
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

/// The artifact root for the PostgreSQL + Qdrant profile: the project tool
/// directory's `ukma-postgres.artifacts` (the DSN carries no filesystem path,
/// so the root cannot be derived from it the way the sqlite arm derives one).
/// Created here because the port must be usable before any init step ran.
#[cfg(feature = "pgqdrant")]
fn pgqdrant_artifact_root() -> Result<PathBuf, String> {
    let dir = std::env::current_dir()
        .map_err(|error| format!("cannot resolve the working directory: {error}"))?
        .join(".ukma");
    let root = dir.join("ukma-postgres.artifacts");
    std::fs::create_dir_all(&root)
        .map_err(|error| format!("cannot create artifact root {}: {error}", root.display()))?;
    Ok(root)
}

/// The artifact root for the MySQL profile: the project tool directory's
/// `ukma-mysql.artifacts` (same reasoning as the PostgreSQL arm — the DSN
/// carries no filesystem path).
#[cfg(feature = "mysqlprofile")]
fn mysql_artifact_root() -> Result<PathBuf, String> {
    let dir = std::env::current_dir()
        .map_err(|error| format!("cannot resolve the working directory: {error}"))?
        .join(".ukma");
    let root = dir.join("ukma-mysql.artifacts");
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
                tenant_wide: false,
            },
        }
    }

    /// The sqlite profile's dedicated stores (graph, vector, full-text)
    /// are durable: a write survives rebuilding the whole service from
    /// the same file. (Before the dedicated stores existed, the graph
    /// port was in-memory and this test would see nothing on rebuild.)
    #[test]
    fn sqlite_profile_restores_dedicated_stores_across_rebuilds() {
        use graph_engine::ids::{DeterministicIdGenerator, IdGenerator, IdKind};
        use graph_engine::store::ScopeKey;
        use graph_engine::types::{GraphNode, NodeType, PropertyMap};
        use storage_ports::{EmbeddingProfile, FullTextDoc, Metric, VectorItem};

        let path = temp_db("dedicated");
        let _ = std::fs::remove_file(&path);
        let config = config(&path);
        let scope = Composed::scope(&config);
        let gscope = ScopeKey::new(&scope.tenant_id, &scope.project_id);

        // First build: write through the router's ports.
        {
            let composed = build(&config).expect("first build");
            let node = GraphNode::new(
                DeterministicIdGenerator::default().next(IdKind::Node),
                NodeType::CodeFile,
                PropertyMap::new().with("name", "engine.rs"),
            );
            composed
                .router
                .graph()
                .put_node(&gscope, &node)
                .expect("graph write");
            composed
                .router
                .vector()
                .declare_profile(
                    &scope,
                    &EmbeddingProfile {
                        profile_id: "bge-m3".into(),
                        model_id: "bge-m3".into(),
                        model_revision: "1".into(),
                        dimension: 2,
                        metric: Metric::Cosine,
                        normalization: "l2".into(),
                    },
                )
                .expect("profile declared");
            composed
                .router
                .vector()
                .upsert(
                    &scope,
                    "bge-m3",
                    &[VectorItem {
                        id: "a".into(),
                        revision: "r1".into(),
                        vector: vec![1.0, 0.0],
                        metadata: std::collections::BTreeMap::new(),
                    }],
                )
                .expect("vector write");
            composed
                .router
                .fulltext()
                .index(
                    &scope,
                    "icu-v1",
                    &FullTextDoc {
                        id: "d1".into(),
                        revision: "r1".into(),
                        fields: std::collections::BTreeMap::from([(
                            "content".to_string(),
                            "the build uses sqlite wal".to_string(),
                        )]),
                    },
                )
                .expect("full-text write");
        }

        // Second build from the same file: everything is still there.
        let composed = build(&config).expect("second build");
        assert_eq!(
            composed.router.graph().node_ids(&gscope).unwrap().len(),
            1,
            "the graph node must survive a rebuild"
        );
        let hits = composed
            .router
            .vector()
            .search(&scope, "bge-m3", &[1.0, 0.0], 5, None)
            .expect("vector search");
        assert_eq!(hits.len(), 1, "the vector must survive a rebuild");
        let hits = composed
            .router
            .fulltext()
            .search(&scope, "icu-v1", Some("content"), "wal", 5)
            .expect("full-text search");
        assert_eq!(
            hits.len(),
            1,
            "the full-text document must survive a rebuild"
        );
    }

    /// M9-S01 acceptance: state survives a new service instance over the same file.
    #[test]
    fn sqlite_profile_restores_memory_across_instances() {
        // The embedder opt-in tests set `UKMA_EMBED_MODEL` in this process; a
        // service built while one of them runs would see a stated model it
        // never asked for (it then fails on a missing `onnx` feature). The
        // crate-wide env lock keeps the reading order deterministic.
        let _guard = lock_env_tests();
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

    /// ADR-080 INV-12: the composition root attaches the profile's vector
    /// store, so a namespace write synchronises its derived vector into the
    /// very store the router serves. The integration tests always attached the
    /// port by hand; the root had forgotten to, leaving every deployed profile
    /// running the namespace ops with the sync silently skipped.
    #[test]
    fn namespace_write_syncs_the_profile_vector_store() {
        use memory_domain::domain::{NamespaceRef, NamespaceWrite};

        // See `sqlite_profile_restores_memory_across_instances`.
        let _guard = lock_env_tests();
        let path = temp_db("ns-vector");
        let _ = std::fs::remove_file(&path);
        let config = config(&path);
        let composed = build(&config).expect("build");
        let service = memory_service_on(&composed, &config).expect("service");

        let mut ctx = context();
        ctx.scopes.push("namespace:write".into());
        service
            .namespace_write(
                &ctx,
                &NamespaceWrite {
                    resource: NamespaceRef {
                        path: "ukma://t1/p1/memory/entity-1".into(),
                        domain: "memory".into(),
                        entity_id: "entity-1".into(),
                    },
                    content_ref: "ukma://t1/p1/memory/entity-1/r1".into(),
                    expected_etag: None,
                },
            )
            .expect("namespace write");

        // The derived vector landed in the profile's vector store, declared on
        // demand under the request's scope (the same scope the write used).
        let profile = composed
            .router
            .vector()
            .profile(&ctx.scope, "namespace")
            .expect("profile read")
            .expect("the write must declare the namespace profile");
        assert_eq!(profile.dimension, 8);
        let hits = composed
            .router
            .vector()
            .search(&ctx.scope, "namespace", &[0.0; 8], 1, None)
            .expect("search");
        assert_eq!(hits.len(), 1, "the derived vector must be synchronised");
    }

    /// S11-S01: an unwired runtime leaves the service exactly as the domain
    /// defines it — the heuristic planner and the deterministic compiler.
    #[test]
    fn attach_llm_ports_is_a_noop_when_unwired() {
        let service = MemoryService::new();
        let ctx = context();
        service
            .store_episode(&ctx, &episode())
            .expect("store episode");
        let runtime = llm::LlmRuntime::default();
        assert!(!runtime.is_wired());
        let attached = attach_llm_ports(service, &runtime, false);

        // The heuristic planner still plans a recall request.
        let plan = attached
            .planner()
            .plan("what is the deployment procedure for service X");
        assert!(!plan.is_empty(), "the heuristic plan must survive");
        assert!(plan.skipped_reason.is_none());

        // The compiler is still deterministic: the model's narrative is absent.
        const NARRATIVE: &str = "A narrative authored by the model over the cited sources.";
        let view = attached
            .compile_context(
                &ctx,
                &memory_domain::domain::CompileContext {
                    kind: "daily_report".into(),
                    since: None,
                    max_items: None,
                },
            )
            .expect("compile");
        assert!(!view.markdown.contains(NARRATIVE));
    }

    /// S11-S01: a wired runtime swaps in the model-backed planner — the model's
    /// skip plan reaches the caller (the heuristic would have planned a lookup).
    #[test]
    fn attach_llm_ports_wires_the_planner_when_configured() {
        let service = MemoryService::new();
        let runtime = llm::LlmRuntime::with_provider(Arc::new(
            intelligence_core::llm_provider::NullLlm::new(r#"{"intent":"chit_chat","queries":[]}"#),
        ));
        assert!(runtime.is_wired());
        let attached = attach_llm_ports(service, &runtime, false);
        let plan = attached
            .planner()
            .plan("what is the deployment procedure for service X");
        assert!(plan.is_empty(), "the model's skip plan must win");
        assert!(plan.skipped_reason.is_some());
    }

    /// S11-S01: the model-based compilation arm is behind an explicit flag —
    /// without it, a wired runtime still compiles deterministically.
    #[test]
    fn attach_llm_ports_keeps_compilation_deterministic_without_the_flag() {
        const NARRATIVE: &str = "A narrative authored by the model over the cited sources.";
        let service = MemoryService::new();
        let ctx = context();
        service
            .store_episode(&ctx, &episode())
            .expect("store episode");
        let runtime = llm::LlmRuntime::with_provider(Arc::new(
            intelligence_core::llm_provider::NullLlm::new(NARRATIVE),
        ));
        let attached = attach_llm_ports(service, &runtime, false);
        let view = attached
            .compile_context(
                &ctx,
                &memory_domain::domain::CompileContext {
                    kind: "daily_report".into(),
                    since: None,
                    max_items: None,
                },
            )
            .expect("compile");
        assert!(
            !view.markdown.contains(NARRATIVE),
            "without the flag the deterministic body must be served"
        );
    }

    /// S11-S01: a wired runtime with the explicit flag swaps in the LLM
    /// narrative author — the model's answer (≥ 40 chars) is served where the
    /// deterministic body used to be.
    #[test]
    fn attach_llm_ports_wires_the_compile_author_when_configured() {
        const NARRATIVE: &str = "A narrative authored by the model over the cited sources.";
        let service = MemoryService::new();
        let ctx = context();
        service
            .store_episode(&ctx, &episode())
            .expect("store episode");
        let runtime = llm::LlmRuntime::with_provider(Arc::new(
            intelligence_core::llm_provider::NullLlm::new(NARRATIVE),
        ));
        let attached = attach_llm_ports(service, &runtime, true);
        let view = attached
            .compile_context(
                &ctx,
                &memory_domain::domain::CompileContext {
                    kind: "daily_report".into(),
                    since: None,
                    max_items: None,
                },
            )
            .expect("compile");
        assert!(
            view.markdown.contains(NARRATIVE),
            "the authored narrative must be served"
        );
    }

    /// The metadata port receives canonical keys and a *fresh connection* can
    /// read them back (the restart boundary, checked below the service).
    /// FC-C4 end-to-end: with the dictionary analyser attached, a Chinese
    /// episode is stored and retrieved through the real search path; the
    /// default (no analyser) service keeps working at character granularity.
    #[test]
    fn the_cjk_analyzer_wires_into_service_retrieval_end_to_end() {
        let ctx = context();
        let chinese = || StoreEpisode {
            input: EpisodeInput {
                session_id: "s1".into(),
                agent_id: "a1".into(),
                agent_depth: 0,
                episode_type: EpisodeType::ConversationTurn,
                summary: "使用者偏好影片學習方式".into(),
                full_text_ref: None,
                key_facts: vec!["影片學習".into()],
                outcome: EpisodeOutcome::Success,
                source_refs: Vec::new(),
                importance_score: 0.8,
                language: "zh-Hant".into(),
                evidence: Vec::new(),
            },
        };
        let word_query = || SearchMemory {
            query: MemoryQuery {
                query: "學習方式".into(),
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
        };

        let analyzed =
            MemoryService::new().with_cjk_analyzer(Arc::new(cjk::JiebaCjkAnalyzer::new()));
        analyzed.store_episode(&ctx, &chinese()).expect("store");
        let page = analyzed.search(&ctx, &word_query()).expect("search");
        assert_eq!(
            page.items.len(),
            1,
            "the word-level query retrieves the episode"
        );

        // The default service is unchanged: the same query still retrieves at
        // character granularity (no regression for existing deployments).
        let plain = MemoryService::new();
        plain.store_episode(&ctx, &chinese()).expect("store");
        let page = plain.search(&ctx, &word_query()).expect("search");
        assert_eq!(page.items.len(), 1, "the default path must not regress");
    }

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
    fn postgres_profile_fails_closed_naming_the_first_unreachable_service() {
        // `build` reads `UKMA_NEO4J_URL` from the environment (the add-on
        // check), so this test must not interleave with the env-touching
        // tests: hold the same lock they do.
        let _guard = lock_env_tests();
        let result = build(&AdapterProfileConfig {
            kind: AdapterProfileKind::Postgres {
                url: "postgres://127.0.0.1:1/x".into(),
                qdrant_url: "http://127.0.0.1:1".into(),
            },
            tenant_id: "t".into(),
            project_id: "p".into(),
        });
        let error = match result {
            Ok(_) => panic!("postgres must not silently degrade"),
            Err(error) => error,
        };
        assert!(
            error.contains("CAPABILITY_UNAVAILABLE"),
            "the registered code must be in the refusal: {error}"
        );
        assert!(
            error.contains("PostgreSQL"),
            "the first unreachable service is named: {error}"
        );
    }

    /// A live PostgreSQL (a local listener) plus a dead Qdrant: the probe
    /// must get past postgres and name qdrant instead.
    #[test]
    fn postgres_profile_names_qdrant_when_only_qdrant_is_unreachable() {
        // Same environment dependency as the sibling above (`build` reads
        // `UKMA_NEO4J_URL`): hold the env lock.
        let _guard = lock_env_tests();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listener binds");
        let port = listener.local_addr().expect("listener addr").port();
        let result = build(&AdapterProfileConfig {
            kind: AdapterProfileKind::Postgres {
                url: format!("postgres://127.0.0.1:{port}/x"),
                qdrant_url: "http://127.0.0.1:1".into(),
            },
            tenant_id: "t".into(),
            project_id: "p".into(),
        });
        let error = match result {
            Ok(_) => panic!("postgres must not silently degrade"),
            Err(error) => error,
        };
        assert!(
            error.contains("Qdrant"),
            "with postgres answering, the refusal names qdrant: {error}"
        );
    }

    #[test]
    fn profile_c_probe_fails_closed_when_nothing_is_configured() {
        let error = match profile_c_probe(None, None) {
            Ok(()) => panic!("an unconfigured profile C must refuse"),
            Err(error) => error,
        };
        assert!(
            error.contains("CAPABILITY_UNAVAILABLE"),
            "the registered code must be in the refusal: {error}"
        );
        assert!(
            error.contains("PostgreSQL"),
            "the first service, postgres, is named: {error}"
        );
    }

    #[test]
    fn profile_c_probe_names_postgres_when_the_dsn_is_unreachable() {
        let error =
            match profile_c_probe(Some("postgres://127.0.0.1:1/x"), Some("http://127.0.0.1:1")) {
                Ok(()) => panic!("an unreachable dsn must refuse"),
                Err(error) => error,
            };
        assert!(
            error.contains("PostgreSQL"),
            "the dsn service is named first: {error}"
        );
    }

    #[test]
    fn the_probe_host_parsing_strips_url_userinfo_and_ports() {
        // A DSN carrying credentials must probe the host, never the
        // `user@host` token (DNS would never resolve it).
        assert_eq!(
            split_host_port("postgres://ukma:secret@db.example.com:5432/ukma", 5432),
            ("db.example.com".to_string(), 5432)
        );
        assert_eq!(
            split_host_port("http://127.0.0.1:6333", 6333),
            ("127.0.0.1".to_string(), 6333)
        );
        // A userinfo-only password containing '@' still resolves the last
        // '@' as the credentials/host boundary (URL semantics).
        assert_eq!(
            split_host_port("postgres://u:p@ss@localhost/db", 5432),
            ("localhost".to_string(), 5432)
        );
    }

    #[test]
    fn profile_c_probe_names_qdrant_when_only_qdrant_is_unreachable() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listener binds");
        let port = listener.local_addr().expect("listener addr").port();
        let error = match profile_c_probe(
            Some(&format!("postgres://127.0.0.1:{port}/x")),
            Some("http://127.0.0.1:1"),
        ) {
            Ok(()) => panic!("an unreachable qdrant must refuse"),
            Err(error) => error,
        };
        assert!(
            error.contains("Qdrant"),
            "with the dsn answering, the refusal names qdrant: {error}"
        );
        assert!(error.contains("CAPABILITY_UNAVAILABLE"), "got: {error}");
    }

    #[test]
    fn extraction_fails_closed_without_configuration() {
        let _guard = lock_env_tests();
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

    /// Locks the crate-wide env lock (see `TEST_ENV_LOCK`).
    fn lock_env_tests() -> std::sync::MutexGuard<'static, ()> {
        super::TEST_ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    #[test]
    fn unset_profile_resolves_to_no_persistence_for_library_callers() {
        // The library wiring stays hermetic: an unset `UKMA_PROFILE` is
        // `None`, so test suites keep isolation even when the `profiles`
        // feature is unified on by a sibling workspace member. The factory
        // default (sqlite) is applied by binary entry points via
        // `apply_factory_storage_default`, never here.
        let _guard = lock_env_tests();
        std::env::set_var("UKMA_PROFILE", "");
        std::env::remove_var("UKMA_DB_PATH");
        assert!(
            profile_from_env().expect("unset must resolve").is_none(),
            "an unset UKMA_PROFILE must resolve to no profile (library-hermetic)"
        );
    }

    #[test]
    fn explicit_memory_profile_opts_out_of_persistence() {
        // `UKMA_PROFILE=memory` remains the honest opt-out for tests and
        // benchmarks: `None` means "no persistence configured".
        let _guard = lock_env_tests();
        std::env::set_var("UKMA_PROFILE", "memory");
        std::env::remove_var("UKMA_DB_PATH");
        assert!(
            profile_from_env().expect("memory must resolve").is_none(),
            "UKMA_PROFILE=memory must resolve to the in-memory profile"
        );
    }

    #[test]
    fn mysql_profile_requires_a_dsn_and_resolves_when_given_one() {
        let _guard = lock_env_tests();
        // (a) A stated mysql profile without a DSN is a named refusal, never
        // a silent fallback (the sqlite arm's rule, mirrored).
        std::env::set_var("UKMA_PROFILE", "mysql");
        std::env::remove_var("UKMA_MYSQL_URL");
        let missing = profile_from_env().expect_err("mysql without a DSN must be refused");
        assert!(
            missing.contains("mysql"),
            "the refusal must name the profile, got: {missing}"
        );
        // (b) With the DSN set, the profile resolves to the Mysql kind.
        std::env::set_var("UKMA_MYSQL_URL", "mysql://root@127.0.0.1:3306/ukma_test");
        let config = profile_from_env()
            .expect("mysql must resolve")
            .expect("mysql is a profile");
        match &config.kind {
            AdapterProfileKind::Mysql { url } => assert_eq!(
                url, "mysql://root@127.0.0.1:3306/ukma_test",
                "the DSN must come from UKMA_MYSQL_URL"
            ),
            other => panic!("expected the Mysql kind, got {other:?}"),
        }
        std::env::remove_var("UKMA_MYSQL_URL");
    }

    #[test]
    fn the_mysql_build_arm_fails_closed_on_an_unreachable_server() {
        // ADR-062: the reachability probe runs before any storage is handed
        // to the stack; a refused connect on a closed local port is the
        // hermetic stand-in for a downed server.
        let config = AdapterProfileConfig {
            kind: AdapterProfileKind::Mysql {
                url: "mysql://root@127.0.0.1:1/ukma_test".to_string(),
            },
            tenant_id: "tenant-a".into(),
            project_id: "proj-1".into(),
        };
        let error = match build(&config) {
            Err(error) => error,
            Ok(_) => panic!("an unreachable MySQL must be refused"),
        };
        assert!(
            error.contains("mysql") || error.contains("MySQL"),
            "the refusal must name the service, got: {error}"
        );
    }

    #[test]
    fn an_unknown_profile_kind_names_every_accepted_value() {
        let _guard = lock_env_tests();
        std::env::set_var("UKMA_PROFILE", "oracle");
        std::env::remove_var("UKMA_DB_PATH");
        std::env::remove_var("UKMA_MYSQL_URL");
        let error = profile_from_env().expect_err("an unknown kind must be refused");
        assert!(
            error.contains("memory|embedded|sqlite|postgres|mysql"),
            "the refusal must list every accepted kind, got: {error}"
        );
    }

    #[test]
    fn a_declared_neo4j_add_on_is_refused_before_the_service_probes() {
        let _guard = lock_env_tests();
        std::env::set_var("UKMA_NEO4J_URL", "http://127.0.0.1:7474");
        // The refusal is a build-time fact, not a reachability fact: it must
        // fire even when every service address is dead.
        let outcome = build(&AdapterProfileConfig {
            kind: AdapterProfileKind::Postgres {
                url: "postgres://127.0.0.1:1/x".into(),
                qdrant_url: "http://127.0.0.1:1".into(),
            },
            tenant_id: "t1".into(),
            project_id: "p1".into(),
        });
        std::env::remove_var("UKMA_NEO4J_URL");
        #[cfg(not(feature = "neo4jprofile"))]
        {
            let error = match outcome {
                Ok(_) => panic!("a declared add-on the binary cannot serve must be refused"),
                Err(error) => error,
            };
            assert!(
                error.contains("Neo4j graph add-on"),
                "the refusal names the add-on: {error}"
            );
            assert!(
                error.contains("neo4jprofile"),
                "the refusal names the feature that wires it: {error}"
            );
        }
        #[cfg(feature = "neo4jprofile")]
        {
            // The build is wired, so the add-on is now probed like any other
            // service: the dead address must be named, fail closed.
            let error = match outcome {
                Ok(_) => panic!("an unreachable add-on must be refused"),
                Err(error) => error,
            };
            assert!(
                error.contains("CAPABILITY_UNAVAILABLE"),
                "the wired build probes the add-on and refuses: {error}"
            );
        }
    }

    #[test]
    fn default_sqlite_path_is_project_local_under_dot_ukma() {
        // The factory default location: <cwd>/.ukma/ukma.sqlite, with the
        // tool directory created because the default must work before
        // `ukma init` has run.
        let path = default_sqlite_path().expect("the default path resolves");
        let normalized = path.replace('\\', "/");
        assert!(
            normalized.ends_with(".ukma/ukma.sqlite"),
            "default path must be <cwd>/.ukma/ukma.sqlite, got {path}"
        );
    }

    #[test]
    fn factory_default_injects_sqlite_without_overriding_a_stated_profile() {
        let _guard = lock_env_tests();
        // (a) An operator-stated profile is never overwritten.
        std::env::set_var("UKMA_PROFILE", "memory");
        std::env::remove_var("UKMA_DB_PATH");
        apply_factory_storage_default();
        assert_eq!(
            std::env::var("UKMA_PROFILE").expect("profile set"),
            "memory",
            "a stated profile must survive the factory default"
        );
        // (b) An unset profile resolves to the durable sqlite default.
        std::env::set_var("UKMA_PROFILE", "");
        std::env::remove_var("UKMA_DB_PATH");
        apply_factory_storage_default();
        assert_eq!(
            std::env::var("UKMA_PROFILE").expect("profile set"),
            "sqlite",
            "the factory default is the durable sqlite profile"
        );
        let db_path = std::env::var("UKMA_DB_PATH").expect("db path filled");
        assert!(
            db_path.replace('\\', "/").ends_with(".ukma/ukma.sqlite"),
            "the default db path must be project-local, got {db_path}"
        );
        // (c) The injected environment must actually resolve.
        let config = profile_from_env()
            .expect("the injected environment resolves")
            .expect("sqlite is a profile");
        match &config.kind {
            AdapterProfileKind::Sqlite { path } => assert_eq!(*path, db_path),
            other => panic!("expected sqlite, got {other:?}"),
        }
        std::env::remove_var("UKMA_DB_PATH");
    }

    #[test]
    fn malformed_profile_is_reported_not_silently_degraded() {
        // ADR-022: a configuration failure must be reported (stderr), never
        // silently degraded into an in-memory pack store.
        let _guard = lock_env_tests();
        std::env::set_var("UKMA_PROFILE", "bogus-profile");
        std::env::remove_var("UKMA_DB_PATH");
        match profile_from_env() {
            Err(message) => assert_eq!(
                message,
                "unknown UKMA_PROFILE `bogus-profile`; expected memory|embedded|sqlite|postgres|mysql"
            ),
            Ok(_) => panic!("a malformed profile must be refused"),
        }
        assert!(
            shared_pack_store_from_env().is_none(),
            "a malformed profile must fall back to the in-memory store (reported), not build a durable one"
        );
    }

    /// A build without the `onnx` feature refuses a stated reranker opt-in by
    /// name — never a silent drop into the no-reranker path (the no-feature
    /// twin of the loader's named-but-unprovisioned rule). In a feature build
    /// the loader path applies instead; it depends on provisioned assets and
    /// is covered by embedding-engine's own tests.
    #[cfg(not(feature = "onnx"))]
    #[test]
    fn a_stated_reranker_is_refused_when_the_build_lacks_onnx() {
        let _guard = lock_env_tests();
        // Hermetic file layer: point the user config at a nonexistent temp
        // path so neither the env nor any file states a reranker before the
        // test sets one.
        let dir = std::env::temp_dir().join(format!("ukma-reranker-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let previous = std::env::var("UKMA_USER_CONFIG").ok();
        std::env::set_var("UKMA_USER_CONFIG", dir.join("ukma.json"));

        // Unset: no opt-in, the service comes back untouched.
        std::env::remove_var("UKMA_RERANKER_MODEL");
        let _untouched = attach_reranker(MemoryService::new()).expect("unset must be kept");

        // Stated: an explicit request this build cannot serve is a named
        // refusal, never a silent drop.
        std::env::set_var("UKMA_RERANKER_MODEL", "bge-reranker-v2-m3");
        let error = attach_reranker(MemoryService::new())
            .expect_err("a stated opt-in must be refused, not silently dropped");
        assert!(
            error.contains("onnx") && error.contains("bge-reranker-v2-m3"),
            "the refusal must name the model and the missing feature, got: {error}"
        );

        std::env::remove_var("UKMA_RERANKER_MODEL");
        match previous {
            Some(value) => std::env::set_var("UKMA_USER_CONFIG", value),
            None => std::env::remove_var("UKMA_USER_CONFIG"),
        }
    }

    /// ML-B7: the `[language] folding` opt-in. Unset keeps the historical
    /// tokens (folding off, the default); `1` turns folding on so the index
    /// and the query path fold together. The retrieval behaviour itself is
    /// pinned in memory-domain's `tests/fold_search.rs`.
    #[test]
    fn the_language_folding_setting_opts_the_retrieval_path_in() {
        let _guard = lock_env_tests();
        // Hermetic file layer: no file states a folding setting.
        let dir = std::env::temp_dir().join(format!("ukma-fold-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let previous = std::env::var("UKMA_USER_CONFIG").ok();
        std::env::set_var("UKMA_USER_CONFIG", dir.join("ukma.json"));

        // Unset (default): folding stays off — tokens are produced exactly as
        // before, so this is a pure opt-in upgrade.
        std::env::remove_var("UKMA_LANGUAGE_FOLDING");
        assert!(
            !attach_diacritic_fold(MemoryService::new()).diacritic_fold(),
            "unset must keep folding off (the default)"
        );

        // Stated: folding on — the index and the query path fold together.
        std::env::set_var("UKMA_LANGUAGE_FOLDING", "1");
        assert!(
            attach_diacritic_fold(MemoryService::new()).diacritic_fold(),
            "a stated opt-in must enable folding"
        );

        std::env::remove_var("UKMA_LANGUAGE_FOLDING");
        match previous {
            Some(value) => std::env::set_var("UKMA_USER_CONFIG", value),
            None => std::env::remove_var("UKMA_USER_CONFIG"),
        }
    }

    /// Hermetic config sandbox for the embedder opt-in tests: points
    /// `UKMA_USER_CONFIG` at a nonexistent temp path (so no file states an
    /// embedding setting) and clears the `UKMA_EMBED_*` variables. Returns the
    /// previous `UKMA_USER_CONFIG` value for the caller to restore.
    fn embed_test_sandbox(name: &str) -> Option<String> {
        let dir = std::env::temp_dir().join(format!("ukma-embed-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let previous = std::env::var("UKMA_USER_CONFIG").ok();
        std::env::set_var("UKMA_USER_CONFIG", dir.join("ukma.json"));
        std::env::remove_var("UKMA_EMBED_MODEL");
        std::env::remove_var("UKMA_EMBED_BASE_URL");
        std::env::remove_var("UKMA_EMBED_DIMENSION");
        std::env::remove_var("UKMA_ONNX_MODEL_PATH");
        std::env::remove_var("UKMA_ONNX_TOKENIZER_PATH");
        // Hermetic provisioning root: an empty temp dir so the ML-B8 default
        // (`bge-m3-int8` when provisioned) never picks up a host model.
        let models = dir.join("models");
        std::fs::create_dir_all(&models).expect("models dir");
        std::env::set_var("UKMA_ONNX_MODELS_DIR", &models);
        previous
    }

    fn restore_user_config(previous: Option<String>) {
        match previous {
            Some(value) => std::env::set_var("UKMA_USER_CONFIG", value),
            None => std::env::remove_var("UKMA_USER_CONFIG"),
        }
        // The sandbox cleared these at the start; clearing them again at the
        // end is what keeps the *next* test (which builds a service without
        // the lock) from seeing a stated embedding model.
        for name in [
            "UKMA_EMBED_MODEL",
            "UKMA_EMBED_BASE_URL",
            "UKMA_EMBED_DIMENSION",
            "UKMA_ONNX_MODEL_PATH",
            "UKMA_ONNX_TOKENIZER_PATH",
            "UKMA_ONNX_MODELS_DIR",
        ] {
            std::env::remove_var(name);
        }
    }

    /// Positive (ML-B8 step 4): with no `[embedding]` setting and nothing
    /// provisioned, the default `bge-m3-int8` is not attached — lexical-only
    /// retrieval stands and it is not a startup error (a default is not the
    /// operator's statement).
    #[test]
    fn unstated_embedding_keeps_the_service_untouched() {
        let _guard = lock_env_tests();
        let previous = embed_test_sandbox("unstated");
        let service = attach_embedder(MemoryService::new()).expect("unstated must be kept");
        assert!(
            service.embedding_model().is_none(),
            "an unprovisioned default keeps lexical-only retrieval"
        );
        restore_user_config(previous);
    }

    /// Negative: an unrecognised model name is refused with the registered
    /// list — never a silent drop into the lexical-only path.
    #[test]
    fn unknown_embedding_model_is_refused() {
        let _guard = lock_env_tests();
        let previous = embed_test_sandbox("unknown");
        std::env::set_var("UKMA_EMBED_MODEL", "not-a-model");
        let error =
            attach_embedder(MemoryService::new()).expect_err("an unknown model must be refused");
        assert!(
            error.contains("not a registered embedding model") && error.contains("not-a-model"),
            "the refusal must name the model, got: {error}"
        );
        restore_user_config(previous);
    }

    /// Positive: `static` is the deterministic channel — attachable in any
    /// build (no ONNX runtime, no provisioning). The service does not expose
    /// its embedder, so the claim under test is the accept itself; the
    /// channel's behaviour is embedding-engine's own contract.
    #[test]
    fn static_embedding_attaches_in_any_build() {
        let _guard = lock_env_tests();
        let previous = embed_test_sandbox("static");
        std::env::set_var("UKMA_EMBED_MODEL", "static");
        attach_embedder(MemoryService::new()).expect("static must attach");
        restore_user_config(previous);
    }

    /// Negative: a build without `onnx` refuses a stated ONNX model by name —
    /// never a silent drop into the lexical-only path.
    #[cfg(not(feature = "onnx"))]
    #[test]
    fn stated_onnx_model_is_refused_without_the_feature() {
        let _guard = lock_env_tests();
        let previous = embed_test_sandbox("onnx-refusal");
        std::env::set_var("UKMA_EMBED_MODEL", "bge-small");
        let error = attach_embedder(MemoryService::new())
            .expect_err("a stated ONNX opt-in must be refused, not silently dropped");
        assert!(
            error.contains("onnx") && error.contains("bge-small"),
            "the refusal must name the model and the missing feature, got: {error}"
        );
        restore_user_config(previous);
    }

    /// Negative: a build without `openai` refuses a stated remote endpoint by
    /// name — never a silent drop into the lexical-only path.
    #[cfg(not(feature = "openai"))]
    #[test]
    fn stated_openai_endpoint_is_refused_without_the_feature() {
        let _guard = lock_env_tests();
        let previous = embed_test_sandbox("openai-refusal");
        std::env::set_var("UKMA_EMBED_MODEL", "text-embedding-3-small");
        std::env::set_var("UKMA_EMBED_BASE_URL", "http://127.0.0.1:9/v1");
        let error = attach_embedder(MemoryService::new())
            .expect_err("a stated endpoint must be refused, not silently dropped");
        assert!(
            error.contains("openai") && error.contains("http://127.0.0.1:9/v1"),
            "the refusal must name the endpoint and the missing feature, got: {error}"
        );
        restore_user_config(previous);
    }

    /// Hermetic config sandbox for the `[language]` attach tests: both config
    /// layers point at temp paths (so no host file states an analyzer) and
    /// `UKMA_CJK_ANALYZER` is cleared. Returns the temp dir + the previous
    /// `(UKMA_CONFIG, UKMA_USER_CONFIG, UKMA_CJK_ANALYZER)` values.
    fn analyzer_test_sandbox(name: &str) -> (std::path::PathBuf, [Option<String>; 3]) {
        let dir = std::env::temp_dir().join(format!("ukma-analyzer-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let previous = [
            std::env::var("UKMA_CONFIG").ok(),
            std::env::var("UKMA_USER_CONFIG").ok(),
            std::env::var("UKMA_CJK_ANALYZER").ok(),
        ];
        std::env::set_var("UKMA_CONFIG", dir.join("project.json"));
        std::env::set_var("UKMA_USER_CONFIG", dir.join("user.json"));
        std::env::remove_var("UKMA_CJK_ANALYZER");
        (dir, previous)
    }

    fn restore_analyzer_sandbox(dir: &std::path::Path, previous: [Option<String>; 3]) {
        std::env::remove_var("UKMA_CJK_ANALYZER");
        for (index, name) in ["UKMA_CONFIG", "UKMA_USER_CONFIG"].iter().enumerate() {
            match &previous[index] {
                Some(value) => std::env::set_var(name, value),
                None => std::env::remove_var(name),
            }
        }
        if let Some(value) = &previous[2] {
            std::env::set_var("UKMA_CJK_ANALYZER", value);
        }
        std::fs::remove_dir_all(dir).ok();
    }

    /// ML-B1: the shipped default is `jieba` — an unstated analyzer attaches
    /// the dictionary analyser (never the old single-character fallback).
    #[test]
    fn the_default_cjk_analyzer_is_jieba() {
        let _guard = lock_env_tests();
        let (dir, previous) = analyzer_test_sandbox("default");
        let service = attach_cjk_analyzer(MemoryService::new()).expect("the default attaches");
        assert_eq!(
            service.cjk_analyzer().expect("an analyzer").name(),
            "cjk-jieba",
            "the default analyzer is the dictionary segmentation (ML-B1)"
        );
        restore_analyzer_sandbox(&dir, previous);
    }

    /// ML-E1: `[language] analyzer` selects the analyser; `char` / `none`
    /// keep single-character granularity; `UKMA_CJK_ANALYZER` overrides the
    /// file; an empty env var does not shadow the file.
    #[test]
    fn the_language_analyzer_setting_selects_the_analyzer() {
        let _guard = lock_env_tests();
        let (dir, previous) = analyzer_test_sandbox("select");
        let user = dir.join("user.json");
        // Explicit `char` keeps the historical single-character granularity.
        std::fs::write(&user, r#"{"language": {"analyzer": "char"}}"#).expect("write");
        assert!(attach_cjk_analyzer(MemoryService::new())
            .expect("char is valid")
            .cjk_analyzer()
            .is_none());
        // `none` is the same.
        std::fs::write(&user, r#"{"language": {"analyzer": "none"}}"#).expect("write");
        assert!(attach_cjk_analyzer(MemoryService::new())
            .expect("none is valid")
            .cjk_analyzer()
            .is_none());
        // Explicit `jieba` attaches.
        std::fs::write(&user, r#"{"language": {"analyzer": "jieba"}}"#).expect("write");
        assert_eq!(
            attach_cjk_analyzer(MemoryService::new())
                .expect("jieba is valid")
                .cjk_analyzer()
                .expect("attached")
                .name(),
            "cjk-jieba"
        );
        // The environment overrides the file in both directions.
        std::env::set_var("UKMA_CJK_ANALYZER", "char");
        assert!(attach_cjk_analyzer(MemoryService::new())
            .expect("env char")
            .cjk_analyzer()
            .is_none());
        std::env::set_var("UKMA_CJK_ANALYZER", "jieba");
        std::fs::write(&user, r#"{"language": {"analyzer": "char"}}"#).expect("write");
        assert!(attach_cjk_analyzer(MemoryService::new())
            .expect("env jieba")
            .cjk_analyzer()
            .is_some());
        // An empty env var is "unset" and does NOT shadow the file.
        std::env::set_var("UKMA_CJK_ANALYZER", "   ");
        std::fs::write(&user, r#"{"language": {"analyzer": "jieba"}}"#).expect("write");
        assert!(
            attach_cjk_analyzer(MemoryService::new())
                .expect("empty env falls back to the file")
                .cjk_analyzer()
                .is_some(),
            "an empty UKMA_CJK_ANALYZER must not shadow [language] analyzer"
        );
        restore_analyzer_sandbox(&dir, previous);
    }

    /// ML-E1: an unrecognised analyzer value is a named startup error (the
    /// error names the value and the closed set) — never a silent downgrade.
    #[test]
    fn an_unrecognised_language_analyzer_is_a_named_startup_error() {
        let _guard = lock_env_tests();
        let (dir, previous) = analyzer_test_sandbox("invalid");
        std::env::set_var("UKMA_CJK_ANALYZER", "klingon");
        let error = attach_cjk_analyzer(MemoryService::new())
            .expect_err("an unknown analyzer must be refused");
        assert!(
            error.contains("klingon") && error.contains("jieba") && error.contains("char"),
            "the refusal must name the value and the closed set, got: {error}"
        );
        // The file layer is refused the same way (no env var set).
        std::env::remove_var("UKMA_CJK_ANALYZER");
        std::fs::write(
            dir.join("user.json"),
            r#"{"language": {"analyzer": "klingon"}}"#,
        )
        .expect("write");
        let error = attach_cjk_analyzer(MemoryService::new())
            .expect_err("the file's unknown analyzer must be refused too");
        assert!(error.contains("klingon"), "{error}");
        restore_analyzer_sandbox(&dir, previous);
    }
}
