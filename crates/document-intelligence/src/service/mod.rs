//! Document Intelligence service: the 14 operations (DAPI-01..14), requirement
//! extraction (`P4-WP3`), review (`P4-WP4`) and consistency/compare/span
//! (`P4-WP5`).
//!
//! Invariants the code enforces (not just documents):
//! - the parsed document is a derived projection; the artifact plus the parsed
//!   blocks are retained, so `invalidate_revision` is stale-not-delete;
//! - a requirement produced by an extractor is always `candidate`/`unverified`;
//!   only `review_requirement` moves it, it needs evidence, and an approved
//!   candidate cannot be re-reviewed without a new revision;
//! - a document with unparsed regions is never reported as `complete`;
//! - cross-tenant/project reads and relation extraction are refused explicitly.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use indexing_engine::{GenerationPointer, JobError, JobManager, Stage};
use sha2::{Digest, Sha256};
use storage_ports::{OutboxEvent, OutboxPort};
use ukma_contracts::{RequestContext, ScopeRef};

use crate::domain::{
    build_page, ArchitectureDoc, BlockKind, CancelJob, ChangeReceipt, ConsistencyCategory,
    ConsistencyFinding, ConsistencyReport, ContextLevel, DescribeMedia, DocChange, DocChangeKind,
    DocCompleteness, DocDeletionReceipt, DocDiff, DocSourceSummary, DocumentBlock,
    DocumentDownload, DocumentDownloadView, DocumentError, DocumentIngest, DocumentLayers,
    DocumentLayersResult, DocumentManifest, DocumentRevisionDiff, DocumentSource, DocumentView,
    ExtractRelations, ExtractRequirements, ExtractedRelation, GenerateArchitectureDoc, GetDocument,
    GetJob, GetSourceSpan, InvalidateDocumentRevision, JobHandle, JobView, ListDocSources,
    ListRequirements, MediaDescription, MediaFormat, MediaProvenance, NormativeStrength, Page,
    ParseDiagnostic, ParsePreview, ParseStatus, ReindexDocReport, ReindexDocument, ReindexMode,
    ReindexReport, ReindexResult, ReindexSystem, RemoveDocSource, RequirementCandidate,
    RequirementReviewResult, RequirementStatus, Result, ReviewDecision, ReviewRequirement,
    SearchDocument, SearchHit, Severity, SourceSpanView, Span, ValidationState, VerifyConsistency,
};
use crate::media::{
    capability_unavailable, derived_artifact_ref, now_secs, require_accepted, rfc3339_utc,
    DerivedArtifactPort, MediaCapability, MediaProvider, MediaSpec, DEFAULT_MAX_COST_UNITS,
    MAX_MEDIA_BYTES,
};
use crate::parsers::{Anchor, DocLink, DocumentParserPort, ParseLimits};

/// Scope to read documents.
pub const SCOPE_READ: &str = "document:read";
/// Scope to ingest documents.
pub const SCOPE_INDEX: &str = "document:index";
/// Scope to run analysis (preview, extraction, consistency).
pub const SCOPE_ANALYZE: &str = "document:analyze";
/// Scope to review requirements.
pub const SCOPE_REVIEW: &str = "document:review";
/// Scope to invalidate revisions.
pub const SCOPE_INDEX_ADMIN: &str = "document:index_admin";

/// Highest number of bytes `parse_preview` and `get_source_span` will return.
pub const MAX_PREVIEW_BYTES: u64 = 16 * 1024 * 1024;

/// The only extractor profile this build ships.
pub const EXTRACTOR_PROFILE: &str = "normative-keyword/1";

/// The environment variable that turns on read-root confinement for the
/// file-backed document source (U6 path refusal). Unset (or blank) keeps the
/// unconfined development posture; see
/// [`crate::file_source::FileDocumentSourcePort::from_env`].
pub const ENV_DOC_READ_ROOT: &str = "UKMA_DOC_READ_ROOT";

mod architecture_doc;
mod consistency;
mod import;
mod ingest;
mod inmemory_artifacts;
mod media;
mod metadata;
mod persistence;
mod queries;
mod reindex;
mod relations;
mod requirements;
mod revisions;
mod search;
mod sources;
pub mod untrusted_gate;
mod watches;

pub use import::ImportedSource;
pub use inmemory_artifacts::{DocumentAuthorizer, InMemoryDocuments, ScopeAuthorizer};
pub use persistence::{
    DocumentPersistenceError, DocumentPersistencePort, PersistedDocument, RestoreReport,
};

// ---------------------------------------------------------------------------
// Ports
// ---------------------------------------------------------------------------

/// Read artifact bytes for a document source.
pub trait DocumentSourcePort: Send + Sync {
    /// Read and return the artifact, verifying `source.content_hash`.
    fn read(&self, source: &DocumentSource) -> Result<Vec<u8>>;
}

/// Architecture facts rendered into an architecture document. The document
/// domain never sees code types: the values are pre-rendered markdown
/// sections plus section titles (ports keep the domain independent).
#[derive(Debug, Clone, Default)]
pub struct ArchitectureFacts {
    /// Section titles in order (paired 1:1 with `sections`).
    pub section_titles: Vec<String>,
    /// Pre-rendered markdown sections.
    pub sections: Vec<String>,
}

/// Port: fetch architecture facts for a code revision. The gateway wires
/// the adapter (the code-intelligence service fills the rows); without a
/// wired port the operation fails with `MODEL_UNAVAILABLE`.
pub trait ArchitectureFactsPort: Send + Sync {
    /// Facts for one repository revision.
    fn facts(&self, repository_id: &str, revision: &str) -> Result<ArchitectureFacts>;
}

// ---------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub(crate) struct DocIndex {
    scope: ScopeRef,
    document_id: String,
    source: DocumentSource,
    blocks: Vec<DocumentBlock>,
    diagnostics: Vec<ParseDiagnostic>,
    anchors: Vec<Anchor>,
    links: Vec<DocLink>,
    completeness: DocCompleteness,
    parser_id: String,
    parser_version: String,
    requirements: BTreeMap<String, RequirementCandidate>,
    etag: String,
    stale: bool,
    generation: String,
    /// Parsed bytes retained for `get_source_span`.
    artifact: Vec<u8>,
    /// Set when the blocks were derived from media (ADR-073).
    media: Option<MediaProvenance>,
    /// Content metadata tags (ADR-108, S09): sorted, <= 32, no `ukma.*`.
    tags: BTreeSet<String>,
    /// Content metadata attributes (ADR-108, S09): no `ukma.*` keys, values
    /// <= 4 KiB.
    attrs: BTreeMap<String, String>,
    /// Cached count of blocks whose parse_status != Complete (O(1) partial_ratio).
    unparsed_count: u32,
    /// Metadata revision counter: a set that changes nothing still rewrites
    /// the same value, but one that changes the metadata advances the
    /// document's revision identity (etag), so a snapshot taken afterwards
    /// points at a distinct revision.
    metadata_revision: u64,
}

impl DocIndex {
    fn block(&self, id: &str) -> Option<&DocumentBlock> {
        self.blocks.iter().find(|block| block.id == id)
    }

    pub(crate) fn heading_of(&self, block: &DocumentBlock) -> Option<&DocumentBlock> {
        block
            .parent_id
            .as_ref()
            .and_then(|parent| self.block(parent))
            .filter(|parent| parent.kind == BlockKind::Heading)
            .or_else(|| {
                block
                    .parent_id
                    .as_ref()
                    .and_then(|parent| self.block(parent))
                    .and_then(|parent| self.heading_of(parent))
            })
    }

    fn partial_ratio(&self) -> u8 {
        if self.blocks.is_empty() {
            return 100;
        }
        ((self.unparsed_count as usize * 100) / self.blocks.len()) as u8
    }

    /// Recompute the cached unparsed count (call after blocks are mutated).
    pub(crate) fn recompute_unparsed_count(&mut self) {
        self.unparsed_count = self
            .blocks
            .iter()
            .filter(|block| block.parse_status != ParseStatus::Complete)
            .count() as u32;
    }
}

#[derive(Debug, Default)]
pub(crate) struct ServiceState {
    documents: BTreeMap<String, DocIndex>,
    /// Durable tombstones for removed document sources (DAPI-15).
    removed: BTreeMap<String, RemovedDoc>,
    /// Documents mutated since the last persistence flush (see `persistence`).
    /// The gateway's post-commit hook drains them; a mutation marks its
    /// document, the flush writes the records.
    dirty_docs: BTreeSet<String>,
    /// Removed document ids (with their owning scope) pending a tombstone
    /// write through the persistence port.
    dirty_removed: BTreeMap<String, ScopeRef>,
    jobs: JobManager,
    job_documents: BTreeMap<String, String>,
    job_scopes: BTreeMap<String, ScopeRef>,
    job_requests: BTreeMap<String, DocumentIngest>,
    /// In-scope document lists of begun-but-not-completed system reindex jobs
    /// (`begin_system_reindex` records them; `complete_system_reindex` takes
    /// them out and walks). The async seam: the job id is a fact before the
    /// walk starts, so a concurrent `system.cancel_job` can target it.
    pending_reindexes: BTreeMap<String, Vec<String>>,
    dedup: BTreeMap<String, String>,
    idempotency: BTreeMap<String, (String, String)>,
    /// Registered remote-resource watches (ADR-084, S11).
    watches: BTreeMap<String, WatchRegistration>,
    generation: GenerationPointer,
    sequence: u64,
}

/// A durable tombstone for a removed document source (DAPI-15): it keeps the
/// deletion observable (repeated removals are `ALREADY_DELETED`) and the
/// idempotent replayable.
#[derive(Debug, Clone)]
struct RemovedDoc {
    /// Scope that owned the document.
    scope: ScopeRef,
    /// Blocks that were removed.
    block_count: u32,
}

impl ServiceState {
    pub(crate) fn next_sequence(&mut self) -> u64 {
        self.sequence += 1;
        self.sequence
    }

    pub(crate) fn view_of(&self, watch_id: &str) -> Option<WatchView> {
        let watch = self.watches.get(watch_id)?;
        Some(WatchView {
            watch_id: watch.watch_id.clone(),
            url: watch.url.clone(),
            source_ref: watch.source_ref.clone(),
            schedule_seconds: watch.schedule_seconds,
            stale: watch.stale,
            last_revision: watch.last_revision.clone(),
        })
    }
}

/// Compare two scopes using the derived `PartialEq`.
#[inline]
pub(crate) fn scope_eq(left: &ScopeRef, right: &ScopeRef) -> bool {
    left == right
}

/// Guess a document media type from a watched url's extension using
/// `mime_guess`, defaulting to markdown (the dominant remote-resource format
/// in ADR-084's examples).
pub(crate) fn media_type_for_url(url: &str) -> String {
    let path = url.split('?').next().unwrap_or(url);
    let guessed = mime_guess::from_path(path).first_or_octet_stream();
    let mime_str = guessed.to_string();
    if mime_str == "text/plain" || mime_str == "application/octet-stream" {
        // Fall back to markdown for unrecognised extensions.
        "text/markdown".to_string()
    } else {
        mime_str
    }
}

/// Floor for a watch schedule (ADR-084, S11): shorter than five minutes would
/// hammer the remote source.
pub const WATCH_SCHEDULE_FLOOR_SECONDS: u64 = 300;

/// A registered remote-resource watch (ADR-084, S11).
#[derive(Debug, Clone)]
pub struct WatchRegistration {
    /// Stable watch id.
    pub watch_id: String,
    /// Owner scope.
    pub scope: ScopeRef,
    /// Remote url being watched.
    pub url: String,
    /// Local artifact ref the refresh re-ingests from.
    pub source_ref: String,
    /// Seconds between refreshes (>= `WATCH_SCHEDULE_FLOOR_SECONDS`).
    pub schedule_seconds: u64,
    /// When the next refresh is due.
    pub next_due_at: i64,
    /// Last observed content hash; `None` until the first refresh.
    pub last_revision: Option<String>,
    /// `true` after a failed refresh, until the next success.
    pub stale: bool,
}

/// A watch as a caller sees it.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct WatchView {
    /// The watch id.
    pub watch_id: String,
    /// The url being watched.
    pub url: String,
    /// The artifact ref the refresh re-ingests from.
    pub source_ref: String,
    /// Seconds between refreshes.
    pub schedule_seconds: u64,
    /// Whether the last refresh failed.
    pub stale: bool,
    /// Last observed content hash; `None` until the first refresh.
    pub last_revision: Option<String>,
}

/// What one `watch_refresh` pass did (ADR-084).
#[derive(Debug, Clone)]
pub struct WatchRefreshReport {
    /// Human-readable summary.
    pub summary: String,
    /// Due watches that were refreshed (or failed).
    pub touched: u64,
    /// Where the next run should resume.
    pub checkpoint: Option<String>,
}

/// Reference implementation of the Document Intelligence domain service.
pub struct DocumentService {
    parser: Arc<dyn DocumentParserPort>,
    sources: Arc<dyn DocumentSourcePort>,
    authorizer: Arc<dyn DocumentAuthorizer>,
    architecture: Option<Arc<dyn ArchitectureFactsPort>>,
    /// Media capabilities (ADR-073). Absent means this deployment offers none.
    media: Option<Arc<dyn MediaProvider>>,
    /// Where a derivation is written. Paired with `media`: a provider without a
    /// place to store its output would have to return text with no provenance.
    derived: Option<Arc<dyn DerivedArtifactPort>>,
    /// Durable event sink for `document.watch.*` events (ADR-084). Absent means
    /// refreshes still run, they just publish nowhere. Attachable after
    /// construction (the same seam as `persistence`): the live index is built
    /// before the deployment knows its outbox.
    outbox: Mutex<Option<Arc<dyn OutboxPort>>>,
    /// The deployment's wall clock (ADR-084 seam): watch due-times are
    /// `clock() + schedule`, so a deployment — or a test — offers one clock to
    /// both the registration and the refresh pass.
    clock: Box<dyn Fn() -> i64 + Send + Sync>,
    /// The durability seam for the live index (see `persistence`). `None` is
    /// the development profile: ingest answers, nothing survives the process.
    /// Attachable after construction — the live index is built before the
    /// deployment knows its store.
    persistence: Mutex<Option<Arc<dyn DocumentPersistencePort>>>,
    state: Mutex<ServiceState>,
    /// External cancel gate for long-running system operations (e.g. `system.reindex`).
    /// When set, the operation stops before the next document and records `cancelled: true`.
    cancel: Option<Arc<AtomicBool>>,
    /// Opt-in untrusted-input scan (U6): when set, ingested text passes the
    /// injection-needle scan and a hit is a named refusal. Off by default —
    /// the gate only runs when a deployment opts in.
    untrusted_scan: bool,
}

impl std::fmt::Debug for DocumentService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DocumentService").finish()
    }
}

impl DocumentService {
    /// Service over a parser port and an artifact port.
    pub fn new(parser: Arc<dyn DocumentParserPort>, sources: Arc<dyn DocumentSourcePort>) -> Self {
        Self {
            parser,
            sources,
            authorizer: Arc::new(ScopeAuthorizer),
            architecture: None,
            media: None,
            derived: None,
            outbox: Mutex::new(None),
            clock: Box::new(now_secs),
            persistence: Mutex::new(None),
            state: Mutex::new(ServiceState::default()),
            cancel: None,
            untrusted_scan: false,
        }
    }

    /// Attach an external cancel gate so long-running system operations (e.g.
    /// `system.reindex`) stop before the next document once the gate is set.
    pub fn with_cancel_signal(mut self, gate: Arc<AtomicBool>) -> Self {
        self.cancel = Some(gate);
        self
    }

    /// Opt in to the untrusted-input scan (U6): ingested text passes the
    /// injection-needle scan, and a hit is a named refusal (which needle
    /// fired). Off by default — the default ingest posture is unchanged.
    pub fn with_untrusted_scan(mut self, enabled: bool) -> Self {
        self.untrusted_scan = enabled;
        self
    }

    /// Wire the durable event sink (enables `document.watch.*` event
    /// publication, ADR-084).
    pub fn with_outbox(mut self, outbox: Arc<dyn OutboxPort>) -> Self {
        self.outbox = Mutex::new(Some(outbox));
        self
    }

    /// Attach the durable event sink after construction (the seam the
    /// production wiring uses: the document service is built before the
    /// deployment resolves its outbox). A second attach is refused — two
    /// sinks would split the event truth.
    ///
    /// Returns `true` when the sink was attached, `false` when one is already
    /// attached.
    pub fn attach_outbox(&self, outbox: Arc<dyn OutboxPort>) -> bool {
        let mut slot = self.outbox.lock().expect("document outbox slot poisoned");
        if slot.is_some() {
            return false;
        }
        *slot = Some(outbox);
        true
    }

    /// Publish one registered document event on the deployment's outbox
    /// (RM-E1).
    ///
    /// A `None` outbox is an honest no-op (in-memory mode); a refused enqueue
    /// never aborts the operation that already succeeded (INV-06) — the same
    /// contract the watch pass follows. Payloads are closed (§40.6): ids,
    /// kinds and counters, never document text.
    pub(super) fn publish(
        &self,
        scope: &ScopeRef,
        event_type: &str,
        aggregate_ref: &str,
        aggregate_revision: u64,
        payload: serde_json::Value,
    ) {
        if let Some(outbox) = self.outbox.lock().ok().and_then(|slot| slot.clone()) {
            let _ = outbox.enqueue(
                scope,
                OutboxEvent {
                    event_id: format!("{event_type}:{aggregate_ref}:{aggregate_revision}"),
                    event_type: event_type.to_string(),
                    event_version: 1,
                    aggregate_ref: aggregate_ref.to_string(),
                    aggregate_revision,
                    payload,
                    idempotency_key: None,
                },
            );
        }
    }

    /// Offer the deployment's wall clock (ADR-084 seam). The same clock the
    /// `watch_refresh` runner is driven by, so a watch's due time is a fact
    /// of that clock, not of the process boot time.
    pub fn with_clock(mut self, clock: impl Fn() -> i64 + Send + Sync + 'static) -> Self {
        self.clock = Box::new(clock);
        self
    }

    /// Replace the authorizer.
    pub fn with_authorizer(mut self, authorizer: Arc<dyn DocumentAuthorizer>) -> Self {
        self.authorizer = authorizer;
        self
    }

    /// Wire the architecture facts port (enables `generate_architecture_doc`).
    pub fn with_architecture_port(mut self, port: Arc<dyn ArchitectureFactsPort>) -> Self {
        self.architecture = Some(port);
        self
    }

    /// Wire the media capabilities (enables `describe_media`, ADR-073).
    ///
    /// Both halves are required: a provider with nowhere to write its derivation
    /// would have to hand back text that no `ukma://` address can reach.
    pub fn with_media(
        mut self,
        provider: Arc<dyn MediaProvider>,
        artifacts: Arc<dyn DerivedArtifactPort>,
    ) -> Self {
        self.media = Some(provider);
        self.derived = Some(artifacts);
        self
    }

    /// Capabilities this deployment offers, for a caller that wants to know
    /// before it asks.
    pub fn media_capabilities(&self) -> Vec<MediaCapability> {
        if self.derived.is_none() {
            return Vec::new();
        }
        self.media
            .as_ref()
            .map(|provider| provider.capabilities())
            .unwrap_or_default()
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, ServiceState> {
        self.state.lock().expect("document service state poisoned")
    }

    // -- ADR-084, S11: remote-resource watches -------------------------------
}

/// Normative strength from the keywords the sentence actually contains.
pub fn normative_strength(sentence: &str) -> NormativeStrength {
    let lower = sentence.to_ascii_lowercase();
    let has_word = |word: &str| -> bool {
        lower
            .split(|ch: char| !ch.is_alphanumeric() && ch != '\'')
            .any(|token| token == word)
    };
    if has_word("must") || has_word("shall") || has_word("required") {
        NormativeStrength::Must
    } else if has_word("should") || has_word("recommended") {
        NormativeStrength::Should
    } else if has_word("may") || has_word("optional") || has_word("can") {
        NormativeStrength::May
    } else {
        NormativeStrength::Unknown
    }
}

pub(crate) fn extract_requirement_id(sentence: &str) -> Option<String> {
    for token in sentence.split(|ch: char| ch.is_whitespace() || ch == ',' || ch == ';') {
        let trimmed = token.trim_matches(|ch: char| !ch.is_alphanumeric() && ch != '-');
        if trimmed.len() < 3 {
            continue;
        }
        let mut parts = trimmed.splitn(2, '-');
        let prefix = parts.next().unwrap_or_default();
        let Some(number) = parts.next() else {
            continue;
        };
        if prefix.len() >= 2
            && prefix.chars().all(|ch| ch.is_ascii_uppercase())
            && number.len() >= 2
            && number.chars().all(|ch| ch.is_ascii_digit())
        {
            return Some(trimmed.to_string());
        }
    }
    None
}

pub(crate) fn normalised_subject(text: &str) -> String {
    text.to_ascii_lowercase()
        .split_whitespace()
        .filter(|token| {
            !matches!(
                *token,
                "must" | "shall" | "should" | "may" | "can" | "the" | "a" | "an" | "be" | "is"
            )
        })
        .map(|token| token.trim_matches(|ch: char| !ch.is_alphanumeric()))
        .collect::<Vec<_>>()
        .join(" ")
}

pub(crate) fn require_same_scope(ctx: &RequestContext, scope: &ScopeRef) -> Result<()> {
    if ctx.scope.tenant_id == scope.tenant_id && ctx.scope.project_id == scope.project_id {
        Ok(())
    } else {
        Err(DocumentError::CrossScopeDenied {
            requested: format!("{}/{}", ctx.scope.tenant_id, ctx.scope.project_id),
            actual: format!("{}/{}", scope.tenant_id, scope.project_id),
        })
    }
}

pub(crate) fn check_fresh(ctx: &RequestContext, index: &DocIndex) -> Result<()> {
    if index.stale {
        return Err(DocumentError::IndexStale {
            revision: index.document_id.clone(),
        });
    }
    if let Some(required) = &ctx.required_generation {
        if required != &index.generation {
            return Err(DocumentError::IndexStale {
                revision: required.clone(),
            });
        }
    }
    Ok(())
}

fn lookup_document<'a>(
    ctx: &RequestContext,
    state: &'a ServiceState,
    document_id: &str,
) -> Result<&'a DocIndex> {
    let index = state
        .documents
        .get(document_id)
        .ok_or_else(|| DocumentError::NotFound {
            resource: format!("document {document_id}"),
        })?;
    require_same_scope(ctx, &index.scope)?;
    Ok(index)
}

pub(crate) fn map_job_error(error: JobError) -> DocumentError {
    match error {
        JobError::JobNotFound { job_id } => DocumentError::JobNotFound { job_id },
        JobError::JobNotCancellable { job_id, .. } => DocumentError::JobNotCancellable { job_id },
        JobError::StaleGeneration { requested } => DocumentError::IndexStale {
            revision: requested,
        },
        JobError::InvalidTransition { .. } => DocumentError::InvalidArgument {
            field: "job.stage",
            reason: error.to_string(),
        },
    }
}

pub(crate) fn advance_to(state: &mut ServiceState, job_id: &str, target: Stage) -> Result<()> {
    loop {
        let stage = state.jobs.get(job_id).map_err(map_job_error)?.stage;
        if stage == target {
            return Ok(());
        }
        state.jobs.advance(job_id).map_err(map_job_error)?;
    }
}

/// `Page` needs `MediaFormat` in scope for the ingest path.
#[allow(dead_code)]
pub(crate) fn format_tag(format: MediaFormat) -> &'static str {
    format.parser_id()
}

// ---------------------------------------------------------------------------
// §37 port surface
// ---------------------------------------------------------------------------

/// The §37 domain port (DAPI-01..14).
#[allow(async_fn_in_trait)]
pub trait DocumentIntelligencePort: Send + Sync {
    /// DAPI-01.
    async fn ingest(&self, ctx: &RequestContext, request: &DocumentIngest) -> Result<JobHandle>;
    /// DAPI-02.
    async fn get_ingest_job(&self, ctx: &RequestContext, request: &GetJob) -> Result<JobView>;
    /// DAPI-03.
    async fn cancel_ingest_job(&self, ctx: &RequestContext, request: &CancelJob)
        -> Result<JobView>;
    /// DAPI-04.
    async fn get_document(
        &self,
        ctx: &RequestContext,
        request: &GetDocument,
    ) -> Result<DocumentView>;
    /// DAPI-05.
    async fn parse_preview(
        &self,
        ctx: &RequestContext,
        request: &ParsePreview,
    ) -> Result<crate::domain::ParsedDocument>;
    /// DAPI-06.
    async fn search(
        &self,
        ctx: &RequestContext,
        request: &SearchDocument,
    ) -> Result<Page<SearchHit>>;
    /// DAPI-07.
    async fn extract_requirements(
        &self,
        ctx: &RequestContext,
        request: &ExtractRequirements,
    ) -> Result<Page<RequirementCandidate>>;
    /// DAPI-08.
    async fn extract_relations(
        &self,
        ctx: &RequestContext,
        request: &ExtractRelations,
    ) -> Result<Page<ExtractedRelation>>;
    /// DAPI-09.
    async fn review_requirement(
        &self,
        ctx: &RequestContext,
        request: &ReviewRequirement,
    ) -> Result<RequirementReviewResult>;
    /// DAPI-10.
    async fn list_requirements(
        &self,
        ctx: &RequestContext,
        request: &ListRequirements,
    ) -> Result<Page<RequirementCandidate>>;
    /// DAPI-11.
    async fn verify_consistency(
        &self,
        ctx: &RequestContext,
        request: &VerifyConsistency,
    ) -> Result<ConsistencyReport>;
    /// DAPI-12.
    async fn compare_revisions(
        &self,
        ctx: &RequestContext,
        request: &DocumentRevisionDiff,
    ) -> Result<DocDiff>;
    /// DAPI-13.
    async fn invalidate_revision(
        &self,
        ctx: &RequestContext,
        request: &InvalidateDocumentRevision,
    ) -> Result<ChangeReceipt>;
    /// DAPI-14.
    async fn get_source_span(
        &self,
        ctx: &RequestContext,
        request: &GetSourceSpan,
    ) -> Result<SourceSpanView>;
}

impl DocumentIntelligencePort for DocumentService {
    async fn ingest(&self, ctx: &RequestContext, request: &DocumentIngest) -> Result<JobHandle> {
        DocumentService::ingest(self, ctx, request)
    }
    async fn get_ingest_job(&self, ctx: &RequestContext, request: &GetJob) -> Result<JobView> {
        DocumentService::get_ingest_job(self, ctx, request)
    }
    async fn cancel_ingest_job(
        &self,
        ctx: &RequestContext,
        request: &CancelJob,
    ) -> Result<JobView> {
        DocumentService::cancel_ingest_job(self, ctx, request)
    }
    async fn get_document(
        &self,
        ctx: &RequestContext,
        request: &GetDocument,
    ) -> Result<DocumentView> {
        DocumentService::get_document(self, ctx, request)
    }
    async fn parse_preview(
        &self,
        ctx: &RequestContext,
        request: &ParsePreview,
    ) -> Result<crate::domain::ParsedDocument> {
        DocumentService::parse_preview(self, ctx, request)
    }
    async fn search(
        &self,
        ctx: &RequestContext,
        request: &SearchDocument,
    ) -> Result<Page<SearchHit>> {
        DocumentService::search(self, ctx, request)
    }
    async fn extract_requirements(
        &self,
        ctx: &RequestContext,
        request: &ExtractRequirements,
    ) -> Result<Page<RequirementCandidate>> {
        DocumentService::extract_requirements(self, ctx, request)
    }
    async fn extract_relations(
        &self,
        ctx: &RequestContext,
        request: &ExtractRelations,
    ) -> Result<Page<ExtractedRelation>> {
        DocumentService::extract_relations(self, ctx, request)
    }
    async fn review_requirement(
        &self,
        ctx: &RequestContext,
        request: &ReviewRequirement,
    ) -> Result<RequirementReviewResult> {
        DocumentService::review_requirement(self, ctx, request)
    }
    async fn list_requirements(
        &self,
        ctx: &RequestContext,
        request: &ListRequirements,
    ) -> Result<Page<RequirementCandidate>> {
        DocumentService::list_requirements(self, ctx, request)
    }
    async fn verify_consistency(
        &self,
        ctx: &RequestContext,
        request: &VerifyConsistency,
    ) -> Result<ConsistencyReport> {
        DocumentService::verify_consistency(self, ctx, request)
    }
    async fn compare_revisions(
        &self,
        ctx: &RequestContext,
        request: &DocumentRevisionDiff,
    ) -> Result<DocDiff> {
        DocumentService::compare_revisions(self, ctx, request)
    }
    async fn invalidate_revision(
        &self,
        ctx: &RequestContext,
        request: &InvalidateDocumentRevision,
    ) -> Result<ChangeReceipt> {
        DocumentService::invalidate_revision(self, ctx, request)
    }
    async fn get_source_span(
        &self,
        ctx: &RequestContext,
        request: &GetSourceSpan,
    ) -> Result<SourceSpanView> {
        DocumentService::get_source_span(self, ctx, request)
    }
}

pub(crate) fn review_tag(status: RequirementStatus) -> &'static str {
    match status {
        RequirementStatus::Candidate => "candidate",
        RequirementStatus::Approved => "approved",
        RequirementStatus::Rejected => "rejected",
        RequirementStatus::Superseded => "superseded",
    }
}

pub(crate) fn finding_id(document_id: &str, subject: &str, category: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(document_id.as_bytes());
    hasher.update(subject.as_bytes());
    hasher.update(category.as_bytes());
    let digest = hasher.finalize();
    format!(
        "finding:v1:{}",
        digest[..12]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    )
}

pub(crate) fn split_sentences(text: &str) -> Vec<String> {
    let mut sentences: Vec<String> = Vec::new();
    let mut current = String::new();
    for ch in text.chars() {
        current.push(ch);
        if ch == '.' || ch == '!' || ch == '?' {
            let trimmed = current.trim();
            if !trimmed.is_empty() {
                sentences.push(trimmed.to_string());
            }
            current.clear();
        }
    }
    let trimmed = current.trim();
    if !trimmed.is_empty() {
        sentences.push(trimmed.to_string());
    }
    if sentences.is_empty() {
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            sentences.push(trimmed.to_string());
        }
    }
    sentences
}
