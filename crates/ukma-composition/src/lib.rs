//! Composition root for Phase 9 (M9-S01).
//!
//! This crate is the **only** place allowed to know which concrete adapters
//! exist. Domains and the gateway depend on ports; the CLI, the HTTP server and
//! the worker ask this crate for a wired runtime.
//!
//! Profiles (ADR-021 / ADR-057):
//! - `memory`  — in-process ports, not durable; tests and benchmarks only.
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
use std::sync::{Arc, OnceLock};

use graph_engine::InMemoryGraphStore;
use memory_domain::persistence::{MetadataBackend, PersistenceBackend};
use memory_domain::service::MemoryService;
use storage_ports::capabilities::CapabilityProbe;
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
            // Full-text, vector and the graph are dedicated durable stores in
            // the same file (own tables, own connections). The router gets
            // the dedicated stores directly; `SqliteStore` keeps its port
            // impls as a facade over the same stores.
            let fulltext: Arc<dyn FullTextPort> = sqlite.fulltext_store().clone();
            let vector: Arc<dyn VectorPort> = sqlite.vector_store().clone();
            let graph: Arc<dyn GraphPort> = sqlite.graph_store().clone();
            let outbox: Arc<dyn OutboxPort> = sqlite.clone() as Arc<dyn OutboxPort>;
            let artifact: Arc<dyn ArtifactPort> = artifacts.clone() as Arc<dyn ArtifactPort>;
            let router = StorageRouter::new(graph, metadata, fulltext, vector, artifact, outbox)
                .with_capabilities(capabilities);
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
            })
        }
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
                    let user =
                        std::env::var("UKMA_NEO4J_USER").unwrap_or_else(|_| "neo4j".to_string());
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
                };
                let capabilities = vec![
                    CapabilityProbe::capabilities(&*postgres),
                    CapabilityProbe::capabilities(&*qdrant),
                ];
                let metadata: Arc<dyn MetadataPort> = postgres.clone();
                let fulltext: Arc<dyn FullTextPort> = postgres.clone();
                let vector: Arc<dyn VectorPort> = qdrant.clone();
                let outbox: Arc<dyn OutboxPort> = postgres.clone();
                let artifact: Arc<dyn ArtifactPort> = artifacts.clone() as Arc<dyn ArtifactPort>;
                let router =
                    StorageRouter::new(graph, metadata, fulltext, vector, artifact, outbox)
                        .with_capabilities(capabilities);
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
                let capabilities = vec![CapabilityProbe::capabilities(&*mysql)];
                let graph: Arc<dyn GraphPort> = mysql.clone();
                let metadata: Arc<dyn MetadataPort> = mysql.clone();
                let fulltext: Arc<dyn FullTextPort> = mysql.clone();
                let vector: Arc<dyn VectorPort> = mysql.clone();
                let outbox: Arc<dyn OutboxPort> = mysql.clone();
                let artifact: Arc<dyn ArtifactPort> = artifacts.clone() as Arc<dyn ArtifactPort>;
                let router =
                    StorageRouter::new(graph, metadata, fulltext, vector, artifact, outbox)
                        .with_capabilities(capabilities);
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
    let backend: Arc<dyn PersistenceBackend> = Arc::new(metadata_backend);
    // ADR-066: the same durable outbox the router owns is where the domain
    // records its events, so a restart neither loses nor duplicates them.
    // ADR-064: the same durable artifact store is where archived turn bodies
    // are written before they are scrubbed from the live session.
    let mut service = MemoryService::new()
        .with_persistence(backend)
        .with_artifacts(Arc::clone(composed.router.artifact()))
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
    let service = attach_cjk_analyzer(service);
    #[cfg(feature = "onnx")]
    let service = attach_reranker(service)?;
    service.restore().map_err(|error| error.to_string())?;
    Ok(service)
}

/// Attach the provisioned cross-encoder reranker when the operator opts in
/// (FC-C3): `UKMA_RERANKER_MODEL` (or `[rerank] model` in the unified
/// config, ADR-105) set to a registered reranker model name
/// (e.g. `bge-reranker-v2-m3`) wires the sequence-classification session from
/// the provisioning ledger (`~/.codegraph/onnx_models/<name>`); unset keeps
/// the fused-ranking behaviour with no reranker attached.
///
/// The gate is an explicit setting for the same reason as [`attach_cjk_analyzer`]:
/// reranking changes result order, so it is a deployment decision. A set-but-
/// unloadable reranker is a startup **error** (an explicit request that cannot
/// be honoured is never silently dropped into the no-reranker path).
#[cfg(feature = "onnx")]
pub fn attach_reranker(service: MemoryService) -> Result<MemoryService, String> {
    let Some(name) = ukma_config::load()
        .rerank
        .model
        .value
        .as_deref()
        .filter(|value| !value.trim().is_empty())
    else {
        return Ok(service);
    };
    let model = embedding_engine::reranker::from_name(&name).ok_or_else(|| {
        format!(
            "UKMA_RERANKER_MODEL names `{name}`, which is not a registered reranker model; \
             registered: {:?}",
            embedding_engine::RERANKER_MODELS
                .iter()
                .map(|model| model.name)
                .collect::<Vec<_>>()
        )
    })?;
    let dir = embedding_engine::resolve_onnx_model_dir(model.name).ok_or_else(|| {
        format!(
            "reranker `{}` is named but not provisioned; run \
             `ukma model install {} --from <dir>` first",
            model.name, model.name
        )
    })?;
    let model_path = dir.join("model.onnx");
    if !model_path.is_file() {
        return Err(format!(
            "reranker `{}` has no `model.onnx` in {}",
            model.name,
            dir.display()
        ));
    }
    // The model-matching tokenizer is required, not optional: a whitespace
    // fallback would produce confidently wrong cross-encoder scores, and a
    // wrong score is worse than no reranker.
    let tokenizer_path = dir.join("tokenizer.json");
    if !tokenizer_path.is_file() {
        return Err(format!(
            "reranker `{}` has no `tokenizer.json` in {}; a cross-encoder \
             session without its model-matching tokenizer is never wired",
            model.name,
            dir.display()
        ));
    }
    let tokenizer = Box::new(
        embedding_engine::HfTokenizer::from_file(&tokenizer_path.to_string_lossy())
            .map_err(|error| format!("reranker tokenizer: {error}"))?,
    );
    let reranker = embedding_engine::RealOnnxReranker::load(
        &model_path.to_string_lossy(),
        model.profile_id,
        tokenizer,
        8192,
    )
    .map_err(|error| format!("reranker `{}` failed to load: {error:?}", model.name))?;
    Ok(service.with_reranker(std::sync::Arc::new(reranker)))
}

/// Attach the dictionary-driven CJK analyser when the operator opts in
/// (FC-C4): `UKMA_CJK_ANALYZER` set (any value) wires
/// [`cjk::JiebaCjkAnalyzer`]; unset keeps the domain's historical
/// single-character CJK granularity.
///
/// The gate is an explicit env var, mirroring `UKMA_COMPILE_MODEL`: CJK
/// segmentation is part of the index's tokenization contract, so upgrading it
/// is a deployment decision, never a silent default. With the analyser
/// attached, the first index rebuild after start re-tokenizes every document,
/// so an existing deployment sees word-level retrieval after one rebuild — no
/// manual migration step.
pub fn attach_cjk_analyzer(service: MemoryService) -> MemoryService {
    if std::env::var_os("UKMA_CJK_ANALYZER").is_some() {
        service.with_cjk_analyzer(Arc::new(cjk::JiebaCjkAnalyzer::new()))
    } else {
        service
    }
}

/// Attach the process-wide LLM runtime's ports to a memory service
/// (S11-S01, ADR-090).
///
/// With an unwired runtime the service is returned untouched: every
/// fail-closed path stays exactly as the domain defines it (ADR-065).
/// `compile_model` is the explicit opt-in flag (S11-S01-T6): the model-based
/// compilation arm is wired only when the operator enables
/// `UKMA_COMPILE_MODEL`, so compiled output stays deterministic unless
/// requested. Extraction stays external by design: the runtime exposes it
/// through [`llm::LlmRuntime::extraction_service`], not a domain port.
pub fn attach_llm_ports(
    service: MemoryService,
    llm: &llm::LlmRuntime,
    compile_model: bool,
) -> MemoryService {
    let Some(provider) = llm.provider() else {
        return service;
    };
    let service = service
        .with_consolidation(Arc::new(memory_extraction::LlmConsolidationPort::new(
            Arc::clone(&provider),
        )))
        .with_planner(Arc::new(memory_extraction::LlmPlanner::new(Arc::clone(
            &provider,
        ))));
    if compile_model {
        return service
            .with_compile_author(Arc::new(memory_extraction::LlmCompileAuthor::new(provider)));
    }
    service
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
            "unknown UKMA_PROFILE `{other}`; expected memory|sqlite|postgres|mysql"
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
    // One construction path for every durable `MemoryService`: the shared
    // runtime used to build its own service here and had drifted away from
    // `memory_service_on` (no persistence cipher, no gateway encryption port
    // — the K5 browser test finding). Both consumers must wire encryption
    // identically, so the shared runtime delegates.
    let service = memory_service_on(&composed, &config)?;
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

/// The live-document persistence port for the configured profile, built from
/// `UKMA_PROFILE` (the durability seam of `document-intelligence`).
///
/// Returning `None` means "no document persistence configured": the memory
/// profile never gets one, and the postgres/mysql profiles stay `None` until
/// their own document adapter lands — the live index is process-scoped for
/// them, stated rather than faked. The sqlite profile gets a durable store
/// beside its database file (the `<stem>.artifacts` convention: same directory,
/// same backup boundary). An error (a store that cannot be opened) is reported
/// rather than silently falling back.
///
/// Each call opens the store fresh; the port holds one WAL connection, and
/// sqlite's busy timeout covers concurrent writers, so a deployment that
/// needs a single instance holds on to the one it gets.
pub fn shared_document_persistence_from_env(
) -> Result<Option<Arc<dyn document_intelligence::service::DocumentPersistencePort>>, String> {
    let Some(config) = profile_from_env()? else {
        return Ok(None);
    };
    match config.kind {
        AdapterProfileKind::Sqlite { path } => {
            let store_path = documents_store_path(&path)?;
            let store =
                ukma_adapter_sqlite::live_documents::SqliteDocumentPersistence::open(&store_path)
                    .map_err(|error| error.to_string())?;
            Ok(Some(Arc::new(store)))
        }
        // The postgres/mysql arms need their own document adapter; until then
        // the live index is process-scoped for those profiles. `Memory` is the
        // honest opt-out (profile_from_env never returns it, but the match
        // stays exhaustive).
        AdapterProfileKind::Memory
        | AdapterProfileKind::Postgres { .. }
        | AdapterProfileKind::Mysql { .. } => Ok(None),
    }
}

/// The live-document store beside the profile database: same directory, same
/// stem, `-documents.sqlite` suffix (the `<stem>.artifacts` convention). The
/// parent is the profile's own parent — a shared team database gets a shared
/// store beside it, a project-local one stays local.
fn documents_store_path(db_path: &str) -> Result<PathBuf, String> {
    let path = Path::new(db_path);
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("ukma");
    Ok(parent.join(format!("{stem}-documents.sqlite")))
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
    fn the_documents_store_path_sits_beside_the_profile_database() {
        let path = documents_store_path("F:/shared/ukma-team.sqlite").expect("derives");
        assert_eq!(
            path,
            std::path::PathBuf::from("F:/shared/ukma-team-documents.sqlite"),
            "same directory, same stem, `-documents.sqlite` suffix"
        );
    }

    #[test]
    fn the_sqlite_profile_gets_a_durable_document_store() {
        let _guard = lock_env_tests();
        let dir = std::env::temp_dir().join(format!("ukma-docpersist-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let db = dir.join("ukma.sqlite");
        std::env::set_var("UKMA_PROFILE", "sqlite");
        std::env::set_var("UKMA_DB_PATH", db.to_string_lossy().as_ref());
        let port = shared_document_persistence_from_env()
            .expect("the sqlite profile resolves")
            .expect("the sqlite profile gets a document store");
        assert!(
            dir.join("ukma-documents.sqlite").exists(),
            "the store sits beside the database"
        );
        // The port is a working store: a record round-trips through it.
        // (Trait-object methods need no trait import.)
        use document_intelligence::service::PersistedDocument;
        let record = PersistedDocument {
            tenant_id: "t1".into(),
            project_id: "p1".into(),
            document_id: "doc-1".into(),
            source: document_intelligence::domain::DocumentSource {
                source_uri: "docs/spec.md".into(),
                media_type: "text/markdown".into(),
                content_hash: "sha256:abc".into(),
                revision: "rev-1".into(),
                language_hint: None,
                artifact_ref: "docs/spec.md".into(),
            },
            blocks: Vec::new(),
            requirements: Vec::new(),
            completeness: "complete".into(),
            parser_id: "ukma-markdown".into(),
            parser_version: "1".into(),
            tags: Vec::new(),
            attrs: std::collections::BTreeMap::new(),
            artifact: b"the system must persist".to_vec(),
        };
        port.put_document(&record).expect("writes");
        let loaded = port.load_scope("t1", "p1").expect("loads");
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].document_id, "doc-1");
        std::env::remove_var("UKMA_PROFILE");
        std::env::remove_var("UKMA_DB_PATH");
    }

    #[test]
    fn the_memory_profile_and_unset_resolve_to_no_document_store() {
        let _guard = lock_env_tests();
        // `memory` is the honest opt-out: no store, process-scoped index.
        std::env::set_var("UKMA_PROFILE", "memory");
        assert!(shared_document_persistence_from_env()
            .expect("resolves")
            .is_none());
        // Unset stays hermetic for library callers (the factory default is
        // applied by binary entry points, never here).
        std::env::set_var("UKMA_PROFILE", "");
        std::env::remove_var("UKMA_DB_PATH");
        assert!(shared_document_persistence_from_env()
            .expect("resolves")
            .is_none());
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
            error.contains("memory|sqlite|postgres|mysql"),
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
                "unknown UKMA_PROFILE `bogus-profile`; expected memory|sqlite|postgres|mysql"
            ),
            Ok(_) => panic!("a malformed profile must be refused"),
        }
        assert!(
            shared_pack_store_from_env().is_none(),
            "a malformed profile must fall back to the in-memory store (reported), not build a durable one"
        );
    }
}
