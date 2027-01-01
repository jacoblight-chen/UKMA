//! Handlers for the 282 domain operations and the 55 system operations (337 total).
//!
//! Each handler is a thin adapter: decode the input into the canonical request
//! type, call the domain service with the trusted context, encode the response.
//! No business rule lives here and no operation is dispatched by name matching.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::Value;
use ukma_contracts::{Consistency, RequestContext, ScopeRef, StorageStatus};

use embedding_engine::{BackendMode, EmbeddingPort};

use code_intelligence::parsers::engine::UnifiedParser;
use code_intelligence::service::{CodeIntelligenceService, InMemorySources};
use database_intelligence::service::DatabaseService;
use document_intelligence::parsers::DocumentParsers;
use document_intelligence::service::{DocumentService, InMemoryDocuments};
use memory_domain::service::MemoryService;
use storage_ports::OutboxPort;
use traceability_engine::service::TraceabilityService;

use crate::context::OpContext;
use crate::defaults::{default_directory, default_storage_status};
use crate::error::{DomainFailure, GatewayError};
use crate::gateway::Gateway;

// ---------------------------------------------------------------------------
// Domain failure adapters
// ---------------------------------------------------------------------------

/// Operation-agnostic retry hint for a domain code (§15).
///
/// RM-E6: the answer comes from the generated table over
/// `contracts/api/error-registry.yaml`, never from a second hand-written list
/// — the two drifted (the old list carried `RESOURCE_EXHAUSTED`, a code the
/// closed registry does not declare).
fn retryable_code(code: &str) -> bool {
    ukma_contracts::generated::errors::is_retryable(code)
}

impl DomainFailure for code_intelligence::CodeError {
    fn code(&self) -> &'static str {
        code_intelligence::CodeError::code(self)
    }
    fn message(&self) -> String {
        self.to_string()
    }
    fn retryable(&self) -> bool {
        retryable_code(code_intelligence::CodeError::code(self))
    }
}

impl DomainFailure for document_intelligence::DocumentError {
    fn code(&self) -> &'static str {
        document_intelligence::DocumentError::code(self)
    }
    fn message(&self) -> String {
        self.to_string()
    }
    fn retryable(&self) -> bool {
        retryable_code(document_intelligence::DocumentError::code(self))
    }
}

impl DomainFailure for memory_domain::MemoryError {
    fn code(&self) -> &'static str {
        match self {
            // A resource outside the caller's sandbox is reported as absent so a
            // probe cannot tell "yours but off-limits" from "does not exist"
            // (§40.7). Operations that do not declare `NOT_FOUND` are normalised
            // back to `FORBIDDEN` by the gateway.
            memory_domain::MemoryError::CrossScopeDenied { .. } => crate::error::NOT_FOUND,
            other => memory_domain::MemoryError::code(other),
        }
    }
    fn message(&self) -> String {
        self.to_string()
    }
    fn retryable(&self) -> bool {
        memory_domain::MemoryError::retryable(self)
    }
}

impl DomainFailure for database_intelligence::domain::DatabaseError {
    fn code(&self) -> &'static str {
        database_intelligence::domain::DatabaseError::code(self)
    }
    fn message(&self) -> String {
        self.to_string()
    }
    fn retryable(&self) -> bool {
        retryable_code(database_intelligence::domain::DatabaseError::code(self))
    }
}

impl DomainFailure for traceability_engine::TraceError {
    fn code(&self) -> &'static str {
        match self {
            // A scope outside the caller's context is a refusal, not a server
            // fault: the traceability registry declares `FORBIDDEN` (never
            // `CROSS_SCOPE_DENIED`) for every operation, and the honest
            // `cross-scope denial: requested ..., actual ...` message names
            // only scopes the caller already sent or holds — nothing leaks.
            traceability_engine::TraceError::CrossScopeDenied { .. } => crate::error::FORBIDDEN,
            other => traceability_engine::TraceError::code(other),
        }
    }
    fn message(&self) -> String {
        self.to_string()
    }
    fn retryable(&self) -> bool {
        retryable_code(traceability_engine::TraceError::code(self))
    }
}

// ---------------------------------------------------------------------------
// Job index (§36.4 `system.get_job` / `system.cancel_job`)
// ---------------------------------------------------------------------------

/// One job known to the gateway.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobRecord {
    /// Job id.
    pub job_id: String,
    /// Owning tenant.
    pub tenant_id: String,
    /// Owning project.
    pub project_id: String,
    /// Job kind.
    pub kind: String,
    /// Current stage.
    pub stage: String,
    /// Whether canonical data was committed (a cancel never undoes it).
    pub canonical_committed: bool,
    /// Whether the job may still be cancelled.
    pub cancellable: bool,
    /// Whether a cancel was accepted.
    pub cancelled: bool,
    /// Diagnostics.
    pub diagnostics: Vec<String>,
}

impl JobRecord {
    /// Render the record as a job view.
    pub fn json(&self) -> Value {
        serde_json::json!({
            "job_id": self.job_id,
            "kind": self.kind,
            "stage": if self.cancelled { "cancelled" } else { self.stage.as_str() },
            "canonical_committed": self.canonical_committed,
            "cancellable": self.cancellable,
            "diagnostics": self.diagnostics,
        })
    }
}

/// Shared job index.
#[derive(Debug, Clone, Default)]
pub struct JobIndex {
    jobs: Arc<Mutex<Vec<JobRecord>>>,
    counter: Arc<AtomicU64>,
}

impl JobIndex {
    /// Empty index.
    pub fn new() -> Self {
        Self::default()
    }

    /// Record a job handle returned by a domain service.
    pub fn record(&self, mut record: JobRecord) {
        if record.job_id.trim().is_empty() {
            let sequence = self.counter.fetch_add(1, Ordering::SeqCst) + 1;
            record.job_id = format!("gateway-job-{sequence}");
        }
        let mut jobs = ukma_types::lock::lock_recover(&self.jobs);
        if let Some(existing) = jobs.iter_mut().find(|job| job.job_id == record.job_id) {
            *existing = record;
        } else {
            jobs.push(record);
        }
    }

    /// Number of tracked jobs.
    pub fn len(&self) -> usize {
        ukma_types::lock::lock_recover(&self.jobs).len()
    }

    /// Whether the index is empty.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Jobs of a scope, oldest first, optionally filtered by kind.
    pub fn list(
        &self,
        tenant_id: &str,
        project_id: &str,
        kind: Option<&str>,
        limit: usize,
    ) -> Vec<JobRecord> {
        let jobs = ukma_types::lock::lock_recover(&self.jobs);
        let mut matched: Vec<JobRecord> = jobs
            .iter()
            .filter(|job| {
                job.tenant_id == tenant_id
                    && job.project_id == project_id
                    && kind.map(|kind| job.kind == kind).unwrap_or(true)
            })
            .cloned()
            .collect();
        matched.sort_by(|left, right| left.job_id.cmp(&right.job_id));
        matched.truncate(limit);
        matched
    }

    /// Look up a job inside a scope.
    pub fn get(&self, tenant_id: &str, project_id: &str, job_id: &str) -> Option<JobRecord> {
        ukma_types::lock::lock_recover(&self.jobs)
            .iter()
            .find(|job| {
                job.job_id == job_id && job.tenant_id == tenant_id && job.project_id == project_id
            })
            .cloned()
    }

    /// Cancel a job, reporting the real state when it is too late.
    pub fn cancel(
        &self,
        tenant_id: &str,
        project_id: &str,
        job_id: &str,
    ) -> Result<JobRecord, GatewayError> {
        let mut jobs = ukma_types::lock::lock_recover(&self.jobs);
        let job = jobs
            .iter_mut()
            .find(|job| {
                job.job_id == job_id && job.tenant_id == tenant_id && job.project_id == project_id
            })
            .ok_or_else(|| GatewayError::new("JOB_NOT_FOUND", "job not found", false))?;
        if job.cancelled {
            // Cancelling twice is idempotent: the job is already stopped.
            return Ok(job.clone());
        }
        if !job.cancellable {
            return Err(GatewayError::new(
                "JOB_NOT_CANCELLABLE",
                "job passed its cancellable phase; committed work is kept",
                false,
            ));
        }
        job.cancelled = true;
        job.cancellable = false;
        job.stage = "cancelled".to_string();
        Ok(job.clone())
    }
}

// ---------------------------------------------------------------------------
// Services
// ---------------------------------------------------------------------------

/// The in-process domain services behind the gateway.
#[derive(Clone)]
pub struct Services {
    /// Code intelligence.
    pub code: Arc<CodeIntelligenceService>,
    /// Document intelligence.
    pub document: Arc<DocumentService>,
    /// Database intelligence (external database connections, profiles,
    /// grounded queries and content generation).
    pub database: Arc<DatabaseService>,
    /// Fractal memory.
    pub memory: Arc<MemoryService>,
    /// Traceability.
    pub trace: Arc<TraceabilityService>,
    /// Job index shared with the system operations.
    pub jobs: JobIndex,
    /// CodeGraph Pro (27 analysis/security operations).
    pub pro: Arc<code_intelligence::pro::ProService>,
    /// Storage facts reported by `system.storage_status`.
    pub storage: StorageStatus,
    /// LLM runtime facts reported by `system.capabilities` (S11-S01,
    /// ADR-090). Honest: `unwired` until a provider is configured.
    pub llm: Value,
    /// Pack store behind `system.pack_export` / `system.pack_import`.
    pub packs: Arc<ukma_pack::PackStore>,
    /// Identity directory behind the account/user/key/ACL operations and the
    /// HTTP admission check (M9-S07, M9-S17-T7).
    pub directory: Arc<std::sync::Mutex<ukma_security::Directory>>,
    /// The in-process OAuth broker (ADR-094): clients, single-use codes,
    /// and TTL-bound tokens. The state does not survive a restart — that is
    /// the development profile, stated plainly.
    pub oauth: Arc<std::sync::Mutex<crate::oauth::OAuthBroker>>,
    /// The gap-filling system-operation state (2026-12-17, SYS-41..48):
    /// daemon, telemetry, configuration, index locks, uninit tombstones.
    pub system_ops: Arc<system::SystemOpsState>,
    /// The MCP tool registry (MCP-02, ADR-INT-008 track C): seeded from
    /// the tool manifest in the development profile; the state does not
    /// survive a restart — stated plainly.
    pub mcp_tools: Arc<McpToolRegistry>,
    /// The kanban store (W-1.4, KANBAN-01..05): boards + cards in-process;
    /// the state does not survive a restart — stated plainly.
    pub kanban: Arc<kanban::KanbanStore>,
    /// The host log source store (W-5.9, HOOK-01): the eight host adapters
    /// with the two cursor semantics, in-process; the state does not
    /// survive a restart — stated plainly.
    pub hooks: Arc<hooks::IngestSourceStore>,
    /// The skill store (W-4.5, SKILL-01..05): the sole-mutation-entry
    /// surface (create classifies the four sources; update/remove refused)
    /// in-process; the state does not survive a restart — stated plainly.
    pub skills: Arc<skill::SkillStore>,
}

/// Memory service used by the default wiring.
///
/// With the `profiles` feature and `UKMA_PROFILE` set, the process-wide
/// persistent service from the composition root is used (M9-S01). Otherwise a
/// fresh in-memory service is created, which is the development default.
fn default_memory() -> Arc<MemoryService> {
    #[cfg(feature = "profiles")]
    {
        match ukma_composition::shared_memory_from_env() {
            Ok(Some(shared)) => return shared,
            Ok(None) => {}
            Err(error) => {
                eprintln!("ukma: memory profile unavailable ({error}); memory is in-process only");
            }
        }
    }
    Arc::new(MemoryService::new())
}

impl Services {
    /// Default in-memory wiring (development profile, no persistence).
    /// The code domain carries an in-process shared graph
    /// ([`code_intelligence::persistence::InMemoryCodeGraphStore`]): `code.graph_status` answers, and
    /// re-analysis restores from the store. Persistence across processes
    /// is out of scope for the development profile.
    pub fn in_memory() -> Self {
        Self {
            code: Arc::new(
                CodeIntelligenceService::new(
                    Arc::new(UnifiedParser::new()),
                    Arc::new(InMemorySources::new()),
                )
                .with_graph_store(Arc::new(
                    code_intelligence::persistence::InMemoryCodeGraphStore::new(),
                )),
            ),
            document: Arc::new(
                DocumentService::new(
                    Arc::new(DocumentParsers::new()),
                    Arc::new(InMemoryDocuments::new()),
                )
                // The system-reindex cancel gate: `system.reindex` runs as a
                // cancellable background job and `system.cancel_job` sets this
                // gate (the walk stops before its next document).
                .with_cancel_signal(Arc::new(AtomicBool::new(false))),
            ),
            // No driver is attached by default: a connection whose engine has
            // no driver answers `CAPABILITY_UNAVAILABLE` — never empty rows.
            database: Arc::new(DatabaseService::new()),
            memory: default_memory(),
            trace: Arc::new(TraceabilityService::new()),
            jobs: JobIndex::new(),
            pro: Arc::new(code_intelligence::pro::ProService::new()),
            storage: default_storage_status(),
            // A non-profile build cannot have a provider; say so plainly.
            // `with_llm_from_env` replaces this with the runtime's honest
            // block when a profile build can configure one.
            llm: serde_json::json!({"status": "unwired"}),
            packs: Arc::new(ukma_pack::PackStore::in_memory()),
            directory: default_directory(),
            oauth: Arc::new(std::sync::Mutex::new(crate::oauth::OAuthBroker::new())),
            system_ops: Arc::new(system::SystemOpsState::default()),
            mcp_tools: Arc::new(McpToolRegistry::from_manifest()),
            kanban: Arc::new(kanban::KanbanStore::default()),
            hooks: Arc::new(hooks::IngestSourceStore::default()),
            skills: Arc::new(skill::SkillStore::default()),
        }
    }

    /// Replace the document service (e.g. one wired with media capabilities).
    pub fn with_document(mut self, document: Arc<DocumentService>) -> Self {
        self.document = document;
        self
    }

    /// Attach one external database driver (SQLite/PostgreSQL/MySQL) to the
    /// database service. The service keeps it per engine; an engine without
    /// one stays `CAPABILITY_UNAVAILABLE`.
    pub fn with_db_driver(
        self,
        driver: Arc<dyn database_intelligence::service::DatabaseDriverPort>,
    ) -> Self {
        self.database.attach_driver(driver);
        self
    }

    /// Import the `ukma init` document scan (`<root>/.ukma/documents.db`)
    /// into the live document service (feature `init-docs`). A root without
    /// the cache is a no-op; a cache that exists but cannot be read is
    /// reported on stderr and the boot continues — the studio showing its
    /// own ingested documents is still better than not serving.
    #[cfg(feature = "init-docs")]
    pub fn with_init_documents(self, root: &std::path::Path) -> Self {
        match init_documents::import_init_documents(&self.document, root) {
            Ok(0) => {}
            Ok(count) => eprintln!(
                "ukma-server: imported {count} document(s) from the init scan at {}",
                root.display()
            ),
            Err(error) => {
                eprintln!("ukma-server: init document import skipped: {error}");
            }
        }
        self
    }

    /// The document domain reads `document.ingest` from the local file
    /// system instead of an in-memory store (the development profile
    /// where callers pass `file://` artifact refs).
    pub fn with_file_documents(self) -> Self {
        let mut this = self;
        this.document = Arc::new(
            DocumentService::new(
                Arc::new(DocumentParsers::new()),
                // `from_env` picks up the optional `UKMA_DOC_READ_ROOT`
                // confinement (U6 path refusal); unset keeps the unconfined
                // development posture.
                Arc::new(document_intelligence::FileDocumentSourcePort::from_env()),
            )
            .with_cancel_signal(Arc::new(AtomicBool::new(false)))
            .with_architecture_port(Arc::new(ArchitectureFactsAdapter {
                code: Arc::clone(&this.code),
            })),
        );
        this
    }

    /// Attach a concrete media provider when the deployment configured one
    /// (M9-S15-T5/T6). Nothing configured means nothing attached: the service
    /// then answers `CAPABILITY_UNAVAILABLE` rather than pretending.
    pub fn with_media_from_env(mut self) -> Self {
        let Some(provider) = document_intelligence::media_provider_from_env() else {
            return self;
        };
        let document = DocumentService::new(
            Arc::new(DocumentParsers::new()),
            Arc::new(InMemoryDocuments::new()),
        )
        .with_cancel_signal(Arc::new(AtomicBool::new(false)))
        .with_media(
            provider,
            Arc::new(document_intelligence::InMemoryDerivedArtifacts::new()),
        );
        self.document = Arc::new(document);
        self
    }

    /// Attach the external database drivers the deployment configured
    /// (DBAPI-01..06). With the `dbclients` feature, drivers attach per engine
    /// when the matching endpoint variable is set:
    /// - `UKMA_DB_SQLITE_ENDPOINT` — sqlite (a file path or `:memory:`; a
    ///   SQLite driver is engine-scoped, so this variable also makes sqlite
    ///   connections available through `database.connect`);
    /// - `UKMA_DB_POSTGRES_ENDPOINT` — postgres;
    /// - `UKMA_DB_MYSQL_ENDPOINT` — mysql.
    ///
    /// The driver is engine-scoped: the per-connection endpoint and credential
    /// still arrive through `database.connect`. Without the feature (or with
    /// no variable set) nothing attaches: an engine stays
    /// `CAPABILITY_UNAVAILABLE` — never empty rows.
    pub fn with_db_drivers_from_env(self) -> Self {
        #[cfg(feature = "dbclients")]
        ukma_domain_stores::attach_drivers_from_env(&self.database);
        self
    }

    /// Auto-connect the deployment's declared database connections at boot
    /// (`~/.ukma/db.json`, or the file `UKMA_DB_CONFIG` names — the database
    /// analogue of the LLM config file).
    ///
    /// Honest boundaries:
    /// - credentials are read from the environment variable each entry names
    ///   (`credential_env`); an entry whose variable is unset is **skipped with
    ///   a reason on stderr**, never connected credential-less;
    /// - a config file that carries a `credential` field fails to parse (the
    ///   domain config refuses it), so a secret can never be booted from disk;
    /// - registration does not need a driver: a connection whose engine has no
    ///   compiled driver registers without a probe and answers
    ///   `CAPABILITY_UNAVAILABLE` on profile/query — reported, never faked;
    /// - connections land in the `(tenant_id, project_id)` scope the
    ///   `[db]` section of the unified config declares (ADR-105; default
    ///   `tenant-dev`/`project-dev`, the CLI's default).
    pub fn with_db_connections_from_config(self) -> Self {
        let Some(config) = database_intelligence::config::load_db_config() else {
            return self;
        };
        auto_connect_configured(&self.database, &config);
        self
    }

    /// Attach the composition root's durable pack store when a profile is
    /// configured (M9-S17-T9). Without one the in-memory store is kept, which
    /// cannot survive a restart and is honest about it.
    pub fn with_packs_from_env(self) -> Self {
        #[cfg(feature = "profiles")]
        if let Some(packs) = ukma_composition::shared_pack_store_from_env() {
            let mut this = self;
            this.packs = packs;
            return this;
        }
        self
    }

    /// Attach the process-wide LLM capabilities block (S11-S01, ADR-090).
    /// The runtime reports `wired` with the provider id when configured,
    /// and an honest `unwired` with the missing variable names otherwise.
    /// In a non-profile build no provider can exist, so the block stays
    /// `unwired`.
    pub fn with_llm_from_env(self) -> Self {
        // `#[cfg]` (not `cfg!`) because `dep:ukma-composition` only exists in a
        // profile build; the two arms are mutually exclusive, so exactly one
        // survives and no arm is unreachable (clippy `-D warnings` clean in
        // both feature configurations, including workspace feature unification).
        #[cfg(feature = "profiles")]
        {
            let mut out = self;
            out.llm = ukma_composition::llm::llm_runtime().capabilities();
            out
        }
        #[cfg(not(feature = "profiles"))]
        {
            self
        }
    }

    /// Replace the storage facts reported by `system.storage_status`.
    pub fn with_storage_status(mut self, storage: StorageStatus) -> Self {
        self.storage = storage;
        self
    }

    /// Replace the memory service (e.g. a persistent one from the composition
    /// root). The gateway flushes it after every mutating operation.
    pub fn with_memory(mut self, memory: Arc<MemoryService>) -> Self {
        self.memory = memory;
        self
    }

    /// Attach a document persistence port to the live document service (the
    /// durability seam of `document-intelligence`). The gateway flushes
    /// committed document mutations after every successful mutating operation
    /// (the M9-S01 boundary, shared with the memory flush), so an agent's
    /// ingest survives a restart; the deployment replays a scope at boot with
    /// `document.restore_scope`. A service that already carries a port keeps
    /// it (the refusal is reported, not silently dropped).
    pub fn with_document_persistence(
        self,
        port: Arc<dyn document_intelligence::service::DocumentPersistencePort>,
    ) -> Self {
        if !self.document.attach_persistence(port) {
            eprintln!("ukma: a document persistence port is already attached; keeping it");
        }
        self
    }

    /// Attach the composition root's durable outbox so the traceability and
    /// document domains record their registered events (ADR-066 / ADR-084):
    /// link-state changes (`trace.link.*`) and watch refreshes
    /// (`document.watch.*`) reach the same durable queue the memory domain
    /// already writes to, and the worker's drain projects them.
    ///
    /// Without this attachment both domains mutate silently — the events are
    /// not recorded (the honest in-memory posture). Call it **after** any
    /// method that rebuilds the document service (`with_media_from_env`), or
    /// the attachment lands on a service that is then replaced.
    pub fn with_event_outbox(self, outbox: Arc<dyn OutboxPort>, scope: ScopeRef) -> Self {
        let mut this = self;
        this.trace = Arc::new(TraceabilityService::new().with_outbox(scope, Arc::clone(&outbox)));
        if !this.document.attach_outbox(Arc::clone(&outbox)) {
            eprintln!("ukma: a document event outbox is already attached; keeping it");
        }
        this
    }

    /// Bind the Pro service (e.g. populated from the indexed working tree).
    pub fn with_pro(mut self, pro: Arc<code_intelligence::pro::ProService>) -> Self {
        self.pro = pro;
        self
    }

    /// Populate the Pro corpus from a source snapshot's files for `revision`.
    /// The reference deployment indexes the corpus with the file contents; the
    /// 17 security analyzers are purely line-based, so they operate fully.
    /// Symbol-based code analyzers run over whatever symbols are in the corpus.
    /// `vuln` is the optional OSV online source (`--online`); `None` keeps the
    /// offline default.
    pub fn with_pro_from(
        mut self,
        sources: Arc<dyn code_intelligence::service::SourceSnapshotPort>,
        revision: &str,
        vuln: Option<Arc<dyn code_intelligence::pro::VulnerabilitySource>>,
    ) -> Self {
        let files = sources.files_for(revision).unwrap_or_default();
        let mut pro = code_intelligence::pro::ProService::new();
        if let Some(source) = vuln {
            pro = pro.with_vulnerability_source(source);
        }
        let pro = Arc::new(pro);
        pro.index(revision, files, Vec::new())
            .expect("pro corpus indexing cannot fail for an empty symbol set");
        self.pro = pro;
        self
    }

    /// Like `in_memory`, but the code domain is bound to the given source
    /// snapshots (e.g. an indexed working directory) and still carries the
    /// in-process shared graph (so `code.graph_status` answers and
    /// re-analysis restores from the store, like `in_memory`). The document
    /// domain is wired with the code architecture facts port, so
    /// `document.generate_architecture_doc` renders from the same index.
    pub fn with_code_sources(
        sources: Arc<dyn code_intelligence::service::SourceSnapshotPort>,
    ) -> Self {
        let mut services = Self::in_memory();
        let code = Arc::new(
            CodeIntelligenceService::new(Arc::new(UnifiedParser::new()), sources).with_graph_store(
                Arc::new(code_intelligence::persistence::InMemoryCodeGraphStore::new()),
            ),
        );
        services.code = Arc::clone(&code);
        services.document = Arc::new(
            DocumentService::new(
                Arc::new(DocumentParsers::new()),
                Arc::new(InMemoryDocuments::new()),
            )
            .with_architecture_port(Arc::new(ArchitectureFactsAdapter { code })),
        );
        services
    }

    /// Like `with_code_sources`, but the code domain is built with an
    /// explicit search / embedding policy (CodeGraph `--split-identifiers`,
    /// `--full-body-embedding`, `--graph-only`). The code domain still
    /// carries the in-process shared graph (so `code.graph_status` answers
    /// and re-analysis restores from the store, like `in_memory`).
    pub fn with_code_sources_policy(
        sources: Arc<dyn code_intelligence::service::SourceSnapshotPort>,
        policy: code_intelligence::search::SearchPolicy,
    ) -> Self {
        let code = Arc::new(
            CodeIntelligenceService::new(Arc::new(UnifiedParser::new()), sources)
                .with_search_policy(policy)
                .with_graph_store(Arc::new(
                    code_intelligence::persistence::InMemoryCodeGraphStore::new(),
                )),
        );
        let mut services = Self::in_memory();
        services.code = Arc::clone(&code);
        services.document = Arc::new(
            DocumentService::new(
                Arc::new(DocumentParsers::new()),
                Arc::new(InMemoryDocuments::new()),
            )
            .with_architecture_port(Arc::new(ArchitectureFactsAdapter { code })),
        );
        services
    }

    /// Like `with_code_sources_policy`, but the code domain is also bound to
    /// an embedding port + selected profile and the effective mode after the
    /// RAM gate (CodeGraph `--embedding-model` +
    /// `CODEGRAPH_SKIP_MEMORY_CHECK` parity). The code domain still carries
    /// the in-process shared graph (so `code.graph_status` answers and
    /// re-analysis restores from the store, like `in_memory`).
    pub fn with_embedding_backend(
        sources: Arc<dyn code_intelligence::service::SourceSnapshotPort>,
        policy: code_intelligence::search::SearchPolicy,
        embedder: Option<(Arc<dyn EmbeddingPort>, String)>,
        backend_mode: BackendMode,
    ) -> Self {
        Self::with_embedding_backend_and_parser(sources, policy, embedder, backend_mode, None)
    }

    /// Like [`Self::with_embedding_backend`], but the parser port is injected
    /// (for example a `CachingParser` over the project's parse cache). `None`
    /// keeps the built-in unified parser. The code domain still carries the
    /// in-process shared graph (so `code.graph_status` answers and
    /// re-analysis restores from the store, like `in_memory`).
    pub fn with_embedding_backend_and_parser(
        sources: Arc<dyn code_intelligence::service::SourceSnapshotPort>,
        policy: code_intelligence::search::SearchPolicy,
        embedder: Option<(Arc<dyn EmbeddingPort>, String)>,
        backend_mode: BackendMode,
        parser: Option<Arc<dyn code_intelligence::ParserPort>>,
    ) -> Self {
        let parser: Arc<dyn code_intelligence::ParserPort> =
            parser.unwrap_or_else(|| Arc::new(UnifiedParser::new()));
        let code = Arc::new(
            CodeIntelligenceService::new(parser, sources)
                .with_search_policy(policy)
                .with_embedding_backend(embedder, backend_mode)
                .with_graph_store(Arc::new(
                    code_intelligence::persistence::InMemoryCodeGraphStore::new(),
                )),
        );
        let mut services = Self::in_memory();
        services.code = Arc::clone(&code);
        services.document = Arc::new(
            DocumentService::new(
                Arc::new(DocumentParsers::new()),
                Arc::new(InMemoryDocuments::new()),
            )
            .with_architecture_port(Arc::new(ArchitectureFactsAdapter { code })),
        );
        // A gateway built through this constructor must report the same
        // honest LLM block as the other constructors: in a non-profile build
        // `with_llm_from_env` is a no-op, and in a profile build it replaces
        // the bare `unwired` with the runtime's block (naming the missing
        // variables when unconfigured) — so a delegated call (the daemon's
        // warm gateway, built through `cache::gateway`) and a local call
        // cannot diverge on `system.capabilities.llm`.
        services.with_llm_from_env()
    }
}

/// Adapter: fetch architecture facts from the code service.
///
/// Public so CLI-side pipelines (`ukma init`'s document stage) can render the
/// same facts through the same adapter the gateway wires — one renderer, not
/// two that can drift.
pub struct ArchitectureFactsAdapter {
    code: Arc<CodeIntelligenceService>,
}

impl ArchitectureFactsAdapter {
    /// Wrap a code service as an architecture-facts port.
    pub fn new(code: Arc<CodeIntelligenceService>) -> Self {
        Self { code }
    }

    /// Map a code-service failure into the document domain: a `NotFound`
    /// (the bound revision cannot be materialized — for example the snapshot
    /// has no ported-language code) is a *named refusal* about the revision,
    /// not a model gap; every other failure stays an honest
    /// `ModelUnavailable`.
    fn map_error(
        error: code_intelligence::CodeError,
    ) -> document_intelligence::domain::DocumentError {
        match error {
            code_intelligence::CodeError::NotFound { resource } => {
                document_intelligence::domain::DocumentError::NotFound { resource }
            }
            other => document_intelligence::domain::DocumentError::ModelUnavailable {
                profile: other.to_string(),
            },
        }
    }
}

impl document_intelligence::service::ArchitectureFactsPort for ArchitectureFactsAdapter {
    fn facts(
        &self,
        repository_id: &str,
        revision: &str,
    ) -> document_intelligence::domain::Result<document_intelligence::service::ArchitectureFacts>
    {
        use code_intelligence::domain::{EntryPointsQuery, HotPathsQuery, ModuleSummaryQuery};
        // Build the facts by calling the code service with a neutral context.
        // The document service checks its own scope; the adapter only renders.
        let ctx_code = ukma_contracts::RequestContext {
            request_id: "architecture-facts".to_string(),
            trace_id: "architecture-facts".to_string(),
            scope: ukma_contracts::ScopeRef {
                tenant_id: "default".to_string(),
                project_id: "default".to_string(),
                repo_id: None,
                workspace_id: None,
                agent_id: None,
                session_id: None,
            },
            principal_id: "architecture-facts".to_string(),
            scopes: vec!["code:read".to_string()],
            deadline_at: None,
            consistency: ukma_contracts::Consistency::ReadYourWrites,
            required_generation: None,
            snapshot_id: None,
            idempotency_key: None,
            expected_etag: None,
            delegation_token: None,
        };
        let modules = self
            .code
            .get_module_summary(
                &ctx_code,
                &ModuleSummaryQuery {
                    repository_id: repository_id.to_string(),
                    revision: revision.to_string(),
                    path_prefix: None,
                    page: code_intelligence::domain::PageRequest::default(),
                },
            )
            .map_err(ArchitectureFactsAdapter::map_error)?;
        let entry_points = self
            .code
            .find_entry_points(
                &ctx_code,
                &EntryPointsQuery {
                    repository_id: repository_id.to_string(),
                    revision: revision.to_string(),
                    page: code_intelligence::domain::PageRequest::default(),
                },
            )
            .map_err(ArchitectureFactsAdapter::map_error)?;
        let hot_paths = self
            .code
            .find_hot_paths(
                &ctx_code,
                &HotPathsQuery {
                    repository_id: repository_id.to_string(),
                    revision: revision.to_string(),
                    max_results: 10,
                },
            )
            .map_err(ArchitectureFactsAdapter::map_error)?;

        let mut section_titles = Vec::new();
        let mut sections = Vec::new();

        // Module summaries.
        let mut module_md = String::new();
        for module in modules.items.iter().take(20) {
            module_md.push_str(&format!(
                "- `{}`: {} files, {} symbols, {} functions\n",
                module.module, module.file_count, module.symbol_count, module.function_count
            ));
            for language in module.languages.iter().take(5) {
                module_md.push_str(&format!("  - {}: {}\n", language.language, language.count));
            }
        }
        if module_md.is_empty() {
            module_md = "No module summaries available.\n".to_string();
        }
        section_titles.push("Modules".to_string());
        sections.push(module_md);

        // Entry points.
        let mut ep_md = String::new();
        for entry in entry_points.items.iter().take(20) {
            ep_md.push_str(&format!(
                "- `{}` ({}) — {}\n",
                entry.name, entry.kind, entry.language
            ));
        }
        if ep_md.is_empty() {
            ep_md = "No entry points detected.\n".to_string();
        }
        section_titles.push("Entry points".to_string());
        sections.push(ep_md);

        // Hot paths.
        let mut hp_md = String::new();
        for hot in hot_paths.iter().take(10) {
            hp_md.push_str(&format!(
                "- `{}`: {} transitive callers ({} direct)\n",
                hot.name, hot.transitive_caller_count, hot.direct_caller_count
            ));
        }
        if hp_md.is_empty() {
            hp_md = "No hot paths detected.\n".to_string();
        }
        section_titles.push("Hot paths".to_string());
        sections.push(hp_md);

        Ok(document_intelligence::service::ArchitectureFacts {
            section_titles,
            sections,
        })
    }
}
/// The `system.capabilities` language block (ML-D2), projected entirely from
/// the memory service's existing runtime facts (no new measurement):
/// `analyzer` is the attached CJK analyser (name + version) or `null` for the
/// historical single-character granularity; `detection_languages` is the
/// detector's decided set (static); `embedding_model` is the active embedding
/// profile or `null` when no embedder is wired; `multilingual` is true when
/// language-aware retrieval (analyser or folding) is configured. It lives here
/// (the handlers root) so the `system.capabilities` binding in `system.rs`
/// stays within the handler god-file ceiling.
pub(crate) fn language_capability(memory: &MemoryService) -> Value {
    let analyzer = memory.cjk_analyzer().map(|analyser| {
        serde_json::json!({
            "name": analyser.name(),
            "version": analyser.version(),
        })
    });
    serde_json::json!({
        "analyzer": analyzer,
        "detection_languages": memory_domain::language::detection_languages(),
        "embedding_model": memory.embedding_model(),
        "multilingual": memory.cjk_analyzer().is_some() || memory.diacritic_fold(),
    })
}
pub fn build(services: &Services) -> Result<Gateway, String> {
    let mut gateway = Gateway::new().with_directory(Arc::clone(&services.directory));
    // §31.5 consistency: the published index generation travels on every
    // response (`index_generation`) and gates strict reads
    // (`required_generation` -> INDEX_STALE when they disagree).
    {
        let memory = Arc::clone(&services.memory);
        gateway = gateway.with_generation_source(Arc::new(move || memory.index_generation()));
    }
    register_code(&mut gateway, &services.code, &services.jobs)?;
    register_document(&mut gateway, &services.document, &services.jobs)?;
    register_database(&mut gateway, &services.database, &services.jobs)?;
    register_memory(&mut gateway, &services.memory, &services.jobs)?;
    // The `database.generate` content generator: the LLM-backed port when a
    // provider is configured, the deterministic rule-based one otherwise. The
    // port was designed for exactly this wiring; left unattached the operation
    // would keep answering from the development generator on a real deployment.
    #[cfg(feature = "db-content")]
    if let Some(provider) = ukma_composition::llm::llm_runtime().provider() {
        services
            .database
            .attach_content_generator(Arc::new(database::LlmContentGenerator::new(provider)));
    }
    // ADR-093: the chat surface (feature-gated; without the feature the
    // operation is absent and the registry's error set covers the rest).
    #[cfg(feature = "chat")]
    register_chat(&mut gateway, &services.memory)?;
    // ADR-094: the OAuth broker (in-process; the state does not survive a
    // restart — the development profile, stated plainly).
    register_oauth(&mut gateway, &services.oauth, &services.memory)?;
    register_trace(&mut gateway, &services.trace, &services.jobs)?;
    register_system(
        &mut gateway,
        &system::SystemDeps {
            document: &services.document,
            jobs: &services.jobs,
            memory: &services.memory,
            storage: &services.storage,
            llm: &services.llm,
            packs: &services.packs,
            directory: &services.directory,
            system_ops: &services.system_ops,
            code: &services.code,
        },
    )?;
    register_pro(&mut gateway, &services.pro)?;
    // W-1.4 (KANBAN-01..05): the kanban surface — board/card lifecycle
    // with the state-machine invariants.
    kanban::register_kanban(&mut gateway, &services.kanban)?;
    // W-5.9 (HOOK-01): the agent-log ingestion surface — the eight host
    // adapters with the two cursor semantics, gated by the authorization
    // chain.
    hooks::register_hooks(&mut gateway, &services.hooks)?;
    // W-4.5 (SKILL-01..05): the skill surface — the sole-mutation-entry
    // policy (create classifies the four sources; update/remove refused)
    // driving the five live handlers.
    skill::register_skill(&mut gateway, &services.skills)?;
    // MCP-01..04 (ADR-INT-008 track C): the MCP tool surface — all four
    // operations land (find / register / invoke / unregister). Registered
    // last: `mcp_tool.invoke` snapshots every other handler for its
    // dispatch, so a surface registered later would be unreachable through
    // it (`INTERNAL: no handler for ...`).
    register_mcp_tool(&mut gateway, &services.mcp_tools)?;
    // M9-S01: the durability boundary. A persistent domain writes its
    // canonical state after every successful mutating operation, on every
    // surface, without each handler remembering to call `flush()`. The memory
    // and document domains share the single post-commit slot: the hook drains
    // whichever persistent domains are wired (a dirty document set that is
    // empty costs one lock, no store write).
    let memory_persistent = services.memory.is_persistent();
    let document_persistent = services.document.is_persistent();
    if memory_persistent || document_persistent {
        let memory = Arc::clone(&services.memory);
        let document = Arc::clone(&services.document);
        gateway = gateway.with_post_commit(Arc::new(move |_operation: &str| {
            if memory_persistent {
                if let Err(error) = memory.flush() {
                    eprintln!("ukma: memory flush failed: {error}");
                }
            }
            if document_persistent {
                if let Err(error) = document.flush_persistence() {
                    eprintln!("ukma: document persistence flush failed: {error}");
                }
            }
        }));
    }
    Ok(gateway)
}

/// Build a gateway with the default in-memory services.
pub fn default_gateway() -> Gateway {
    // Local-trusted profile: the CLI/MCP stdio/LSP channel already
    // authenticated the caller, so the envelope's scopes are granted.
    crate::gateway::local_trusted(
        build(
            &Services::in_memory()
                .with_media_from_env()
                .with_db_drivers_from_env()
                .with_db_connections_from_config()
                .with_packs_from_env()
                .with_llm_from_env(),
        )
        .expect("the default handler set registers cleanly"),
    )
}

/// Connect every well-formed entry of the deployment database config under the
/// scope the file declares. Each outcome — connected, skipped for a missing
/// credential, refused by the service — is reported on stderr with a safe
/// reason; one bad entry never aborts the boot, and no line ever renders a
/// credential value.
fn auto_connect_configured(
    service: &DatabaseService,
    config: &database_intelligence::config::DbConfig,
) {
    let (tenant_id, project_id) = config.scope();
    let ctx = RequestContext {
        request_id: "db-config-boot".to_string(),
        trace_id: "trace-db-config".to_string(),
        scope: ScopeRef {
            tenant_id,
            project_id,
            repo_id: None,
            workspace_id: None,
            agent_id: None,
            session_id: None,
        },
        principal_id: "deployment-config".to_string(),
        scopes: vec![
            database_intelligence::service::SCOPE_CONNECT.to_string(),
            database_intelligence::service::SCOPE_READ.to_string(),
            database_intelligence::service::SCOPE_QUERY.to_string(),
        ],
        deadline_at: None,
        consistency: Consistency::Eventual,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    };
    for entry in &config.connections {
        if let Err(reason) = entry.validate() {
            eprintln!("ukma: db config entry skipped ({reason})");
            continue;
        }
        let credential = match entry.resolve_credential() {
            Ok(credential) => credential,
            Err(reason) => {
                eprintln!("ukma: db config entry skipped ({reason})");
                continue;
            }
        };
        let request = database_intelligence::domain::DatabaseConnect {
            connection_id: entry.connection_id.clone(),
            engine: entry.engine.clone(),
            endpoint: entry.endpoint.clone(),
            database: entry.database.clone(),
            credential,
        };
        match service.connect(&ctx, &request) {
            Ok(ack) => eprintln!(
                "ukma: db config connection `{}` ({}) ready (probe: {})",
                ack.connection.connection_id,
                entry.engine,
                ack.connection.last_probe.as_deref().unwrap_or("not probed")
            ),
            Err(error) => eprintln!("ukma: db config connection refused ({error})"),
        }
    }
}

macro_rules! bind {
    ($gateway:expr, $op:literal, $service:expr, $method:ident, $request:ty) => {{
        let service = Arc::clone($service);
        $gateway.register(
            $op,
            Arc::new(move |ctx: &OpContext, input: &Value| {
                typed(ctx, input, |request_context, request: $request| {
                    service
                        .$method(request_context, &request)
                        .map_err(from_domain)
                })
            }),
        )?;
    }};
}

/// Bind a Pro operation. Each Pro method takes `(&RequestContext, &str)` for
/// the operation key (`revision`, `file`, or `query`) and returns a JSON
/// payload. The key field is read from the request input.
macro_rules! bind_pro {
    ($gateway:expr, $op:literal, $service:expr, $method:ident, $field:literal) => {{
        let service = Arc::clone($service);
        $gateway.register(
            $op,
            Arc::new(move |ctx: &OpContext, input: &Value| {
                let request_context = ctx.to_request_context();
                let key = input
                    .get($field)
                    .and_then(Value::as_str)
                    .ok_or_else(|| {
                        GatewayError::invalid_schema(concat!($field, " is required"))
                    })?;
                service
                    .$method(&request_context, key)
                    .map_err(from_domain)
                    .map(|payload| GatewayOutcome::data(serde_json::json!({ "report": payload })))
            }),
        )?;
    }};
}

// One module per register_* group (GOD_FILE_REFACTOR_PLAN P4a).
mod code;
mod config_files;
mod config_unified;
mod database;
mod document;
pub mod hooks;
#[cfg(feature = "init-docs")]
pub mod init_documents;
pub mod kanban;
pub mod mcp_tool;
mod memory;
mod oauth;
mod pro;
pub mod skill;
pub mod system;
mod trace;

use code::register_code;
use database::register_database;
use document::register_document;
use mcp_tool::{register_mcp_tool, McpToolRegistry};
#[cfg(feature = "chat")]
use memory::register_chat;
use memory::register_memory;
use oauth::register_oauth;
use pro::register_pro;
use system::register_system;
use trace::register_trace;

fn job_record(
    request_context: &RequestContext,
    handle: &Value,
    kind: &str,
    cancellable: bool,
) -> JobRecord {
    JobRecord {
        job_id: handle
            .get("job_id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        tenant_id: request_context.scope.tenant_id.clone(),
        project_id: request_context.scope.project_id.clone(),
        kind: kind.to_string(),
        stage: handle
            .get("stage")
            .and_then(Value::as_str)
            .unwrap_or("queued")
            .to_string(),
        canonical_committed: false,
        cancellable,
        cancelled: false,
        diagnostics: Vec::new(),
    }
}

// -- code -------------------------------------------------------------------

// -- document ---------------------------------------------------------------

// -- memory -----------------------------------------------------------------

// -- traceability -----------------------------------------------------------

// -- system -----------------------------------------------------------------

/// RFC 3339 for a directory timestamp.
pub(crate) fn epoch_rfc3339(seconds: i64) -> String {
    memory_domain::time::format_rfc3339(seconds)
}

/// The identity surface is administrative: a caller needs `system:manage`.
fn require_manage(ctx: &OpContext) -> Result<(), GatewayError> {
    ctx.require(&["system:manage"])
}

/// Account / user / key / ACL administration requires `system:key_admin`
/// (ADR-068); metrics/settings management (`system:manage`) never implies it.
fn require_key_admin(ctx: &OpContext) -> Result<(), GatewayError> {
    ctx.require(&["system:key_admin"])
}

/// Map a directory refusal onto the registered error set.
fn directory_error(error: ukma_security::DirectoryError) -> GatewayError {
    GatewayError::new(error.code(), error.to_string(), false)
}

/// Map a pack refusal onto the registered error set.
fn pack_error(error: ukma_pack::PackError) -> GatewayError {
    GatewayError::new(error.code(), error.message(), false)
}

/// The key used to seal and open packs, when one is configured.
///
/// Absent is not an error here: an unencrypted pack is a legitimate export. A
/// caller who *asks* for encryption gets `ENCRYPTION_UNAVAILABLE` from the pack
/// layer instead of a pack sealed with nothing.
fn pack_cipher() -> Option<ukma_crypto::Cipher> {
    ukma_crypto::Cipher::from_env().ok().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest;

    /// RM-E6: the retry hint is the contract's table, code for code.
    #[test]
    fn the_retry_hint_equals_the_contract_table() {
        for (code, retryable) in ukma_contracts::generated::errors::RETRYABILITY {
            assert_eq!(
                retryable_code(code),
                *retryable,
                "retryable_code({code}) must equal the registry's flag"
            );
        }
        // An unlisted code is not retryable (never a default `true`).
        assert!(!retryable_code("TOTALLY_UNLISTED_CODE"));
        // The retired hand-written entry: the closed registry does not
        // declare RESOURCE_EXHAUSTED, so the generated table answers false.
        assert!(!retryable_code("RESOURCE_EXHAUSTED"));
    }

    #[test]
    fn a_mutating_document_operation_flushes_the_persistence_port() {
        use document_intelligence::service::{
            DocumentPersistenceError, DocumentPersistencePort, PersistedDocument,
        };
        use std::sync::Mutex;

        /// A port that records every write, so the test can assert the
        /// durability boundary fired.
        #[derive(Default)]
        struct RecordingPort {
            records: Mutex<Vec<PersistedDocument>>,
        }

        impl DocumentPersistencePort for RecordingPort {
            fn put_document(
                &self,
                record: &PersistedDocument,
            ) -> Result<(), DocumentPersistenceError> {
                self.records.lock().expect("port").push(record.clone());
                Ok(())
            }
            fn load_scope(
                &self,
                _tenant_id: &str,
                _project_id: &str,
            ) -> Result<Vec<PersistedDocument>, DocumentPersistenceError> {
                Ok(self.records.lock().expect("port").clone())
            }
            fn put_tombstone(
                &self,
                _tenant_id: &str,
                _project_id: &str,
                _document_id: &str,
            ) -> Result<(), DocumentPersistenceError> {
                Ok(())
            }
            fn load_tombstones(
                &self,
                _tenant_id: &str,
                _project_id: &str,
            ) -> Result<Vec<String>, DocumentPersistenceError> {
                Ok(Vec::new())
            }
        }

        // A real file for the file-document source to read (the thread name
        // is sanitized: a test thread can carry `:`, illegal in a Windows
        // path).
        let safe: String = std::thread::current()
            .name()
            .unwrap_or("test")
            .chars()
            .filter(|ch| ch.is_alphanumeric())
            .collect();
        let dir =
            std::env::temp_dir().join(format!("ukma-gw-docflush-{}-{safe}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let file = dir.join("spec.md");
        std::fs::write(&file, "# Spec\n\nthe system must persist every ingest.\n")
            .expect("writes the fixture");

        let port = Arc::new(RecordingPort::default());
        let services = Services::in_memory()
            .with_file_documents()
            .with_document_persistence(Arc::clone(&port) as _);
        // Local-trusted profile: the test drives the gateway directly with the
        // dev context, whose scopes the envelope names.
        let gateway = crate::gateway::local_trusted(build(&services).expect("the gateway builds"));

        let request = ukma_contracts::RequestEnvelope {
            api_version: "1.2.3".into(),
            operation: "document.ingest".to_string(),
            context: crate::stdio::dev_context(
                "test",
                "document.ingest",
                &["document:read", "document:index"],
            ),
            input: serde_json::json!({
                "source": {
                    "source_uri": file.to_string_lossy(),
                    "media_type": "text/markdown",
                    "content_hash": "",
                    "revision": "rev-1",
                    "language_hint": null,
                    "artifact_ref": file.to_string_lossy(),
                },
                "parser_profile": "markdown/1",
                "include_images": false,
                "asynchronous": true,
            }),
        };
        let response = gateway.dispatch(request);
        assert!(
            response.error.is_none(),
            "the ingest succeeds: {:?}",
            response.error
        );

        let records = port.records.lock().expect("port");
        assert_eq!(
            records.len(),
            1,
            "the post-commit flush persisted the ingested document"
        );
        assert!(
            !records[0].blocks.is_empty(),
            "the persisted record carries the parsed blocks"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn every_registered_operation_has_a_handler() {
        use std::collections::BTreeSet;

        let gateway = default_gateway();
        // Staged rollout (SCHEMA_CLOSED): these operations are registered ahead
        // of implementation and gain their handlers as each W-ID lands. The
        // set shrinks monotonically.
        const PENDING_WID_OPS: &[&str] = &[
            "code.branch_rescan",
            "compile.compile",
            "compile.memory_consolidate",
            "memory.code_link",
            "memory.code_unlink",
            "traceability.revalidation_policy_set",
            "document.design_gaps",
            "document.verify_design",
            "system.run_tool",
            "gateway.recall_policy_set",
            "gateway.replay",
            "gateway.save",
            "gateway.compact",
        ];
        let total = manifest::DOMAIN_OPERATION_COUNT + manifest::SYSTEM_OPERATION_COUNT;

        // Self-enforcing: if a pending W-ID op gains a handler, it must be
        // removed from `PENDING_WID_OPS`.
        let stale: Vec<&str> = PENDING_WID_OPS
            .iter()
            .copied()
            .filter(|id| gateway.is_registered(id))
            .collect();
        assert!(
            stale.is_empty(),
            "a pending W-ID op already has a handler (remove it from PENDING_WID_OPS): {stale:?}"
        );

        // ADR-093: without the `chat` feature the chat handler is absent
        // by design; the registry's error set covers calls to it. The
        // expected set is built per-configuration so `expected` is never
        // conditionally mutated (a `mut` + `#[cfg]` insert would trip
        // `unused_mut` on the feature where the insert is compiled out).
        let expected: BTreeSet<&str> = {
            let base: BTreeSet<&str> = PENDING_WID_OPS.iter().copied().collect();
            #[cfg(feature = "chat")]
            {
                assert_eq!(gateway.registered().len(), total - PENDING_WID_OPS.len());
                base
            }
            #[cfg(not(feature = "chat"))]
            {
                let mut set = base;
                set.insert("memory.chat");
                assert_eq!(
                    gateway.registered().len(),
                    total - PENDING_WID_OPS.len() - 1
                );
                set
            }
        };
        assert_eq!(BTreeSet::from_iter(gateway.unhandled()), expected);
    }

    /// RM-E8: a registered operation this build carries no handler for answers
    /// with its own named code (`CAPABILITY_UNAVAILABLE`), not `INTERNAL`: the
    /// code is in the operation's declared error set (so the gateway never
    /// normalises it away), the refusal is non-retryable, and an unauthorized
    /// caller is still refused with `FORBIDDEN` first.
    #[test]
    fn a_registered_operation_without_a_handler_answers_capability_unavailable() {
        use ukma_contracts::RequestEnvelope;

        const PENDING: &[&str] = &[
            "code.branch_rescan",
            "compile.compile",
            "compile.memory_consolidate",
            "memory.code_link",
            "memory.code_unlink",
            "traceability.revalidation_policy_set",
            "document.design_gaps",
            "document.verify_design",
            "system.run_tool",
            "gateway.recall_policy_set",
            "gateway.replay",
            "gateway.save",
            "gateway.compact",
        ];

        fn envelope(operation: &str, scopes: Vec<String>) -> RequestEnvelope<serde_json::Value> {
            RequestEnvelope {
                api_version: "1.2.3".to_string(),
                operation: operation.to_string(),
                context: RequestContext {
                    request_id: "req-e8".to_string(),
                    trace_id: "trace-e8".to_string(),
                    scope: ScopeRef {
                        tenant_id: "tenant-e8".to_string(),
                        project_id: "project-e8".to_string(),
                        repo_id: None,
                        workspace_id: None,
                        agent_id: None,
                        session_id: None,
                    },
                    principal_id: "principal-e8".to_string(),
                    scopes,
                    deadline_at: None,
                    consistency: Consistency::Eventual,
                    required_generation: None,
                    snapshot_id: None,
                    idempotency_key: Some("idem-e8".to_string()),
                    expected_etag: Some("\"etag-e8\"".to_string()),
                    delegation_token: None,
                },
                input: serde_json::json!({}),
            }
        }

        let gateway = default_gateway();
        for operation in PENDING {
            let spec = ukma_contracts::generated::OPERATIONS
                .iter()
                .find(|spec| spec.operation_id == *operation)
                .expect("registered operation");
            assert!(
                spec.error_codes.contains(&"CAPABILITY_UNAVAILABLE"),
                "{operation} must declare CAPABILITY_UNAVAILABLE"
            );

            let granted: Vec<String> = spec
                .required_scopes
                .iter()
                .map(|scope| (*scope).to_string())
                .collect();
            let response = gateway.dispatch(envelope(operation, granted));
            assert_eq!(
                response.status,
                ukma_contracts::ResponseStatus::Error,
                "{operation}"
            );
            let error = response.error.expect("an error envelope");
            assert_eq!(
                error.code, "CAPABILITY_UNAVAILABLE",
                "{operation} must answer with the named capability code"
            );
            assert!(
                !error.retryable,
                "{operation}: a missing handler is not retryable"
            );
            assert!(
                error.safe_message.contains(operation),
                "{operation}: the message names the operation, got `{}`",
                error.safe_message
            );

            // Authorization first: without the scopes the same call is FORBIDDEN,
            // never a capability answer that would reveal the missing handler.
            let response = gateway.dispatch(envelope(operation, Vec::new()));
            let error = response.error.expect("an error envelope");
            assert_eq!(error.code, "FORBIDDEN", "{operation}");
        }
    }

    #[test]
    #[cfg(not(feature = "chat"))]
    fn a_call_to_the_absent_chat_surface_uses_the_registry_error_set() {
        use ukma_contracts::RequestEnvelope;

        let gateway = default_gateway();
        let request = RequestEnvelope {
            api_version: "1.2.3".into(),
            operation: "memory.chat".to_string(),
            context: crate::stdio::dev_context("test", "memory.chat", &["memory:read"]),
            input: serde_json::json!({ "message": "hello" }),
        };
        let response = gateway.dispatch(request);
        let error = response
            .error
            .expect("the call to the absent surface fails");
        // RM-E8: a registered operation this build carries no handler for answers
        // with its own named code (`CAPABILITY_UNAVAILABLE`), never `INTERNAL` —
        // the same contract the sibling test above pins for every pending W-ID
        // operation. This test asserted `INTERNAL` until OP-C3's check command
        // (`cargo test -p ukma-mcp --all-targets`) compiled the non-`chat`
        // configuration for the first time in a while: the workspace build gets
        // `chat` through `apps/ukma-server`, so the `#[cfg(not(feature = "chat"))]`
        // branch is only built standalone.
        assert_eq!(error.code, "CAPABILITY_UNAVAILABLE");
        assert!(error.safe_message.contains("memory.chat"));
        assert!(
            !error.retryable,
            "a capability this build does not carry is not retryable"
        );
    }

    #[test]
    fn the_job_index_is_scoped_and_cancellable_only_once() {
        let index = JobIndex::new();
        index.record(JobRecord {
            job_id: "job-1".into(),
            tenant_id: "tenant-a".into(),
            project_id: "project-b".into(),
            kind: "document.ingest".into(),
            stage: "ready".into(),
            canonical_committed: true,
            cancellable: true,
            cancelled: false,
            diagnostics: vec![],
        });
        assert_eq!(index.len(), 1);
        assert!(index.get("tenant-z", "project-b", "job-1").is_none());
        assert!(index.get("tenant-a", "project-b", "job-1").is_some());

        let cancelled = index.cancel("tenant-a", "project-b", "job-1").unwrap();
        assert!(cancelled.cancelled);
        assert!(cancelled.canonical_committed);
        assert_eq!(
            index
                .cancel("tenant-a", "project-b", "nope")
                .unwrap_err()
                .code,
            "JOB_NOT_FOUND"
        );

        let mut finished = JobRecord {
            job_id: "job-2".into(),
            tenant_id: "tenant-a".into(),
            project_id: "project-b".into(),
            kind: "memory.consolidation".into(),
            stage: "committed".into(),
            canonical_committed: true,
            cancellable: false,
            cancelled: false,
            diagnostics: vec![],
        };
        index.record(finished.clone());
        assert_eq!(
            index
                .cancel("tenant-a", "project-b", "job-2")
                .unwrap_err()
                .code,
            "JOB_NOT_CANCELLABLE"
        );
        finished.cancelled = false;
    }

    #[test]
    fn an_empty_job_id_is_replaced_with_a_generated_one() {
        let index = JobIndex::new();
        index.record(JobRecord {
            job_id: String::new(),
            tenant_id: "tenant-a".into(),
            project_id: "project-b".into(),
            kind: "k".into(),
            stage: "queued".into(),
            canonical_committed: false,
            cancellable: true,
            cancelled: false,
            diagnostics: vec![],
        });
        assert!(!index.is_empty());
    }

    #[test]
    fn retryable_codes_follow_the_error_registry() {
        assert!(retryable_code("INDEX_STALE"));
        assert!(retryable_code("STORAGE_COMMIT_UNKNOWN"));
        assert!(!retryable_code("FORBIDDEN"));
        assert!(!retryable_code("ETAG_MISMATCH"));
    }
}
