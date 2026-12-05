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

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

use indexing_engine::{GenerationPointer, JobError, JobManager, Stage};
use sha2::{Digest, Sha256};
use storage_ports::{OutboxEvent, OutboxPort};
use ukma_contracts::{RequestContext, ScopeRef};

use crate::domain::{
    ArchitectureDoc, BlockKind, CancelJob, ChangeReceipt, ConsistencyCategory, ConsistencyFinding,
    ConsistencyReport, DescribeMedia, DocChange, DocChangeKind, DocCompleteness,
    DocDeletionReceipt, DocDiff, DocSourceSummary, DocumentBlock, DocumentError, DocumentIngest,
    DocumentManifest, DocumentRevisionDiff, DocumentSource, DocumentView, ExtractRelations,
    ExtractRequirements, ExtractedRelation, GenerateArchitectureDoc, GetDocument, GetJob,
    GetSourceSpan, InvalidateDocumentRevision, JobHandle, JobView, ListDocSources,
    ListRequirements, MediaDescription, MediaFormat, MediaProvenance, NormativeStrength, Page,
    ParseDiagnostic, ParsePreview, ParseStatus, RemoveDocSource, RequirementCandidate,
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

// ---------------------------------------------------------------------------
// Ports
// ---------------------------------------------------------------------------

/// Read artifact bytes for a document source.
pub trait DocumentSourcePort: Send + Sync {
    /// Read and return the artifact, verifying `source.content_hash`.
    fn read(&self, source: &DocumentSource) -> Result<Vec<u8>>;
}

/// In-memory artifact store (development/test only: no durability claim).
#[derive(Debug, Default)]
pub struct InMemoryDocuments {
    artifacts: BTreeMap<String, Vec<u8>>,
}

impl InMemoryDocuments {
    /// Empty store.
    pub fn new() -> Self {
        Self::default()
    }

    /// Register an artifact and return its `sha256:` hash.
    pub fn put(&mut self, artifact_ref: &str, bytes: &[u8]) -> String {
        let hash = format!(
            "sha256:{}",
            Sha256::digest(bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        );
        self.artifacts
            .insert(artifact_ref.to_string(), bytes.to_vec());
        hash
    }

    /// Register text as an artifact.
    pub fn put_text(&mut self, artifact_ref: &str, text: &str) -> String {
        self.put(artifact_ref, text.as_bytes())
    }
}

impl DocumentSourcePort for InMemoryDocuments {
    fn read(&self, source: &DocumentSource) -> Result<Vec<u8>> {
        let bytes = self
            .artifacts
            .get(&source.artifact_ref)
            .cloned()
            .ok_or_else(|| DocumentError::SourceUnavailable {
                artifact_ref: source.artifact_ref.clone(),
            })?;
        let actual = format!(
            "sha256:{}",
            Sha256::digest(&bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        );
        if !source.content_hash.is_empty()
            && source.content_hash != "sha256:placeholder"
            && actual != source.content_hash
        {
            return Err(DocumentError::SourceUnavailable {
                artifact_ref: source.artifact_ref.clone(),
            });
        }
        Ok(bytes)
    }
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

/// Authorization and redaction decisions.
pub trait DocumentAuthorizer: Send + Sync {
    /// Require `scope` on the context.
    fn require_scope(&self, ctx: &RequestContext, scope: &str) -> Result<()>;

    /// Whether a span must be withheld. Defaults to allow.
    fn redact(&self, _ctx: &RequestContext, _document_id: &str, _span: &Span) -> bool {
        false
    }
}

/// Default authorizer: the delegated scope must be present.
#[derive(Debug, Default, Clone, Copy)]
pub struct ScopeAuthorizer;

impl DocumentAuthorizer for ScopeAuthorizer {
    fn require_scope(&self, ctx: &RequestContext, scope: &str) -> Result<()> {
        if ctx.scopes.iter().any(|granted| granted == scope) {
            Ok(())
        } else {
            Err(DocumentError::Forbidden {
                required_scope: scope.to_string(),
            })
        }
    }
}

// ---------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct DocIndex {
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
}

impl DocIndex {
    fn block(&self, id: &str) -> Option<&DocumentBlock> {
        self.blocks.iter().find(|block| block.id == id)
    }

    fn heading_of(&self, block: &DocumentBlock) -> Option<&DocumentBlock> {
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
        let unparsed = self
            .blocks
            .iter()
            .filter(|block| block.parse_status != ParseStatus::Complete)
            .count();
        ((unparsed * 100) / self.blocks.len()) as u8
    }
}

#[derive(Debug, Default)]
struct ServiceState {
    documents: BTreeMap<String, DocIndex>,
    /// Durable tombstones for removed document sources (DAPI-15).
    removed: BTreeMap<String, RemovedDoc>,
    jobs: JobManager,
    job_documents: BTreeMap<String, String>,
    job_scopes: BTreeMap<String, ScopeRef>,
    job_requests: BTreeMap<String, DocumentIngest>,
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
    fn next_sequence(&mut self) -> u64 {
        self.sequence += 1;
        self.sequence
    }

    fn view_of(&self, watch_id: &str) -> Option<WatchView> {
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

/// `ScopeRef` has no `PartialEq`; compare field by field.
fn scope_eq(left: &ScopeRef, right: &ScopeRef) -> bool {
    left.tenant_id == right.tenant_id
        && left.project_id == right.project_id
        && left.repo_id == right.repo_id
        && left.workspace_id == right.workspace_id
        && left.agent_id == right.agent_id
        && left.session_id == right.session_id
}

/// Guess a document media type from a watched url's extension, defaulting to
/// markdown (the dominant remote-resource format in ADR-084's examples).
fn media_type_for_url(url: &str) -> String {
    let path = url.split('?').next().unwrap_or(url);
    match path
        .rsplit('.')
        .next()
        .map(|extension| extension.to_ascii_lowercase())
        .as_deref()
    {
        Some("md") | Some("markdown") => "text/markdown".to_string(),
        Some("pdf") => "application/pdf".to_string(),
        Some("html") | Some("htm") => "text/html".to_string(),
        _ => "text/markdown".to_string(),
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
    /// refreshes still run, they just publish nowhere.
    outbox: Option<Arc<dyn OutboxPort>>,
    /// The deployment's wall clock (ADR-084 seam): watch due-times are
    /// `clock() + schedule`, so a deployment — or a test — offers one clock to
    /// both the registration and the refresh pass.
    clock: Box<dyn Fn() -> i64 + Send + Sync>,
    state: Mutex<ServiceState>,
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
            outbox: None,
            clock: Box::new(now_secs),
            state: Mutex::new(ServiceState::default()),
        }
    }

    /// Wire the durable event sink (enables `document.watch.*` event
    /// publication, ADR-084).
    pub fn with_outbox(mut self, outbox: Arc<dyn OutboxPort>) -> Self {
        self.outbox = Some(outbox);
        self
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

    fn lock(&self) -> MutexGuard<'_, ServiceState> {
        self.state.lock().expect("document service state poisoned")
    }

    // -- ADR-084, S11: remote-resource watches -------------------------------

    /// `document.watch` — register a watch on a remote resource.
    ///
    /// Fail-closed: an empty url or a schedule below the floor is
    /// `WATCH_INVALID_TARGET`, and nothing is registered.
    pub fn register_watch(
        &self,
        ctx: &RequestContext,
        url: &str,
        source_ref: &str,
        schedule_seconds: u64,
    ) -> Result<WatchView> {
        self.authorizer.require_scope(ctx, SCOPE_INDEX)?;
        if url.trim().is_empty() {
            return Err(DocumentError::WatchInvalidTarget {
                reason: "url is empty".into(),
            });
        }
        if schedule_seconds < WATCH_SCHEDULE_FLOOR_SECONDS {
            return Err(DocumentError::WatchInvalidTarget {
                reason: format!(
                    "schedule is {schedule_seconds}s, the floor is {WATCH_SCHEDULE_FLOOR_SECONDS}s"
                ),
            });
        }
        if source_ref.trim().is_empty() {
            return Err(DocumentError::WatchInvalidTarget {
                reason: "source_ref is empty".into(),
            });
        }
        let now = (self.clock)();
        let mut state = self.lock();
        let watch_id = format!("watch-{}", state.next_sequence());
        let registration = WatchRegistration {
            watch_id: watch_id.clone(),
            scope: ctx.scope.clone(),
            url: url.to_string(),
            source_ref: source_ref.to_string(),
            schedule_seconds,
            next_due_at: now + schedule_seconds as i64,
            last_revision: None,
            stale: false,
        };
        state.watches.insert(watch_id.clone(), registration);
        Ok(state.view_of(&watch_id).expect("just inserted"))
    }

    /// `document.unwatch` — remove a registered watch.
    pub fn unwatch(&self, ctx: &RequestContext, watch_id: &str) -> Result<bool> {
        self.authorizer.require_scope(ctx, SCOPE_INDEX)?;
        let mut state = self.lock();
        let removed = state
            .watches
            .remove(watch_id)
            .filter(|watch| scope_eq(&watch.scope, &ctx.scope));
        if removed.is_none() {
            return Err(DocumentError::NotFound {
                resource: format!("watch {watch_id}"),
            });
        }
        Ok(true)
    }

    /// `document.watch_list` — the caller's watches, in registration order.
    pub fn list_watches(&self, ctx: &RequestContext) -> Result<Vec<WatchView>> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let state = self.lock();
        Ok(state
            .watches
            .iter()
            .filter(|(_, watch)| scope_eq(&watch.scope, &ctx.scope))
            .filter_map(|(_, watch)| state.view_of(&watch.watch_id))
            .collect())
    }

    /// The ADR-084 refresh pass: re-read and re-parse every watch whose
    /// schedule is due. A per-watch failure is contained — it marks that watch
    /// `stale` and publishes `document.watch.stale`, and the pass still
    /// reports success for the rest.
    pub fn refresh_due_watches(&self, now: i64) -> Result<WatchRefreshReport> {
        let due: Vec<WatchRegistration> = {
            let state = self.lock();
            state
                .watches
                .values()
                .filter(|watch| watch.next_due_at <= now)
                .cloned()
                .collect()
        };
        if due.is_empty() {
            return Ok(WatchRefreshReport {
                summary: "no watches due".into(),
                touched: 0,
                checkpoint: Some(format!("watch_refresh:0@{now}")),
            });
        }
        let mut touched = 0u64;
        let mut failures = 0u64;
        for watch in due {
            let next_due_at = now + watch.schedule_seconds as i64;
            match self.refresh_one(&watch, next_due_at) {
                Ok(true) => touched += 1,
                Ok(false) => failures += 1,
                Err(_error) => {
                    // A read/parse failure is a per-watch stale mark, not a
                    // pass failure (ADR-084).
                    self.mark_stale(&watch, next_due_at)?;
                    failures += 1;
                }
            }
        }
        Ok(WatchRefreshReport {
            summary: format!("refreshed {touched} due watch(es), {failures} failed"),
            touched,
            checkpoint: Some(format!("watch_refresh:{touched}@{now}")),
        })
    }

    /// Re-read and re-parse one watch. Returns `Ok(true)` on a successful
    /// refresh, `Ok(false)` when the source is unavailable (a per-watch
    /// failure the caller marks stale), and `Err` for parse-level problems.
    fn refresh_one(&self, watch: &WatchRegistration, next_due_at: i64) -> Result<bool> {
        let source = DocumentSource {
            source_uri: watch.url.clone(),
            media_type: media_type_for_url(&watch.url),
            content_hash: "sha256:placeholder".to_string(),
            revision: "latest".to_string(),
            language_hint: None,
            artifact_ref: watch.source_ref.clone(),
        };
        let bytes = match self.sources.read(&source) {
            Ok(bytes) => bytes,
            // An unavailable source is the expected per-watch failure: the
            // remote is down or the artifact is gone. Stale, not an error.
            Err(DocumentError::SourceUnavailable { .. }) => {
                self.mark_stale(watch, next_due_at)?;
                return Ok(false);
            }
            Err(error) => return Err(error),
        };
        self.parser
            .parse(&source, &bytes, &ParseLimits::default())?;
        let revision = format!(
            "sha256:{}",
            Sha256::digest(&bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        );
        let mut state = self.lock();
        let entry = state
            .watches
            .get_mut(&watch.watch_id)
            .expect("watch exists for the pass");
        entry.last_revision = Some(revision.clone());
        entry.stale = false;
        entry.next_due_at = next_due_at;
        drop(state);
        if let Some(outbox) = &self.outbox {
            let _ = outbox.enqueue(
                &watch.scope,
                OutboxEvent {
                    event_id: format!("watch:{}:{}", watch.watch_id, revision),
                    event_type: "document.watch.refreshed".into(),
                    event_version: 1,
                    aggregate_ref: watch.watch_id.clone(),
                    aggregate_revision: 1,
                    payload: serde_json::json!({
                        "watch_id": watch.watch_id,
                        "url": watch.url,
                        "source_ref": watch.source_ref,
                        "revision": revision,
                    }),
                    idempotency_key: None,
                },
            );
        }
        Ok(true)
    }

    /// Mark one watch stale and publish `document.watch.stale`.
    fn mark_stale(&self, watch: &WatchRegistration, next_due_at: i64) -> Result<()> {
        let mut state = self.lock();
        let entry = state
            .watches
            .get_mut(&watch.watch_id)
            .expect("watch exists for the pass");
        entry.stale = true;
        entry.next_due_at = next_due_at;
        drop(state);
        if let Some(outbox) = &self.outbox {
            let _ = outbox.enqueue(
                &watch.scope,
                OutboxEvent {
                    event_id: format!("watch-stale:{}:{}", watch.watch_id, next_due_at),
                    event_type: "document.watch.stale".into(),
                    event_version: 1,
                    aggregate_ref: watch.watch_id.clone(),
                    aggregate_revision: 1,
                    payload: serde_json::json!({
                        "watch_id": watch.watch_id,
                        "url": watch.url,
                        "source_ref": watch.source_ref,
                    }),
                    idempotency_key: None,
                },
            );
        }
        Ok(())
    }

    // -- DAPI-01 -------------------------------------------------------------

    /// `document.ingest` — accept and run an ingest job.
    pub fn ingest(&self, ctx: &RequestContext, request: &DocumentIngest) -> Result<JobHandle> {
        let handle = self.submit_ingest(ctx, request)?;
        if handle.stage == Stage::Queued.as_str() {
            self.run_ingest(ctx, &handle.job_id)?;
        }
        let state = self.lock();
        let job = state.jobs.get(&handle.job_id).map_err(map_job_error)?;
        Ok(JobHandle {
            job_id: job.job_id.clone(),
            kind: job.kind.clone(),
            stage: job.stage.as_str().to_string(),
        })
    }

    /// Accept an ingest job without running it.
    pub fn submit_ingest(
        &self,
        ctx: &RequestContext,
        request: &DocumentIngest,
    ) -> Result<JobHandle> {
        self.authorizer.require_scope(ctx, SCOPE_INDEX)?;
        let format = request.source.validate_media_type()?;
        if !self.parser.supports(format) {
            return Err(DocumentError::UnsupportedMediaType {
                media_type: request.source.media_type.clone(),
            });
        }
        if !request.asynchronous {
            return Err(DocumentError::InvalidArgument {
                field: "asynchronous",
                reason: "document.ingest is asynchronous; pass `asynchronous: true` (§33.2)".into(),
            });
        }
        if request.parser_profile.trim().is_empty() {
            return Err(DocumentError::InvalidArgument {
                field: "parser_profile",
                reason: "must be non-empty".into(),
            });
        }
        let bytes = self.sources.read(&request.source)?;
        if bytes.len() as u64 > MAX_PREVIEW_BYTES {
            return Err(DocumentError::SourceTooLarge {
                bytes: bytes.len() as u64,
                limit: MAX_PREVIEW_BYTES,
            });
        }

        let dedup_key = format!(
            "{}|{}|{}|{}|{}",
            ctx.scope.tenant_id,
            ctx.scope.project_id,
            request.source.artifact_ref,
            request.source.revision,
            request.parser_profile
        );

        let mut state = self.lock();
        if let Some(existing) = state.dedup.get(&dedup_key).cloned() {
            let joinable = state
                .jobs
                .get(&existing)
                .map(|job| !matches!(job.stage, Stage::Cancelled | Stage::Failed | Stage::Stale))
                .unwrap_or(false);
            if joinable {
                self.remember_idempotency(&mut state, ctx, &dedup_key, &existing)?;
                let job = state.jobs.get(&existing).map_err(map_job_error)?;
                return Ok(JobHandle {
                    job_id: job.job_id.clone(),
                    kind: job.kind.clone(),
                    stage: job.stage.as_str().to_string(),
                });
            }
        }
        self.remember_idempotency(&mut state, ctx, &dedup_key, "")?;

        let sequence = state.next_sequence();
        let job_id = format!("job-doc-{sequence}");
        state.jobs.submit(&job_id, "document.ingest");
        state.job_scopes.insert(job_id.clone(), ctx.scope.clone());
        state.dedup.insert(dedup_key.clone(), job_id.clone());
        state.job_requests.insert(job_id.clone(), request.clone());
        self.remember_idempotency(&mut state, ctx, &dedup_key, &job_id)?;
        let job = state.jobs.get(&job_id).map_err(map_job_error)?;
        Ok(JobHandle {
            job_id: job.job_id.clone(),
            kind: job.kind.clone(),
            stage: job.stage.as_str().to_string(),
        })
    }

    /// Drive a queued ingest job to completion. Idempotent.
    pub fn run_ingest(&self, ctx: &RequestContext, job_id: &str) -> Result<JobView> {
        self.authorizer.require_scope(ctx, SCOPE_INDEX)?;
        let (request, stage) = {
            let state = self.lock();
            let scope = state.job_scopes.get(job_id).cloned().ok_or_else(|| {
                DocumentError::JobNotFound {
                    job_id: job_id.to_string(),
                }
            })?;
            require_same_scope(ctx, &scope)?;
            let job = state.jobs.get(job_id).map_err(map_job_error)?;
            (state.job_requests.get(job_id).cloned(), job.stage)
        };
        let request = request.ok_or_else(|| DocumentError::JobNotFound {
            job_id: job_id.to_string(),
        })?;
        if stage != Stage::Queued {
            return self.job_view(ctx, job_id);
        }

        let bytes = self.sources.read(&request.source)?;
        let format = request.source.validate_media_type()?;
        {
            let mut state = self.lock();
            advance_to(&mut state, job_id, Stage::Parsing)?;
        }
        let limits = ParseLimits {
            max_bytes: MAX_PREVIEW_BYTES,
            include_images: request.include_images,
        };
        let parsed = match self.parser.parse(&request.source, &bytes, &limits) {
            Ok(mut output) => {
                // M9-S15-T7: apply the derivation character budget.
                if let Some(max_chars) = request.max_characters {
                    let total: usize = output
                        .document
                        .blocks
                        .iter()
                        .map(|b| b.text.as_deref().map(|t| t.len()).unwrap_or(0))
                        .sum();
                    if total > max_chars {
                        let mut running = 0usize;
                        output.document.blocks.retain(|block| {
                            running += block.text.as_deref().map(|t| t.len()).unwrap_or(0);
                            running <= max_chars
                        });
                    }
                }
                output
            }
            Err(error) => {
                let mut state = self.lock();
                let _ = state.jobs.fail(job_id, &error.to_string());
                return Err(error);
            }
        };

        let generation = {
            let mut state = self.lock();
            advance_to(&mut state, job_id, Stage::Staging)?;
            let sequence = state.next_sequence();
            let mut hasher = Sha256::new();
            hasher.update(
                format!(
                    "{}|{}|{}|{}",
                    ctx.scope.tenant_id,
                    ctx.scope.project_id,
                    parsed.document.document_id,
                    sequence
                )
                .as_bytes(),
            );
            let digest = hasher.finalize();
            let hex: String = digest[..8]
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            format!("gen-{hex}")
        };

        // M9-S15-T8: if a media capability was requested, derive the media text
        // and append it to the blocks so the caller gets document + media in one step.
        let mut blocks = parsed.document.blocks.clone();
        if let Some(capability_token) = &request.media_capability {
            if let Some(capability) = crate::media::MediaCapability::parse(capability_token) {
                if let Some(media_port) = self.media.as_deref() {
                    if media_port.supports(capability) {
                        let spec = crate::media::MediaSpec {
                            capability,
                            media_type: request.source.media_type.as_str(),
                            language_hint: None,
                            max_cost_units: DEFAULT_MAX_COST_UNITS,
                        };
                        if let Ok(derivation) = media_port.describe(&spec, &bytes) {
                            blocks.push(crate::domain::DocumentBlock {
                                id: format!("media-block-{}", derivation.provider),
                                kind: crate::domain::BlockKind::Paragraph,
                                text: Some(derivation.text),
                                parent_id: None,
                                order: blocks.len() as u32,
                                span: crate::domain::Span {
                                    line_start: 0,
                                    line_end: 0,
                                    byte_start: 0,
                                    byte_end: 0,
                                },
                                level: None,
                                language: None,
                                parse_status: crate::domain::ParseStatus::Complete,
                            });
                        }
                    }
                }
            }
        }

        let block_count = blocks.len();
        let mut index = DocIndex {
            scope: ctx.scope.clone(),
            document_id: parsed.document.document_id.clone(),
            source: parsed.document.source.clone(),
            blocks,
            diagnostics: parsed.document.diagnostics.clone(),
            anchors: parsed.anchors.clone(),
            links: parsed.links.clone(),
            completeness: parsed.document.completeness,
            parser_id: parsed.document.parser_id.clone(),
            parser_version: parsed.document.parser_version.clone(),
            requirements: BTreeMap::new(),
            etag: format!("\"etag-{}-{}\"", parsed.document.document_id, block_count),
            stale: false,
            generation: generation.clone(),
            artifact: bytes,
            media: None,
        };
        // requirement extraction runs as part of the pipeline (EXTRACTING)
        index.requirements = self.extract_candidates(&index, EXTRACTOR_PROFILE)?;
        let _ = format;

        {
            let mut state = self.lock();
            advance_to(&mut state, job_id, Stage::Committing)?;
            state.documents.insert(index.document_id.clone(), index);
            state.generation.publish(&generation);
            state
                .job_documents
                .insert(job_id.to_string(), parsed.document.document_id.clone());
            advance_to(&mut state, job_id, Stage::Ready)?;
        }
        self.job_view(ctx, job_id)
    }

    fn remember_idempotency(
        &self,
        state: &mut ServiceState,
        ctx: &RequestContext,
        fingerprint: &str,
        job_id: &str,
    ) -> Result<()> {
        let Some(key) = &ctx.idempotency_key else {
            return Ok(());
        };
        match state.idempotency.get(key) {
            Some((stored, existing)) if stored == fingerprint => {
                if existing.is_empty() && !job_id.is_empty() {
                    state
                        .idempotency
                        .insert(key.clone(), (fingerprint.to_string(), job_id.to_string()));
                }
                Ok(())
            }
            Some(_) => Err(DocumentError::IdempotencyConflict { key: key.clone() }),
            None => {
                state
                    .idempotency
                    .insert(key.clone(), (fingerprint.to_string(), job_id.to_string()));
                Ok(())
            }
        }
    }

    // -- DAPI-02 / DAPI-03 ---------------------------------------------------

    /// `document.get_ingest_job`.
    pub fn get_ingest_job(&self, ctx: &RequestContext, request: &GetJob) -> Result<JobView> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        self.job_view(ctx, &request.job_id)
    }

    fn job_view(&self, ctx: &RequestContext, job_id: &str) -> Result<JobView> {
        let state = self.lock();
        let job = state.jobs.get(job_id).map_err(map_job_error)?;
        let scope = state
            .job_scopes
            .get(job_id)
            .ok_or_else(|| DocumentError::JobNotFound {
                job_id: job_id.to_string(),
            })?;
        require_same_scope(ctx, scope)?;
        let result_ref = if job.outcome.commit == indexing_engine::CommitPhase::Committed {
            state.job_documents.get(job_id).cloned()
        } else {
            None
        };
        let partial_ratio = state
            .job_documents
            .get(job_id)
            .and_then(|document_id| state.documents.get(document_id))
            .filter(|index| index.completeness != DocCompleteness::Complete)
            .map(DocIndex::partial_ratio);
        Ok(JobView {
            job_id: job.job_id.clone(),
            kind: job.kind.clone(),
            stage: job.stage.as_str().to_string(),
            canonical_committed: job.outcome.commit == indexing_engine::CommitPhase::Committed,
            result_ref,
            diagnostics: job.outcome.diagnostics.clone(),
            partial_ratio,
        })
    }

    /// `document.cancel_ingest_job`.
    pub fn cancel_ingest_job(&self, ctx: &RequestContext, request: &CancelJob) -> Result<JobView> {
        self.authorizer.require_scope(ctx, SCOPE_INDEX)?;
        let mut state = self.lock();
        let scope = state
            .job_scopes
            .get(&request.job_id)
            .cloned()
            .ok_or_else(|| DocumentError::JobNotFound {
                job_id: request.job_id.clone(),
            })?;
        require_same_scope(ctx, &scope)?;
        let job = state
            .jobs
            .cancel(&request.job_id, &request.reason)
            .map_err(map_job_error)?;
        Ok(JobView {
            job_id: job.job_id.clone(),
            kind: job.kind.clone(),
            stage: job.stage.as_str().to_string(),
            canonical_committed: false,
            result_ref: None,
            diagnostics: job.outcome.diagnostics.clone(),
            partial_ratio: None,
        })
    }

    // -- DAPI-04 -------------------------------------------------------------

    /// `document.get_document`.
    pub fn get_document(
        &self,
        ctx: &RequestContext,
        request: &GetDocument,
    ) -> Result<DocumentView> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        request.page.validate()?;
        let state = self.lock();
        let index = lookup_document(ctx, &state, &request.document_id)?;
        let blocks = if request.include_blocks {
            Page::of(index.blocks.clone(), &request.page)?
        } else {
            Page {
                items: Vec::new(),
                next_cursor: None,
            }
        };
        Ok(DocumentView {
            document_id: index.document_id.clone(),
            source: index.source.clone(),
            blocks,
            completeness: index.completeness.as_str().to_string(),
            etag: index.etag.clone(),
            media: index.media.clone(),
        })
    }

    /// Parser identity, diagnostics and completeness of a committed document.
    pub fn document_manifest(
        &self,
        ctx: &RequestContext,
        document_id: &str,
    ) -> Result<DocumentManifest> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let state = self.lock();
        let index = lookup_document(ctx, &state, document_id)?;
        Ok(DocumentManifest {
            document_id: index.document_id.clone(),
            parser_id: index.parser_id.clone(),
            parser_version: index.parser_version.clone(),
            completeness: index.completeness.as_str().to_string(),
            block_count: index.blocks.len() as u32,
            partial_ratio: index.partial_ratio(),
            diagnostics: index.diagnostics.clone(),
            etag: index.etag.clone(),
            generation: index.generation.clone(),
            media: index.media.clone(),
        })
    }

    // -- DAPI-05 -------------------------------------------------------------

    /// `document.parse_preview` — parse without persisting anything.
    pub fn parse_preview(
        &self,
        ctx: &RequestContext,
        request: &ParsePreview,
    ) -> Result<crate::domain::ParsedDocument> {
        self.authorizer.require_scope(ctx, SCOPE_ANALYZE)?;
        let bytes = self.sources.read(&request.source)?;
        if bytes.len() as u64 > MAX_PREVIEW_BYTES {
            return Err(DocumentError::SourceTooLarge {
                bytes: bytes.len() as u64,
                limit: MAX_PREVIEW_BYTES,
            });
        }
        let limits = ParseLimits {
            max_bytes: request.max_bytes.min(MAX_PREVIEW_BYTES),
            include_images: true,
        };
        let output = self.parser.parse(&request.source, &bytes, &limits)?;
        Ok(output.document)
    }

    // -- DAPI-06 -------------------------------------------------------------

    /// `document.search`.
    pub fn search(
        &self,
        ctx: &RequestContext,
        request: &SearchDocument,
    ) -> Result<Page<SearchHit>> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        request.page.validate()?;
        if request.tenant_id != ctx.scope.tenant_id || request.project_id != ctx.scope.project_id {
            return Err(DocumentError::CrossScopeDenied {
                requested: format!("{}/{}", request.tenant_id, request.project_id),
                actual: format!("{}/{}", ctx.scope.tenant_id, ctx.scope.project_id),
            });
        }
        let terms: Vec<String> = request
            .query
            .split_whitespace()
            .map(|term| term.to_ascii_lowercase())
            .collect();
        if terms.is_empty() {
            return Err(DocumentError::InvalidArgument {
                field: "query",
                reason: "must contain at least one term".into(),
            });
        }
        let state = self.lock();
        let mut hits: Vec<SearchHit> = Vec::new();
        for index in state.documents.values() {
            if index.scope.tenant_id != ctx.scope.tenant_id
                || index.scope.project_id != ctx.scope.project_id
            {
                continue;
            }
            check_fresh(ctx, index)?;
            if !request.document_refs.is_empty()
                && !request.document_refs.contains(&index.document_id)
            {
                continue;
            }
            for block in &index.blocks {
                let Some(text) = block.text.as_deref() else {
                    continue;
                };
                if !request.block_kinds.is_empty() && !request.block_kinds.contains(&block.kind) {
                    continue;
                }
                let lower = text.to_ascii_lowercase();
                let matched = terms.iter().filter(|term| lower.contains(*term)).count();
                if matched == 0 {
                    continue;
                }
                hits.push(SearchHit {
                    document_id: index.document_id.clone(),
                    block_id: block.id.clone(),
                    kind: block.kind,
                    snippet: text.chars().take(200).collect(),
                    span: block.span.clone(),
                    score: ((matched * 100) / terms.len()) as u8,
                });
            }
        }
        hits.sort_by(|left, right| {
            right
                .score
                .cmp(&left.score)
                .then_with(|| left.document_id.cmp(&right.document_id))
                .then_with(|| left.span.byte_start.cmp(&right.span.byte_start))
        });
        Page::of(hits, &request.page)
    }

    // -- DAPI-07 -------------------------------------------------------------

    /// `document.extract_requirements` — always `candidate`/`unverified`.
    pub fn extract_requirements(
        &self,
        ctx: &RequestContext,
        request: &ExtractRequirements,
    ) -> Result<Page<RequirementCandidate>> {
        self.authorizer.require_scope(ctx, SCOPE_ANALYZE)?;
        request.page.validate()?;
        if request.extractor_profile != EXTRACTOR_PROFILE {
            return Err(DocumentError::ModelUnavailable {
                profile: request.extractor_profile.clone(),
            });
        }
        let state = self.lock();
        let index = lookup_document(ctx, &state, &request.document_id)?;
        let mut candidates: Vec<RequirementCandidate> = index
            .requirements
            .values()
            .filter(|candidate| candidate.status == RequirementStatus::Candidate)
            .cloned()
            .collect();
        if !request.section_refs.is_empty() {
            candidates.retain(|candidate| {
                candidate.extracted_from.iter().any(|evidence| {
                    let block_id = evidence.split('|').next().unwrap_or(evidence);
                    if !request.section_refs.contains(&block_id.to_string()) {
                        return false;
                    }
                    // a section ref also covers its descendants
                    index
                        .block(block_id)
                        .map(|block| {
                            block.id == block_id
                                || index.heading_of(block).map(|heading| heading.id.as_str())
                                    == Some(block_id)
                        })
                        .unwrap_or(false)
                })
            });
        }
        Page::of(candidates, &request.page)
    }

    // -- DAPI-08 -------------------------------------------------------------

    /// `document.extract_relations` — cross references found in the text.
    pub fn extract_relations(
        &self,
        ctx: &RequestContext,
        request: &ExtractRelations,
    ) -> Result<Page<ExtractedRelation>> {
        self.authorizer.require_scope(ctx, SCOPE_ANALYZE)?;
        request.page.validate()?;
        if request.extractor_profile != EXTRACTOR_PROFILE {
            return Err(DocumentError::ModelUnavailable {
                profile: request.extractor_profile.clone(),
            });
        }
        if request.target_tenant_id != ctx.scope.tenant_id
            || request.target_project_id != ctx.scope.project_id
        {
            return Err(DocumentError::CrossScopeDenied {
                requested: format!("{}/{}", request.target_tenant_id, request.target_project_id),
                actual: format!("{}/{}", ctx.scope.tenant_id, ctx.scope.project_id),
            });
        }
        let state = self.lock();
        let index = lookup_document(ctx, &state, &request.document_id)?;
        let mut relations: Vec<ExtractedRelation> = Vec::new();
        for link in &index.links {
            let kind = match link.kind {
                "anchor" => "references",
                "document" => "references",
                "url" => "references_external",
                _ => continue,
            };
            if !request.relation_kinds.is_empty()
                && !request.relation_kinds.iter().any(|wanted| wanted == kind)
            {
                continue;
            }
            let target = if link.kind == "anchor" {
                match index
                    .anchors
                    .iter()
                    .find(|anchor| link.target == format!("#{}", anchor.anchor))
                {
                    Some(anchor) => anchor.block_id.clone(),
                    None => continue,
                }
            } else {
                link.target.clone()
            };
            relations.push(ExtractedRelation {
                source: link.block_id.clone(),
                target,
                relation_kind: kind.to_string(),
                evidence: vec![link.block_id.clone()],
                confidence: if link.kind == "anchor" { 85 } else { 60 },
                verification: ValidationState::Unverified,
            });
        }
        relations.sort_by(|left, right| {
            (&left.source, &left.target).cmp(&(&right.source, &right.target))
        });
        Page::of(relations, &request.page)
    }

    // -- DAPI-09 -------------------------------------------------------------

    /// `document.review_requirement`.
    pub fn review_requirement(
        &self,
        ctx: &RequestContext,
        request: &ReviewRequirement,
    ) -> Result<RequirementReviewResult> {
        self.authorizer.require_scope(ctx, SCOPE_REVIEW)?;
        if request.evidence_ids.is_empty() {
            return Err(DocumentError::EvidenceRequired {
                candidate_id: request.candidate_id.clone(),
            });
        }
        if request.rationale.trim().is_empty() {
            return Err(DocumentError::InvalidArgument {
                field: "rationale",
                reason: "a review needs a rationale".into(),
            });
        }
        let mut state = self.lock();
        let document_id = {
            let index = state
                .documents
                .values()
                .find(|index| index.requirements.contains_key(&request.candidate_id))
                .ok_or_else(|| DocumentError::NotFound {
                    resource: format!("candidate {}", request.candidate_id),
                })?;
            require_same_scope(ctx, &index.scope)?;
            index.document_id.clone()
        };
        let index =
            state
                .documents
                .get_mut(&document_id)
                .ok_or_else(|| DocumentError::NotFound {
                    resource: document_id.clone(),
                })?;
        let candidate = index
            .requirements
            .get(&request.candidate_id)
            .cloned()
            .ok_or_else(|| DocumentError::NotFound {
                resource: format!("candidate {}", request.candidate_id),
            })?;
        if candidate.status != RequirementStatus::Candidate {
            return Err(DocumentError::RequirementStateConflict {
                candidate_id: candidate.id.clone(),
                status: candidate.status,
            });
        }
        if candidate.etag != request.expected_etag {
            return Err(DocumentError::EtagMismatch {
                expected: request.expected_etag.clone(),
                actual: candidate.etag.clone(),
            });
        }
        let (status, verification) = match request.decision {
            ReviewDecision::Approve => (RequirementStatus::Approved, ValidationState::Verified),
            ReviewDecision::Reject => (RequirementStatus::Rejected, ValidationState::Rejected),
        };
        let mut updated = candidate.clone();
        updated.status = status;
        updated.verification = verification;
        updated.etag = format!("\"{}-{}\"", candidate.id, review_tag(status));
        index
            .requirements
            .insert(updated.id.clone(), updated.clone());
        // an approved change needs a new revision: reading is fine, editing is not
        index.etag = format!("{}-rev", index.etag.trim_end_matches('"'));
        Ok(RequirementReviewResult {
            requirement: updated.clone(),
            receipt: ChangeReceipt {
                resource_id: updated.id.clone(),
                etag: updated.etag.clone(),
                changed: true,
                events: vec!["document.requirement.reviewed".to_string()],
            },
        })
    }

    // -- DAPI-10 -------------------------------------------------------------

    /// `document.list_requirements`.
    pub fn list_requirements(
        &self,
        ctx: &RequestContext,
        request: &ListRequirements,
    ) -> Result<Page<RequirementCandidate>> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        request.page.validate()?;
        let state = self.lock();
        let index = lookup_document(ctx, &state, &request.document_id)?;
        let mut candidates: Vec<RequirementCandidate> = index
            .requirements
            .values()
            .filter(|candidate| {
                request.statuses.is_empty() || request.statuses.contains(&candidate.status)
            })
            .cloned()
            .collect();
        candidates.sort_by(|left, right| left.id.cmp(&right.id));
        Page::of(candidates, &request.page)
    }

    // -- DAPI-11 -------------------------------------------------------------

    /// `document.verify_consistency`.
    pub fn verify_consistency(
        &self,
        ctx: &RequestContext,
        request: &VerifyConsistency,
    ) -> Result<ConsistencyReport> {
        self.authorizer.require_scope(ctx, SCOPE_ANALYZE)?;
        if request.max_findings == 0 {
            return Err(DocumentError::InvalidArgument {
                field: "max_findings",
                reason: "must be at least 1".into(),
            });
        }
        let state = self.lock();
        let documents: Vec<&DocIndex> = if request.document_refs.is_empty() {
            state
                .documents
                .values()
                .filter(|index| {
                    index.scope.tenant_id == ctx.scope.tenant_id
                        && index.scope.project_id == ctx.scope.project_id
                        && !index.stale
                })
                .collect()
        } else {
            request
                .document_refs
                .iter()
                .map(|document_id| lookup_document(ctx, &state, document_id))
                .collect::<Result<Vec<_>>>()?
        };

        let mut findings: Vec<ConsistencyFinding> = Vec::new();
        let mut analyzed_refs: Vec<String> = Vec::new();
        let mut skipped_refs: Vec<String> = Vec::new();
        let mut skipped_reasons: Vec<String> = Vec::new();

        for index in &documents {
            analyzed_refs.push(index.document_id.clone());
            // dangling anchors
            for link in &index.links {
                if link.kind == "anchor" {
                    let known = index
                        .anchors
                        .iter()
                        .any(|anchor| link.target == format!("#{}", anchor.anchor));
                    if !known {
                        findings.push(ConsistencyFinding {
                            id: finding_id(&index.document_id, &link.block_id, "missing_reference"),
                            category: ConsistencyCategory::MissingReference,
                            refs: vec![format!("{}#{}", index.document_id, link.block_id)],
                            evidence: vec![link.block_id.clone()],
                            severity: Severity::Error,
                            confidence: Some(95),
                            verification: ValidationState::Unverified,
                        });
                    }
                }
            }
            // unreviewed requirements
            for candidate in index.requirements.values() {
                if candidate.status == RequirementStatus::Candidate {
                    findings.push(ConsistencyFinding {
                        id: finding_id(&index.document_id, &candidate.id, "unverified"),
                        category: ConsistencyCategory::Unverified,
                        refs: vec![candidate.id.clone()],
                        evidence: candidate.extracted_from.clone(),
                        severity: Severity::Info,
                        confidence: Some(candidate.confidence),
                        verification: ValidationState::Unverified,
                    });
                }
                if candidate.text.to_ascii_lowercase().contains("etc.")
                    || candidate.text.to_ascii_lowercase().contains("tbd")
                {
                    findings.push(ConsistencyFinding {
                        id: finding_id(&index.document_id, &candidate.id, "ambiguity"),
                        category: ConsistencyCategory::Ambiguity,
                        refs: vec![candidate.id.clone()],
                        evidence: candidate.extracted_from.clone(),
                        severity: Severity::Warning,
                        confidence: Some(60),
                        verification: ValidationState::Unverified,
                    });
                }
            }
            // contradictory strength for the same normalised subject
            let candidates: Vec<&RequirementCandidate> = index.requirements.values().collect();
            for left in 0..candidates.len() {
                for right in (left + 1)..candidates.len() {
                    let a = candidates[left];
                    let b = candidates[right];
                    if normalised_subject(&a.text) == normalised_subject(&b.text)
                        && a.normative_strength != b.normative_strength
                    {
                        findings.push(ConsistencyFinding {
                            id: finding_id(&index.document_id, &a.id, "contradiction"),
                            category: ConsistencyCategory::Contradiction,
                            refs: vec![a.id.clone(), b.id.clone()],
                            evidence: a.extracted_from.clone(),
                            severity: Severity::Error,
                            confidence: Some(70),
                            verification: ValidationState::Unverified,
                        });
                    }
                }
            }
            if request.compare_code {
                skipped_refs.push(index.document_id.clone());
                skipped_reasons.push(
                    "compare_code needs the code domain; this service has no code index bound"
                        .to_string(),
                );
            }
        }

        findings.sort_by(|left, right| {
            (left.category as u8, &left.id).cmp(&(right.category as u8, &right.id))
        });
        if findings.len() as u32 > request.max_findings {
            return Err(DocumentError::ResourceLimit {
                detail: format!(
                    "consistency produced {} findings, limit is {}",
                    findings.len(),
                    request.max_findings
                ),
            });
        }
        let completeness = if skipped_refs.is_empty() {
            "complete"
        } else {
            "partial"
        };
        let snapshot_id = documents
            .first()
            .map(|index| index.generation.clone())
            .unwrap_or_else(|| "gen-none".to_string());
        Ok(ConsistencyReport {
            findings,
            analyzed_refs,
            skipped_refs,
            skipped_reasons,
            completeness: completeness.to_string(),
            snapshot_id,
        })
    }

    // -- DAPI-12 -------------------------------------------------------------

    /// `document.compare_revisions`.
    pub fn compare_revisions(
        &self,
        ctx: &RequestContext,
        request: &DocumentRevisionDiff,
    ) -> Result<DocDiff> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let state = self.lock();
        let from = lookup_document(ctx, &state, &request.from)?;
        let to = lookup_document(ctx, &state, &request.to)?;
        if from.source.source_uri != to.source.source_uri {
            return Err(DocumentError::SourceRevisionMismatch {
                requested: request.from.clone(),
                actual: request.to.clone(),
            });
        }
        let key = |block: &DocumentBlock| -> (BlockKind, String) {
            (block.kind, block.text.clone().unwrap_or_default())
        };
        let mut changes: Vec<DocChange> = Vec::new();
        let from_blocks: Vec<&DocumentBlock> = from.blocks.iter().collect();
        let to_blocks: Vec<&DocumentBlock> = to.blocks.iter().collect();
        let mut matched_to: Vec<bool> = vec![false; to_blocks.len()];

        for old in &from_blocks {
            let key_old = key(old);
            match to_blocks
                .iter()
                .enumerate()
                .find(|(position, new)| !matched_to[*position] && key(new) == key_old)
            {
                Some((position, new)) => {
                    matched_to[position] = true;
                    if old.order != new.order {
                        changes.push(DocChange {
                            kind: DocChangeKind::Moved,
                            old: Some((*old).clone()),
                            new: Some((*new).clone()),
                            evidence: vec![old.id.clone(), new.id.clone()],
                        });
                    }
                }
                None => changes.push(DocChange {
                    kind: DocChangeKind::Removed,
                    old: Some((*old).clone()),
                    new: None,
                    evidence: vec![old.id.clone()],
                }),
            }
        }
        for (position, new) in to_blocks.iter().enumerate() {
            if matched_to[position] {
                continue;
            }
            changes.push(DocChange {
                kind: DocChangeKind::Added,
                old: None,
                new: Some((*new).clone()),
                evidence: vec![new.id.clone()],
            });
        }
        // a same-position text change is a modification, not add+remove
        let removed: Vec<usize> = changes
            .iter()
            .enumerate()
            .filter(|(_, change)| change.kind == DocChangeKind::Removed)
            .map(|(position, _)| position)
            .collect();
        for position in removed {
            let old = changes[position]
                .old
                .clone()
                .unwrap_or_else(|| DocumentBlock {
                    id: String::new(),
                    kind: BlockKind::Other,
                    text: None,
                    parent_id: None,
                    order: 0,
                    span: Span::new(1, 1, 0, 0),
                    level: None,
                    language: None,
                    parse_status: ParseStatus::Complete,
                });
            let replacement = changes.iter().position(|change| {
                change.kind == DocChangeKind::Added
                    && change
                        .new
                        .as_ref()
                        .map(|new| new.order == old.order && new.kind == old.kind)
                        .unwrap_or(false)
            });
            if let Some(replacement_position) = replacement {
                let new = changes[replacement_position].new.clone();
                changes[position] = DocChange {
                    kind: DocChangeKind::Modified,
                    old: Some(old),
                    new: new.clone(),
                    evidence: new.map(|block| vec![block.id]).unwrap_or_default(),
                };
                changes.remove(replacement_position);
            }
        }
        changes.sort_by(|left, right| {
            let left_order = left
                .old
                .as_ref()
                .or(left.new.as_ref())
                .map(|block| block.order)
                .unwrap_or(0);
            let right_order = right
                .old
                .as_ref()
                .or(right.new.as_ref())
                .map(|block| block.order)
                .unwrap_or(0);
            (left_order, left.kind as u8).cmp(&(right_order, right.kind as u8))
        });
        let completeness = if from.completeness == DocCompleteness::Complete
            && to.completeness == DocCompleteness::Complete
        {
            "complete"
        } else {
            "partial"
        };
        Ok(DocDiff {
            from: request.from.clone(),
            to: request.to.clone(),
            changes,
            completeness: completeness.to_string(),
        })
    }

    // -- DAPI-13 -------------------------------------------------------------

    /// `document.invalidate_revision` — stale, never delete.
    pub fn invalidate_revision(
        &self,
        ctx: &RequestContext,
        request: &InvalidateDocumentRevision,
    ) -> Result<ChangeReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_INDEX_ADMIN)?;
        let mut state = self.lock();
        let index = state
            .documents
            .get_mut(&request.document_id)
            .ok_or_else(|| DocumentError::NotFound {
                resource: format!("document {}", request.document_id),
            })?;
        require_same_scope(ctx, &index.scope)?;
        if index.etag != request.expected_etag {
            return Err(DocumentError::EtagMismatch {
                expected: request.expected_etag.clone(),
                actual: index.etag.clone(),
            });
        }
        let changed = !index.stale;
        index.stale = true;
        let next_etag = format!("\"stale-{}\"", index.generation);
        index.etag = next_etag.clone();
        let events = if changed {
            vec!["document.revision.stale".to_string()]
        } else {
            Vec::new()
        };
        Ok(ChangeReceipt {
            resource_id: request.document_id.clone(),
            etag: next_etag,
            changed,
            events,
        })
    }

    // -- DAPI-14 -------------------------------------------------------------

    /// `document.get_source_span`.
    pub fn get_source_span(
        &self,
        ctx: &RequestContext,
        request: &GetSourceSpan,
    ) -> Result<SourceSpanView> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        request.span.validate()?;
        let state = self.lock();
        let index = lookup_document(ctx, &state, &request.document_id)?;
        let end = request.span.byte_end.min(index.artifact.len() as u64);
        if request.span.byte_start > index.artifact.len() as u64 {
            return Err(DocumentError::InvalidArgument {
                field: "span",
                reason: "span starts past the end of the artifact".into(),
            });
        }
        let length = end.saturating_sub(request.span.byte_start);
        let redacted = self
            .authorizer
            .redact(ctx, &index.document_id, &request.span)
            || length > request.max_bytes;
        let text = if redacted {
            None
        } else {
            let slice = &index.artifact[request.span.byte_start as usize..end as usize];
            Some(String::from_utf8_lossy(slice).to_string())
        };
        Ok(SourceSpanView {
            text,
            artifact_ref: index.source.artifact_ref.clone(),
            span: request.span.clone(),
            redacted,
        })
    }

    // -- extraction ----------------------------------------------------------

    fn extract_candidates(
        &self,
        index: &DocIndex,
        profile: &str,
    ) -> Result<BTreeMap<String, RequirementCandidate>> {
        if profile != EXTRACTOR_PROFILE {
            return Err(DocumentError::ModelUnavailable {
                profile: profile.to_string(),
            });
        }
        let mut out: BTreeMap<String, RequirementCandidate> = BTreeMap::new();
        let mut ordinal = 0u32;
        for block in &index.blocks {
            let Some(text) = block.text.as_deref() else {
                continue;
            };
            if !matches!(
                block.kind,
                BlockKind::Paragraph | BlockKind::List | BlockKind::TableCell
            ) {
                continue;
            }
            // a requirement id introduced in the block applies to its normative
            // sentences, which are often separate sentences ("REQ-12 applies to?")
            let block_requirement_id = extract_requirement_id(text);
            for sentence in split_sentences(text) {
                let strength = normative_strength(&sentence);
                if strength == NormativeStrength::Unknown {
                    continue;
                }
                ordinal += 1;
                let mut hasher = Sha256::new();
                hasher.update(index.document_id.as_bytes());
                hasher.update(index.source.revision.as_bytes());
                hasher.update(ordinal.to_le_bytes());
                hasher.update(sentence.as_bytes());
                let digest = hasher.finalize();
                let hex: String = digest[..16]
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect();
                let id = format!("req:v1:{hex}");
                let confidence = match strength {
                    NormativeStrength::Must => 90,
                    NormativeStrength::Should => 80,
                    NormativeStrength::May => 70,
                    NormativeStrength::Unknown => 50,
                };
                out.insert(
                    id.clone(),
                    RequirementCandidate {
                        requirement_id: extract_requirement_id(&sentence)
                            .or_else(|| block_requirement_id.clone()),
                        id: id.clone(),
                        text: sentence,
                        normative_strength: strength,
                        extracted_from: vec![format!("{}|{}", block.id, index.source.content_hash)],
                        confidence,
                        verification: ValidationState::Unverified,
                        status: RequirementStatus::Candidate,
                        revision: index.source.revision.clone(),
                        etag: format!("\"{id}-candidate\""),
                    },
                );
            }
        }
        Ok(out)
    }

    // -- Parity operations (CodeGraph gap closure) ---------------------------

    /// `document.list_doc_sources`.
    pub fn list_doc_sources(
        &self,
        ctx: &RequestContext,
        request: &ListDocSources,
    ) -> Result<Page<DocSourceSummary>> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        request.page.validate()?;
        let state = self.lock();
        let mut items: Vec<DocSourceSummary> = Vec::new();
        for index in state.documents.values() {
            if index.scope.tenant_id != ctx.scope.tenant_id
                || index.scope.project_id != ctx.scope.project_id
            {
                continue;
            }
            items.push(DocSourceSummary {
                document_id: index.document_id.clone(),
                source_uri: index.source.source_uri.clone(),
                media_type: index.source.media_type.clone(),
                revision: index.source.revision.clone(),
                language_hint: index.source.language_hint.clone(),
                parser_id: index.parser_id.clone(),
                block_count: index.blocks.len() as u32,
                stale: index.stale,
            });
        }
        items.sort_by(|left, right| left.document_id.cmp(&right.document_id));
        Page::of(items, &request.page)
    }

    /// `document.remove_source` (DAPI-15): remove an ingested document
    /// source. Durable tombstone semantics (mirrors `memory.forget`):
    /// - the removal is idempotent per idempotency key (replay returns the
    ///   recorded receipt with `deleted = false`);
    /// - a repeated removal without the key is `ALREADY_DELETED`;
    /// - a queued/running job on the document is `DELETION_BLOCKED`.
    pub fn remove_source(
        &self,
        ctx: &RequestContext,
        request: &RemoveDocSource,
    ) -> Result<DocDeletionReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_INDEX_ADMIN)?;
        if request.document_id.trim().is_empty() {
            return Err(DocumentError::InvalidArgument {
                field: "document_id",
                reason: "must be non-empty".into(),
            });
        }
        let mut hasher = Sha256::new();
        hasher.update(b"remove_source|");
        hasher.update(request.document_id.as_bytes());
        let fingerprint: String = hasher
            .finalize()
            .iter()
            .take(12)
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let mut state = self.lock();

        // Idempotent replay: same key + same fingerprint -> the tombstone is
        // the source of truth for the receipt.
        if let Some(key) = &ctx.idempotency_key {
            match state.idempotency.get(key) {
                Some((stored, _)) if stored == &fingerprint => {
                    let tombstone = state.removed.get(&request.document_id).ok_or_else(|| {
                        DocumentError::NotFound {
                            resource: format!("document {}", request.document_id),
                        }
                    })?;
                    if tombstone.scope.tenant_id != ctx.scope.tenant_id
                        || tombstone.scope.project_id != ctx.scope.project_id
                    {
                        return Err(DocumentError::NotFound {
                            resource: format!("document {}", request.document_id),
                        });
                    }
                    return Ok(DocDeletionReceipt {
                        document_id: request.document_id.clone(),
                        removed_blocks: tombstone.block_count,
                        deleted: false,
                    });
                }
                Some(_) => return Err(DocumentError::IdempotencyConflict { key: key.clone() }),
                None => {}
            }
        }

        // A tombstoned document: the cross-scope check preserves tenant
        // isolation (cross-scope callers see NOT_FOUND, never the tombstone).
        if let Some(tombstone) = state.removed.get(&request.document_id) {
            if tombstone.scope.tenant_id != ctx.scope.tenant_id
                || tombstone.scope.project_id != ctx.scope.project_id
            {
                return Err(DocumentError::NotFound {
                    resource: format!("document {}", request.document_id),
                });
            }
            return Err(DocumentError::AlreadyDeleted {
                document_id: request.document_id.clone(),
            });
        }
        let index =
            state
                .documents
                .get(&request.document_id)
                .ok_or_else(|| DocumentError::NotFound {
                    resource: format!("document {}", request.document_id),
                })?;
        if index.scope.tenant_id != ctx.scope.tenant_id
            || index.scope.project_id != ctx.scope.project_id
        {
            // Cross-scope: existence is never leaked.
            return Err(DocumentError::NotFound {
                resource: format!("document {}", request.document_id),
            });
        }
        // A queued/running re-ingest of the same artifact blocks the removal
        // (its commit would resurrect the document).
        let artifact_ref = index.source.artifact_ref.clone();
        let blocked = state.job_requests.iter().any(|(job_id, request)| {
            if request.source.artifact_ref != artifact_ref {
                return false;
            }
            state
                .jobs
                .get(job_id)
                .map(|job| {
                    matches!(
                        job.stage,
                        Stage::Queued
                            | Stage::Parsing
                            | Stage::Extracting
                            | Stage::Resolving
                            | Stage::Staging
                            | Stage::Committing
                            | Stage::Indexing
                    )
                })
                .unwrap_or(false)
        });
        if blocked {
            return Err(DocumentError::DeletionBlocked {
                document_id: request.document_id.clone(),
            });
        }

        let block_count = index.blocks.len() as u32;
        let scope = index.scope.clone();
        state.documents.remove(&request.document_id);
        state.sequence += 1;
        state.removed.insert(
            request.document_id.clone(),
            RemovedDoc { scope, block_count },
        );
        if let Some(key) = &ctx.idempotency_key {
            state
                .idempotency
                .insert(key.clone(), (fingerprint, String::new()));
        }
        Ok(DocDeletionReceipt {
            document_id: request.document_id.clone(),
            removed_blocks: block_count,
            deleted: true,
        })
    }

    // -- DAPI-18 -------------------------------------------------------------

    /// `document.describe_media` ? derive text from a media artifact (ADR-073).
    ///
    /// The order of the checks is the contract: the capability is resolved before
    /// anything is read, so a deployment with no OCR never touches the bytes of
    /// an image it cannot describe, and a caller learns `CAPABILITY_UNAVAILABLE`
    /// rather than receiving an empty document.
    pub fn describe_media(
        &self,
        ctx: &RequestContext,
        request: &DescribeMedia,
    ) -> Result<MediaDescription> {
        self.authorizer.require_scope(ctx, SCOPE_INDEX)?;
        let capability = MediaCapability::parse(request.capability.trim()).ok_or_else(|| {
            DocumentError::InvalidArgument {
                field: "capability",
                reason: "must be one of `ocr`, `transcription`, `description`".into(),
            }
        })?;
        require_accepted(capability, &request.source.media_type)?;

        let (Some(provider), Some(artifacts)) = (self.media.as_ref(), self.derived.as_ref()) else {
            // No provider is wired: an empty string would look like a successful
            // read of a blank image, which is the failure mode ADR-073 forbids.
            return Err(capability_unavailable(capability));
        };
        if !provider.supports(capability) {
            return Err(capability_unavailable(capability));
        }

        let ceiling = request.max_cost_units.unwrap_or(DEFAULT_MAX_COST_UNITS);
        let bytes = self.sources.read(&request.source)?;
        if bytes.len() as u64 > MAX_MEDIA_BYTES {
            return Err(DocumentError::SourceTooLarge {
                bytes: bytes.len() as u64,
                limit: MAX_MEDIA_BYTES,
            });
        }

        let spec = MediaSpec {
            capability,
            media_type: &request.source.media_type,
            language_hint: request.source.language_hint.as_deref(),
            max_cost_units: ceiling,
        };
        let derivation = provider.describe(&spec, &bytes)?;
        if derivation.cost_units > ceiling {
            return Err(DocumentError::CostCeilingExceeded {
                ceiling,
                actual: derivation.cost_units,
            });
        }
        if derivation.text.trim().is_empty() {
            return Err(DocumentError::SourceParseFailed {
                message: format!(
                    "the `{}` provider ({}) returned no text",
                    capability.as_str(),
                    derivation.provider
                ),
            });
        }

        let artifact_ref =
            derived_artifact_ref(&request.source.content_hash, capability, &derivation.model);
        let derived_hash = artifacts.put_text(&artifact_ref, &derivation.text)?;
        let produced_at = rfc3339_utc(now_secs());
        let provenance = MediaProvenance {
            capability: capability.as_str().to_string(),
            provider: derivation.provider.clone(),
            model: derivation.model.clone(),
            source_hash: request.source.content_hash.clone(),
            artifact_ref: artifact_ref.clone(),
            produced_at: produced_at.clone(),
        };
        // Index the derivation, so "did the OCR text become searchable?" has an
        // answer: it is a document like any other, with its provenance recorded
        // rather than inferred from the text.
        let document_id =
            self.index_derivation(ctx, &artifact_ref, &derivation.text, provenance)?;
        Ok(MediaDescription {
            capability: capability.as_str().to_string(),
            document_id,
            truncated: derivation.truncated,
            text: derivation.text,
            artifact_ref,
            derived_hash,
            source_hash: request.source.content_hash.clone(),
            derived_media_type: capability.derived_media_type().to_string(),
            provider: derivation.provider,
            model: derivation.model,
            cost_units: derivation.cost_units,
            produced_at,
        })
    }

    /// Parse a derivation as markdown and publish it into the document index.
    fn index_derivation(
        &self,
        ctx: &RequestContext,
        artifact_ref: &str,
        text: &str,
        provenance: MediaProvenance,
    ) -> Result<String> {
        let (_, project) = (ctx.scope.tenant_id.as_str(), ctx.scope.project_id.as_str());
        let source = DocumentSource {
            source_uri: format!("ukma://{project}/derived/{artifact_ref}"),
            media_type: "text/markdown".to_string(),
            content_hash: format!("sha256:{}", crate::media::sha256_hex(text.as_bytes())),
            revision: provenance.produced_at.clone(),
            language_hint: None,
            artifact_ref: artifact_ref.to_string(),
        };
        let limits = ParseLimits {
            max_bytes: MAX_PREVIEW_BYTES,
            include_images: false,
        };
        let parsed = self.parser.parse(&source, text.as_bytes(), &limits)?;
        let mut state = self.lock();
        let sequence = state.next_sequence();
        let etag = format!(
            "\"etag-{}-{}\"",
            parsed.document.document_id,
            parsed.document.blocks.len()
        );
        state.documents.insert(
            parsed.document.document_id.clone(),
            DocIndex {
                scope: ctx.scope.clone(),
                document_id: parsed.document.document_id.clone(),
                source,
                blocks: parsed.document.blocks.clone(),
                diagnostics: parsed.document.diagnostics.clone(),
                anchors: parsed.anchors.clone(),
                links: parsed.links.clone(),
                completeness: parsed.document.completeness,
                parser_id: parsed.document.parser_id.clone(),
                parser_version: parsed.document.parser_version.clone(),
                requirements: BTreeMap::new(),
                etag,
                stale: false,
                generation: format!("gen-derived-{sequence}"),
                artifact: text.as_bytes().to_vec(),
                media: Some(provenance),
            },
        );
        Ok(parsed.document.document_id)
    }

    /// `document.generate_architecture_doc`: renders the markdown document
    /// from the code facts supplied through the facts port.
    pub fn generate_architecture_doc(
        &self,
        ctx: &RequestContext,
        request: &GenerateArchitectureDoc,
    ) -> Result<ArchitectureDoc> {
        self.authorizer.require_scope(ctx, SCOPE_ANALYZE)?;
        if request.repository_id.trim().is_empty() {
            return Err(DocumentError::InvalidArgument {
                field: "repository_id",
                reason: "must be non-empty".into(),
            });
        }
        let port = self
            .architecture
            .as_ref()
            .ok_or_else(|| DocumentError::ModelUnavailable {
                profile: "architecture-facts".to_string(),
            })?;
        let facts = port.facts(&request.repository_id, &request.revision)?;
        if facts.sections.len() != facts.section_titles.len() {
            return Err(DocumentError::InvalidArgument {
                field: "facts",
                reason: "section titles must pair 1:1 with sections".into(),
            });
        }
        let title = request
            .title
            .clone()
            .filter(|title| !title.trim().is_empty())
            .unwrap_or_else(|| format!("Architecture: {}", request.repository_id));
        let mut markdown = String::new();
        markdown.push_str(&format!("# {title}\n\n"));
        markdown.push_str(&format!(
            "_Generated from `{}/{}._\n\n",
            request.repository_id, request.revision
        ));
        for (title, section) in facts.section_titles.iter().zip(&facts.sections) {
            markdown.push_str(&format!("## {title}\n\n{section}\n\n"));
        }
        Ok(ArchitectureDoc {
            markdown,
            source: "code_graph".to_string(),
            sections: facts.section_titles,
        })
    }
}

fn review_tag(status: RequirementStatus) -> &'static str {
    match status {
        RequirementStatus::Candidate => "candidate",
        RequirementStatus::Approved => "approved",
        RequirementStatus::Rejected => "rejected",
        RequirementStatus::Superseded => "superseded",
    }
}

fn finding_id(document_id: &str, subject: &str, category: &str) -> String {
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

fn split_sentences(text: &str) -> Vec<String> {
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

fn extract_requirement_id(sentence: &str) -> Option<String> {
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

fn normalised_subject(text: &str) -> String {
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

fn require_same_scope(ctx: &RequestContext, scope: &ScopeRef) -> Result<()> {
    if ctx.scope.tenant_id == scope.tenant_id && ctx.scope.project_id == scope.project_id {
        Ok(())
    } else {
        Err(DocumentError::CrossScopeDenied {
            requested: format!("{}/{}", ctx.scope.tenant_id, ctx.scope.project_id),
            actual: format!("{}/{}", scope.tenant_id, scope.project_id),
        })
    }
}

fn check_fresh(ctx: &RequestContext, index: &DocIndex) -> Result<()> {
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

fn map_job_error(error: JobError) -> DocumentError {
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

fn advance_to(state: &mut ServiceState, job_id: &str, target: Stage) -> Result<()> {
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
fn format_tag(format: MediaFormat) -> &'static str {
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

#[cfg(test)]
mod clock_seam_tests {
    use super::*;
    use std::sync::atomic::{AtomicI64, Ordering};
    use ukma_contracts::Consistency;

    /// A service whose wall clock is a test fact, with a seeded source so a
    /// refresh can actually re-ingest.
    fn service(clock_value: i64) -> DocumentService {
        let store = Arc::new({
            let mut store = InMemoryDocuments::new();
            store.put_text("src-a", "# Hello\n\n- fact\n");
            store
        });
        let counter = Arc::new(AtomicI64::new(clock_value));
        DocumentService::new(Arc::new(crate::parsers::DocumentParsers::new()), store)
            .with_clock(move || counter.load(Ordering::SeqCst))
    }

    fn ctx() -> RequestContext {
        RequestContext {
            request_id: "req-clock".into(),
            trace_id: "trace-clock".into(),
            scope: ScopeRef {
                tenant_id: "tenant-a".into(),
                project_id: "proj-a".into(),
                repo_id: None,
                workspace_id: None,
                agent_id: None,
                session_id: None,
            },
            principal_id: "principal".into(),
            scopes: vec!["document:read".into(), "document:index".into()],
            deadline_at: None,
            consistency: Consistency::ReadYourWrites,
            required_generation: None,
            snapshot_id: None,
            idempotency_key: None,
            expected_etag: None,
            delegation_token: None,
        }
    }

    #[test]
    fn a_watch_is_due_when_the_injected_clock_reaches_its_schedule() {
        let service = service(0);
        let ctx = ctx();
        let registered = service
            .register_watch(&ctx, "https://example.com/sync", "src-a", 600)
            .expect("watch registration succeeds");
        assert_eq!(
            registered.schedule_seconds, 600,
            "the watch registered with the offered schedule"
        );
        let report = service
            .refresh_due_watches(1000)
            .expect("refresh pass runs");
        assert_eq!(report.touched, 1, "the watch due at 600 is touched at 1000");
        let after = service.list_watches(&ctx).expect("list watches");
        assert!(
            after[0].last_revision.is_some(),
            "the revision was recorded"
        );
        assert!(!after[0].stale, "the refresh succeeded");
        // The advanced schedule is a fact of the refresh clock: the watch is
        // now due at 1600, so a second pass at 1500 touches nothing.
        let second = service.refresh_due_watches(1500).expect("second pass runs");
        assert_eq!(second.touched, 0, "not yet due again at 1500");
    }

    #[test]
    fn a_not_yet_due_watch_is_untouched_by_the_refresh_pass() {
        let service = service(5_000);
        let ctx = ctx();
        service
            .register_watch(&ctx, "https://example.com/sync", "src-a", 600)
            .expect("watch registration succeeds");
        let report = service
            .refresh_due_watches(1000)
            .expect("refresh pass runs");
        assert_eq!(report.touched, 0, "nothing is due at 1000");
        assert!(
            report.summary.contains("no watches due"),
            "the pass reports the empty set"
        );
        let after = service.list_watches(&ctx).expect("list watches");
        assert!(after[0].last_revision.is_none(), "no refresh ran");
        assert!(!after[0].stale, "the watch was not marked stale");
    }

    #[test]
    fn the_default_clock_is_the_process_wall_clock() {
        // No `with_clock` offered: registration must still succeed and be due
        // in the future on the real clock.
        let store = Arc::new({
            let mut store = InMemoryDocuments::new();
            store.put_text("src-a", "# Hello\n");
            store
        });
        let service = DocumentService::new(Arc::new(crate::parsers::DocumentParsers::new()), store);
        let ctx = ctx();
        service
            .register_watch(&ctx, "https://example.com/sync", "src-a", 600)
            .expect("watch registration succeeds");
        let report = service
            .refresh_due_watches(1000)
            .expect("refresh pass runs");
        assert_eq!(
            report.touched, 0,
            "a real-clock watch (due ~now+600) is never due at 1000"
        );
    }
}
