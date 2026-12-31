//! The traceability service: TAPI-01..13 (§35.2).
//!
//! Endpoint heads, requirement authorisation and revision snapshots arrive through
//! explicit seams (`observe_endpoint`, `register_requirement`, `record_snapshot`)
//! because they belong to ingestion and policy, not to this domain. Nothing here
//! invents a head revision or an authorisation decision.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use serde_json::json;
use storage_ports::{OutboxEvent, OutboxPort};
use ukma_contracts::{RequestContext, ScopeRef};

use crate::analysis::{self, CoverageInputs, RequirementEntry};
use crate::domain::{
    build_page, AcceptDecision, AcceptLink, Completeness, Conclusion, CoverageQuery,
    CoverageReport, CurrentApplicability, DerivationGet, DerivationProvenance, DerivationRecord,
    DesignVerdict, DesignVerify, DesignVerifyDirection, DesignVerifyResult, EndpointKind, Evidence,
    EvidenceReport, ExplainEvidence, GapQuery, GapReport, GetLink, GetTraceJob, IndexFreshness,
    JobHandle, JobView, ListLinks, Page, PageRequest, PolicySetResult, ProposeLink, Ref, Result,
    RevalidateStale, RevalidationPolicySet, RevokeLink, TraceError, TraceImpact, TraceImpactQuery,
    TraceKind, TraceLink, TraceLinkInput, TraceRevisionDiff, TraceRevisionDiffResult, TraceState,
    ValidateLink,
};
use crate::link::EndpointHeads;

/// Scope needed to propose a link.
pub const SCOPE_WRITE: &str = "trace:write";
/// Scope needed to verify a link.
pub const SCOPE_VERIFY: &str = "trace:verify";
/// Scope needed to accept, reject or revoke a link.
pub const SCOPE_APPROVE: &str = "trace:approve";
/// Scope needed to read links.
pub const SCOPE_READ: &str = "trace:read";
/// Scope needed to register endpoints and snapshots.
pub const SCOPE_ADMIN: &str = "trace:admin";

/// Authorization decisions.
pub trait TraceAuthorizer: Send + Sync {
    /// Require `scope` on the context.
    fn require_scope(&self, ctx: &RequestContext, scope: &str) -> Result<()>;
}

/// Default authorizer: the delegated scope must be present.
#[derive(Debug, Default, Clone, Copy)]
pub struct ScopeAuthorizer;

impl TraceAuthorizer for ScopeAuthorizer {
    fn require_scope(&self, ctx: &RequestContext, scope: &str) -> Result<()> {
        if ctx.scopes.iter().any(|granted| granted == scope) {
            Ok(())
        } else {
            Err(TraceError::Forbidden {
                required_scope: scope.to_string(),
            })
        }
    }
}

/// Time source.
pub trait TraceClock: Send + Sync {
    /// Current instant as an RFC 3339 UTC string.
    fn now(&self) -> String;
}

/// Clock backed by the fixed simulation instant used by tests and fixtures.
#[derive(Debug, Clone)]
pub struct FixedClock {
    now: Arc<Mutex<i64>>,
}

impl Default for FixedClock {
    fn default() -> Self {
        Self {
            now: Arc::new(Mutex::new(1_000_000_000)),
        }
    }
}

impl FixedClock {
    /// Clock pinned at an instant.
    pub fn new(seconds: i64) -> Self {
        Self {
            now: Arc::new(Mutex::new(seconds)),
        }
    }

    /// Advance the clock.
    pub fn advance(&self, seconds: i64) {
        let mut guard = self.now.lock().expect("clock poisoned");
        *guard += seconds;
    }
}

impl TraceClock for FixedClock {
    fn now(&self) -> String {
        let seconds = *self.now.lock().expect("clock poisoned");
        crate::time::format_rfc3339(seconds)
    }
}

/// Wall clock.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl TraceClock for SystemClock {
    fn now(&self) -> String {
        crate::time::format_rfc3339(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_secs() as i64)
                .unwrap_or(0),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Endpoint {
    scope: (String, String),
    kind: EndpointKind,
    head_revision: Option<String>,
    authorised: bool,
    in_scope: bool,
    index: IndexFreshness,
}

#[derive(Debug, Clone)]
struct Snapshot {
    /// Link id to (etag, state) at snapshot time.
    links: BTreeMap<String, (String, TraceState)>,
}

#[derive(Debug, Clone)]
struct RevalidationJob {
    job_id: String,
    stage: String,
    diagnostics: Vec<String>,
    committed: bool,
}

#[derive(Debug, Default)]
struct ServiceState {
    links: BTreeMap<String, TraceLink>,
    endpoints: BTreeMap<String, Endpoint>,
    snapshots: BTreeMap<String, Snapshot>,
    jobs: BTreeMap<String, RevalidationJob>,
    /// The installed revalidation policy, keyed by `(tenant, project)`: one
    /// tenant/admin must not overwrite or read another project's policy
    /// (the endpoints are keyed the same way). The value carries the
    /// per-scope policy version.
    policies: BTreeMap<(String, String), (u64, RevalidationPolicySet)>,
    /// The recorded derivations (U8 single record), keyed by `derivation_id`.
    derivations: BTreeMap<String, DerivationProvenance>,
    sequence: u64,
}

impl ServiceState {
    fn next_sequence(&mut self) -> u64 {
        self.sequence += 1;
        self.sequence
    }
}

/// One event publication failure the service recorded instead of dropping it.
///
/// The at-least-once contract (ADR-066) is only honest when a failed enqueue
/// is observable: the memory domain records its event failures per INV-06,
/// and so does this service — a dropped event would otherwise be invisible
/// to the audit trail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraceEventFailure {
    /// The event id that failed to enqueue.
    pub event_id: String,
    /// The event type.
    pub event_type: String,
    /// Why the enqueue failed.
    pub reason: String,
}

/// How many event publication failures the service keeps (most recent last).
pub const MAX_EVENT_FAILURES: usize = 64;

/// Reference implementation of the traceability domain service.
pub struct TraceabilityService {
    authorizer: Arc<dyn TraceAuthorizer>,
    clock: Arc<dyn TraceClock>,
    state: Mutex<ServiceState>,
    outbox: Option<Arc<dyn OutboxPort>>,
    scope: Option<ScopeRef>,
    event_seq: AtomicU64,
    /// Event publication failures, recorded by `emit` (a separate lock: `emit`
    /// runs while callers hold the state lock, so it must not take it).
    event_failures: Mutex<Vec<TraceEventFailure>>,
}

impl std::fmt::Debug for TraceabilityService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TraceabilityService").finish()
    }
}

impl Default for TraceabilityService {
    fn default() -> Self {
        Self::new()
    }
}

fn link_etag(id: &str, revision: u32) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(id.as_bytes());
    hasher.update([0u8]);
    hasher.update(revision.to_le_bytes());
    let digest = hasher.finalize();
    let mut out = String::with_capacity(16);
    for byte in &digest[..8] {
        out.push_str(&format!("{byte:02x}"));
    }
    format!("\"{out}\"")
}

impl TraceabilityService {
    /// New service with the default authorizer and a wall clock.
    ///
    /// No outbox is connected by default: the service runs in pure in-memory
    /// mode and emits no events (tests, benchmarks).
    pub fn new() -> Self {
        Self {
            authorizer: Arc::new(ScopeAuthorizer),
            clock: Arc::new(SystemClock),
            state: Mutex::new(ServiceState::default()),
            outbox: None,
            scope: None,
            event_seq: AtomicU64::new(0),
            event_failures: Mutex::new(Vec::new()),
        }
    }

    /// Connect a durable outbox (and its scope) so that link state changes
    /// emit their registered trace events. Event metadata (type, dedup,
    /// retention) lives in the closed event registry (§40.6); this method
    /// only supplies the payload.
    pub fn with_outbox(mut self, scope: ScopeRef, outbox: Arc<dyn OutboxPort>) -> Self {
        self.scope = Some(scope);
        self.outbox = Some(outbox);
        self
    }

    /// Replace the authorizer.
    pub fn with_authorizer(mut self, authorizer: Arc<dyn TraceAuthorizer>) -> Self {
        self.authorizer = authorizer;
        self
    }

    /// Replace the clock.
    pub fn with_clock(mut self, clock: Arc<dyn TraceClock>) -> Self {
        self.clock = clock;
        self
    }

    fn lock(&self) -> MutexGuard<'_, ServiceState> {
        self.state
            .lock()
            .expect("traceability service state poisoned")
    }

    fn scope_of(ctx: &RequestContext) -> (String, String) {
        (ctx.scope.tenant_id.clone(), ctx.scope.project_id.clone())
    }

    /// Emit one registered trace event to the connected outbox.
    ///
    /// No-op when no outbox is connected. Fail-closed: a failed enqueue must
    /// not corrupt link state, so the error is dropped (the outbox is
    /// at-least-once; a projection failure is dead-lettered by the consumer).
    fn emit(
        &self,
        event_type: &str,
        aggregate_ref: &str,
        revision: u64,
        payload: serde_json::Value,
    ) {
        let (Some(outbox), Some(scope)) = (&self.outbox, &self.scope) else {
            return;
        };
        let seq = self.event_seq.fetch_add(1, Ordering::Relaxed);
        let event = OutboxEvent {
            event_id: format!("trace-ev:{seq}:{event_type}:{aggregate_ref}"),
            event_type: event_type.to_string(),
            event_version: 1,
            aggregate_ref: aggregate_ref.to_string(),
            aggregate_revision: revision,
            payload,
            idempotency_key: Some(format!("trace:{event_type}:{aggregate_ref}:{revision}")),
        };
        // A failed enqueue is recorded, never dropped silently: the event is
        // lost for this process, but the audit trail shows it (INV-06 posture).
        if let Err(error) = outbox.enqueue(scope, event) {
            let mut failures = self
                .event_failures
                .lock()
                .expect("traceability event failures lock poisoned");
            if failures.len() == MAX_EVENT_FAILURES {
                failures.remove(0);
            }
            failures.push(TraceEventFailure {
                event_id: format!("trace-ev:{seq}:{event_type}:{aggregate_ref}"),
                event_type: event_type.to_string(),
                reason: error.to_string(),
            });
        }
    }

    /// The event publication failures recorded so far (most recent last,
    /// bounded by [`MAX_EVENT_FAILURES`]).
    pub fn event_failures(&self) -> Vec<TraceEventFailure> {
        self.event_failures
            .lock()
            .expect("traceability event failures lock poisoned")
            .clone()
    }

    fn check_endpoint_scope(
        state: &ServiceState,
        ctx: &RequestContext,
        reference: &Ref,
    ) -> Result<()> {
        match state.endpoints.get(&reference.id) {
            Some(endpoint) => {
                let requested = Self::scope_of(ctx);
                if endpoint.scope == requested {
                    Ok(())
                } else {
                    Err(TraceError::CrossScopeDenied {
                        requested: format!("{}/{}", requested.0, requested.1),
                        actual: format!("{}/{}", endpoint.scope.0, endpoint.scope.1),
                    })
                }
            }
            None => Ok(()),
        }
    }

    fn require_scope_match(&self, ctx: &RequestContext, reference: &Ref) -> Result<()> {
        let state = self.lock();
        Self::check_endpoint_scope(&state, ctx, reference)
    }

    /// Register an endpoint with its current head revision and visibility.
    ///
    /// Ingestion calls this; on the wire the head comes from the code/document
    /// analysis jobs, not from this domain.
    pub fn register_endpoint(
        &self,
        ctx: &RequestContext,
        reference: &Ref,
        kind: EndpointKind,
        authorised: bool,
        in_scope: bool,
        index: IndexFreshness,
    ) -> Result<()> {
        self.authorizer.require_scope(ctx, SCOPE_ADMIN)?;
        if reference.id.trim().is_empty() {
            return Err(TraceError::InvalidArgument {
                field: "endpoint.id".to_string(),
                reason: "must be non-empty".to_string(),
            });
        }
        let mut state = self.lock();
        state.endpoints.insert(
            reference.id.clone(),
            Endpoint {
                scope: Self::scope_of(ctx),
                kind,
                head_revision: Some(reference.revision.clone()),
                authorised,
                in_scope,
                index,
            },
        );
        Ok(())
    }

    /// Record a new head revision for an endpoint.
    ///
    /// Every link that asserted the previous revision becomes `stale` in the
    /// workflow while its historical validity is untouched (§40.3).
    pub fn observe_endpoint(&self, ctx: &RequestContext, endpoint: &Ref) -> Result<u32> {
        self.authorizer.require_scope(ctx, SCOPE_ADMIN)?;
        let instant = self.clock.now();
        let mut state = self.lock();
        let requested = Self::scope_of(ctx);
        let record = state
            .endpoints
            .get_mut(&endpoint.id)
            .ok_or_else(|| TraceError::NotFound {
                resource: format!("endpoint {}", endpoint.id),
            })?;
        if record.scope != requested {
            return Err(TraceError::CrossScopeDenied {
                requested: format!("{}/{}", requested.0, requested.1),
                actual: format!("{}/{}", record.scope.0, record.scope.1),
            });
        }
        record.head_revision = Some(endpoint.revision.clone());
        let mut affected = 0u32;
        let mut stale_events: Vec<(String, String, String, String)> = Vec::new();
        let endpoints = state.endpoints.clone();
        let links = std::mem::take(&mut state.links);
        let mut updated: BTreeMap<String, TraceLink> = BTreeMap::new();
        for (id, mut link) in links {
            let asserted = if link.source.id == endpoint.id {
                link.source_revision.clone()
            } else if link.target.id == endpoint.id {
                link.target_revision.clone()
            } else {
                updated.insert(id, link);
                continue;
            };
            let heads = self.heads_for(&endpoints, &link);
            let index = endpoints
                .get(&link.source.id)
                .map(|endpoint| endpoint.index)
                .unwrap_or(IndexFreshness::Unknown);
            if asserted == endpoint.revision {
                // The head is where the link asserted it: no staleness
                // transition — but the validity still gets recomputed, since a
                // link that asserted a newer revision carries
                // `RequiresRevalidation` until the head catches up.
                link.validity = crate::link::assess(&link, &heads, index, &instant);
                updated.insert(id, link);
                continue;
            }
            if crate::link::can_transition(link.state, TraceState::Stale) {
                crate::link::transition(&mut link, TraceState::Stale, &instant)?;
                affected += 1;
                stale_events.push((
                    id.clone(),
                    endpoint.id.clone(),
                    asserted,
                    endpoint.revision.clone(),
                ));
            }
            link.validity = crate::link::assess(&link, &heads, index, &instant);
            updated.insert(id, link);
        }
        state.links = updated;
        for (link_id, endpoint_id, asserted, observed) in stale_events {
            self.emit(
                "trace.link.stale",
                &link_id,
                state.sequence,
                json!({
                    "link_id": link_id,
                    "endpoint_id": endpoint_id,
                    "asserted_revision": asserted,
                    "observed_head_revision": observed,
                }),
            );
        }
        Ok(affected)
    }

    /// Record the current link set as a revision snapshot (TAPI-10 input).
    pub fn record_snapshot(&self, ctx: &RequestContext, revision_id: &str) -> Result<usize> {
        self.authorizer.require_scope(ctx, SCOPE_ADMIN)?;
        if revision_id.trim().is_empty() {
            return Err(TraceError::InvalidArgument {
                field: "revision_id".to_string(),
                reason: "must be non-empty".to_string(),
            });
        }
        let mut state = self.lock();
        let scope = Self::scope_of(ctx);
        let links: BTreeMap<String, (String, TraceState)> = state
            .links
            .iter()
            .filter(|(_, link)| {
                let source = state.endpoints.get(&link.source.id);
                let target = state.endpoints.get(&link.target.id);
                matches!(
                    (source, target),
                    (Some(source), Some(target))
                        if source.scope == scope && target.scope == scope
                )
            })
            .map(|(id, link)| (id.clone(), (link.etag.clone(), link.state)))
            .collect();
        let count = links.len();
        // The snapshot key carries the scope: two tenants recording the same
        // revision id must not overwrite or read each other's snapshot.
        state.snapshots.insert(
            format!("{}/{}/{}", scope.0, scope.1, revision_id),
            Snapshot { links },
        );
        Ok(count)
    }

    /// Links fully inside the requested scope: both endpoints are registered
    /// and in scope. This is the isolation boundary every report view applies —
    /// a sibling tenant/project's links are never counted.
    fn scoped_links(state: &ServiceState, scope: &(String, String)) -> Vec<TraceLink> {
        state
            .links
            .values()
            .filter(|link| {
                let source = state.endpoints.get(&link.source.id);
                let target = state.endpoints.get(&link.target.id);
                matches!(
                    (source, target),
                    (Some(source), Some(target))
                        if source.scope == *scope && target.scope == *scope
                )
            })
            .cloned()
            .collect()
    }

    /// The requirement entries visible in `scope`, optionally narrowed to an
    /// explicit id set.
    fn scoped_requirements(
        state: &ServiceState,
        scope: &(String, String),
        explicit: Option<&BTreeSet<&str>>,
    ) -> Vec<RequirementEntry> {
        state
            .endpoints
            .iter()
            .filter(|(_, endpoint)| endpoint.kind == EndpointKind::Requirement)
            .filter(|(_, endpoint)| endpoint.scope == *scope)
            .filter(|(id, _)| match explicit {
                Some(explicit) => explicit.is_empty() || explicit.contains(id.as_str()),
                None => true,
            })
            .map(|(id, endpoint)| RequirementEntry {
                reference: Ref::new(
                    id.clone(),
                    "requirement",
                    endpoint.head_revision.clone().unwrap_or_default(),
                ),
                authorised: endpoint.authorised,
                in_scope: endpoint.in_scope,
            })
            .collect()
    }

    fn heads_for(&self, endpoints: &BTreeMap<String, Endpoint>, link: &TraceLink) -> EndpointHeads {
        EndpointHeads {
            source: endpoints
                .get(&link.source.id)
                .and_then(|endpoint| endpoint.head_revision.clone()),
            target: endpoints
                .get(&link.target.id)
                .and_then(|endpoint| endpoint.head_revision.clone()),
        }
    }

    fn reindex(&self, state: &mut ServiceState, instant: &str) {
        let endpoints = state.endpoints.clone();
        for link in state.links.values_mut() {
            let heads = self.heads_for(&endpoints, link);
            let index = endpoints
                .get(&link.source.id)
                .map(|endpoint| endpoint.index)
                .unwrap_or(IndexFreshness::Unknown);
            link.validity = crate::link::assess(link, &heads, index, instant);
        }
    }

    fn lookup(&self, state: &ServiceState, id: &str) -> Result<TraceLink> {
        state
            .links
            .get(id)
            .cloned()
            .ok_or_else(|| TraceError::NotFound {
                resource: format!("link {id}"),
            })
    }

    fn check_etag(expected: &str, link: &TraceLink) -> Result<()> {
        if expected == link.etag {
            Ok(())
        } else {
            Err(TraceError::EtagMismatch {
                expected: expected.to_string(),
                actual: link.etag.clone(),
            })
        }
    }

    // -- TAPI-01 -------------------------------------------------------------

    /// `traceability.propose_link` — record a candidate link.
    pub fn propose_link(&self, ctx: &RequestContext, request: &ProposeLink) -> Result<TraceLink> {
        self.authorizer.require_scope(ctx, SCOPE_WRITE)?;
        let input: &TraceLinkInput = &request.link;
        if input.evidence.is_empty() {
            return Err(TraceError::EvidenceRequired {
                operation: "traceability.propose_link".to_string(),
            });
        }
        if input.source.id == input.target.id {
            return Err(TraceError::InvalidArgument {
                field: "target".to_string(),
                reason: "a link cannot point at itself".to_string(),
            });
        }
        self.require_scope_match(ctx, &input.source)?;
        self.require_scope_match(ctx, &input.target)?;
        let mut state = self.lock();
        for endpoint in [&input.source, &input.target] {
            if !state.endpoints.contains_key(&endpoint.id) {
                return Err(TraceError::NotFound {
                    resource: format!("endpoint {}", endpoint.id),
                });
            }
        }
        let sequence = state.next_sequence();
        let id = format!(
            "link:{}:{}:{}",
            ctx.scope.tenant_id, ctx.scope.project_id, sequence
        );
        let instant = self.clock.now();
        let mut link = TraceLink {
            reference: Ref::new(id.clone(), "trace_link", link_etag(&id, 1)),
            source: input.source.clone(),
            target: input.target.clone(),
            kind: input.kind,
            state: TraceState::Proposed,
            evidence: Vec::new(),
            rationale: input.rationale.clone(),
            created_at: instant.clone(),
            verified_at: None,
            source_revision: input.source.revision.clone(),
            target_revision: input.target.revision.clone(),
            etag: link_etag(&id, 1),
            validity: crate::domain::ValidityVector {
                historical_validity: crate::domain::HistoricalValidity::Unverified,
                current_applicability: CurrentApplicability::Unknown,
                index_freshness: IndexFreshness::Unknown,
                asserted_source_revision: input.source.revision.clone(),
                observed_head_revision: None,
                assessed_at: instant.clone(),
                evidence_refs: Vec::new(),
            },
        };
        crate::link::append_evidence(&mut link, &input.evidence)?;
        let heads = self.heads_for(&state.endpoints, &link);
        let index = state
            .endpoints
            .get(&link.source.id)
            .map(|endpoint| endpoint.index)
            .unwrap_or(IndexFreshness::Unknown);
        link.validity = crate::link::assess(&link, &heads, index, &instant);
        state.links.insert(id.clone(), link.clone());
        self.emit(
            "trace.link.proposed",
            &id,
            state.sequence,
            json!({ "operation_id": "traceability.propose_link", "projection_type": "trace" }),
        );
        Ok(link)
    }

    // -- TAPI-02 -------------------------------------------------------------

    /// `traceability.validate_link` — verify or reject a proposed link.
    pub fn validate_link(&self, ctx: &RequestContext, request: &ValidateLink) -> Result<TraceLink> {
        self.authorizer.require_scope(ctx, SCOPE_VERIFY)?;
        if request.evidence_ids.is_empty() {
            return Err(TraceError::EvidenceRequired {
                operation: "traceability.validate_link".to_string(),
            });
        }
        let instant = self.clock.now();
        let mut state = self.lock();
        let mut link = self.lookup(&state, &request.link.id)?;
        Self::check_endpoint_scope(&state, ctx, &link.source)?;
        Self::check_endpoint_scope(&state, ctx, &link.target)?;
        Self::check_etag(&request.expected_etag, &link)?;
        for id in &request.evidence_ids {
            if !link.evidence.iter().any(|item| &item.evidence_id == id) {
                return Err(TraceError::NotFound {
                    resource: format!("evidence {id}"),
                });
            }
        }
        // Both asserted revisions must still be the observed heads.
        for (endpoint, asserted) in [
            (&link.source, &link.source_revision),
            (&link.target, &link.target_revision),
        ] {
            if let Some(record) = state.endpoints.get(&endpoint.id) {
                if let Some(head) = &record.head_revision {
                    if head != asserted {
                        return Err(TraceError::SourceRevisionMismatch {
                            endpoint: endpoint.id.clone(),
                            asserted: asserted.clone(),
                            observed: head.clone(),
                        });
                    }
                }
            }
        }
        crate::link::transition(&mut link, TraceState::Validated, &instant)?;
        // The revision comes from the service sequence, like accept/revoke:
        // the etag is a fixed-width hash, so deriving the revision from the
        // previous etag's length would pin every validation at one revision.
        let revision = state.next_sequence() as u32 + 1;
        link.etag = link_etag(&link.reference.id, revision);
        link.reference.revision = link.etag.clone();
        let heads = self.heads_for(&state.endpoints, &link);
        let index = state
            .endpoints
            .get(&link.source.id)
            .map(|endpoint| endpoint.index)
            .unwrap_or(IndexFreshness::Unknown);
        link.validity = crate::link::assess(&link, &heads, index, &instant);
        state.links.insert(request.link.id.clone(), link.clone());
        self.emit(
            "trace.link.validated",
            &request.link.id,
            state.sequence,
            json!({ "operation_id": "traceability.validate_link", "projection_type": "trace" }),
        );
        Ok(link)
    }

    // -- TAPI-03 -------------------------------------------------------------

    /// `traceability.accept_link` — accept or reject a validated link.
    pub fn accept_link(&self, ctx: &RequestContext, request: &AcceptLink) -> Result<TraceLink> {
        self.authorizer.require_scope(ctx, SCOPE_APPROVE)?;
        let instant = self.clock.now();
        let mut state = self.lock();
        let mut link = self.lookup(&state, &request.link.id)?;
        Self::check_endpoint_scope(&state, ctx, &link.source)?;
        Self::check_endpoint_scope(&state, ctx, &link.target)?;
        Self::check_etag(&request.expected_etag, &link)?;
        if link.state != TraceState::Validated {
            return Err(TraceError::LinkStateConflict {
                link: link.reference.id.clone(),
                state: link.state.as_str().to_string(),
                transition: "be reviewed".to_string(),
            });
        }
        let target = match request.decision {
            AcceptDecision::Accept => TraceState::Accepted,
            AcceptDecision::Reject => TraceState::Rejected,
        };
        crate::link::transition(&mut link, target, &instant)?;
        let revision = state.next_sequence() as u32 + 1;
        link.etag = link_etag(&link.reference.id, revision);
        link.reference.revision = link.etag.clone();
        let heads = self.heads_for(&state.endpoints, &link);
        let index = state
            .endpoints
            .get(&link.source.id)
            .map(|endpoint| endpoint.index)
            .unwrap_or(IndexFreshness::Unknown);
        link.validity = crate::link::assess(&link, &heads, index, &instant);
        state.links.insert(request.link.id.clone(), link.clone());
        self.emit(
            "trace.link.accepted",
            &request.link.id,
            state.sequence,
            json!({ "operation_id": "traceability.accept_link", "projection_type": "trace" }),
        );
        Ok(link)
    }

    // -- TAPI-04 -------------------------------------------------------------

    /// `traceability.revoke_link` — withdraw a link, keeping its history.
    pub fn revoke_link(&self, ctx: &RequestContext, request: &RevokeLink) -> Result<TraceLink> {
        self.authorizer.require_scope(ctx, SCOPE_APPROVE)?;
        if request.reason.trim().is_empty() {
            return Err(TraceError::InvalidArgument {
                field: "reason".to_string(),
                reason: "must be non-empty".to_string(),
            });
        }
        let instant = self.clock.now();
        let mut state = self.lock();
        let mut link = self.lookup(&state, &request.link.id)?;
        Self::check_endpoint_scope(&state, ctx, &link.source)?;
        Self::check_endpoint_scope(&state, ctx, &link.target)?;
        Self::check_etag(&request.expected_etag, &link)?;
        crate::link::transition(&mut link, TraceState::Revoked, &instant)?;
        let revision = state.next_sequence() as u32 + 1;
        link.etag = link_etag(&link.reference.id, revision);
        link.reference.revision = link.etag.clone();
        link.rationale = Some(format!(
            "{} (revoked: {})",
            link.rationale.clone().unwrap_or_default(),
            request.reason
        ));
        let heads = self.heads_for(&state.endpoints, &link);
        let index = state
            .endpoints
            .get(&link.source.id)
            .map(|endpoint| endpoint.index)
            .unwrap_or(IndexFreshness::Unknown);
        link.validity = crate::link::assess(&link, &heads, index, &instant);
        state.links.insert(request.link.id.clone(), link.clone());
        self.emit(
            "trace.link.revoked",
            &request.link.id,
            state.sequence,
            json!({ "operation_id": "traceability.revoke_link", "projection_type": "trace" }),
        );
        Ok(link)
    }

    // -- TAPI-05 -------------------------------------------------------------

    /// `traceability.get_link` — read one link.
    pub fn get_link(&self, ctx: &RequestContext, request: &GetLink) -> Result<TraceLink> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let state = self.lock();
        let link = self.lookup(&state, &request.link.id)?;
        let requested = Self::scope_of(ctx);
        for endpoint in [&link.source, &link.target] {
            if let Some(record) = state.endpoints.get(&endpoint.id) {
                if record.scope != requested {
                    return Err(TraceError::CrossScopeDenied {
                        requested: format!("{}/{}", requested.0, requested.1),
                        actual: format!("{}/{}", record.scope.0, record.scope.1),
                    });
                }
                if !record.authorised {
                    return Err(TraceError::Forbidden {
                        required_scope: format!("read access to {}", endpoint.id),
                    });
                }
            }
        }
        Ok(link)
    }

    // -- TAPI-06 -------------------------------------------------------------

    /// `traceability.list_links` — links around one endpoint.
    pub fn list_links(&self, ctx: &RequestContext, request: &ListLinks) -> Result<Page<TraceLink>> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        request.page.validate()?;
        let state = self.lock();
        let requested = Self::scope_of(ctx);
        let mut links: Vec<TraceLink> = state
            .links
            .values()
            .filter(|link| {
                link.source.id == request.endpoint.id || link.target.id == request.endpoint.id
            })
            .filter(|link| request.kinds.is_empty() || request.kinds.contains(&link.kind))
            .filter(|link| request.states.is_empty() || request.states.contains(&link.state))
            .filter(|link| {
                state
                    .endpoints
                    .get(&link.source.id)
                    .map(|endpoint| endpoint.scope == requested && endpoint.authorised)
                    .unwrap_or(false)
            })
            .cloned()
            .collect();
        links.sort_by(|left, right| left.reference.id.cmp(&right.reference.id));
        build_page(links, &request.page)
    }

    // -- TAPI-07 -------------------------------------------------------------

    /// `traceability.query_coverage` — coverage over authorised requirements.
    pub fn query_coverage(
        &self,
        ctx: &RequestContext,
        request: &CoverageQuery,
    ) -> Result<CoverageReport> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let mut state = self.lock();
        let instant = self.clock.now();
        self.reindex(&mut state, &instant);
        let requested = Self::scope_of(ctx);
        if request.requirement_scope.tenant_id != requested.0
            || request.requirement_scope.project_id != requested.1
        {
            return Err(TraceError::CrossScopeDenied {
                requested: format!(
                    "{}/{}",
                    request.requirement_scope.tenant_id, request.requirement_scope.project_id
                ),
                actual: format!("{}/{}", requested.0, requested.1),
            });
        }
        let explicit: BTreeSet<&str> = request
            .requirement_refs
            .iter()
            .map(|reference| reference.id.as_str())
            .collect();
        let requirements = Self::scoped_requirements(&state, &requested, Some(&explicit));
        let links = Self::scoped_links(&state, &requested);
        let snapshot_id = format!("snapshot-live-{}", state.sequence);
        Ok(analysis::coverage(&CoverageInputs {
            requirements: &requirements,
            links: &links,
            implementation_kinds: if request.implementation_kinds.is_empty() {
                vec![TraceKind::Implements]
            } else {
                request.implementation_kinds.clone()
            },
            accepted_only: request.accepted_only,
            include_unindexed: request.include_unindexed,
            snapshot_id,
        }))
    }

    // -- TAPI-08 -------------------------------------------------------------

    /// `traceability.analyze_change_impact` — bounded impact traversal.
    pub fn analyze_change_impact(
        &self,
        ctx: &RequestContext,
        request: &TraceImpactQuery,
    ) -> Result<TraceImpact> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let mut state = self.lock();
        let instant = self.clock.now();
        self.reindex(&mut state, &instant);
        for reference in &request.changed {
            Self::check_endpoint_scope(&state, ctx, reference)?;
        }
        let links: Vec<TraceLink> = state.links.values().cloned().collect();
        let mut impact =
            analysis::impact(&request.changed, &links, request.max_depth, &request.kinds)?;
        let page = build_page(impact.links.clone(), &request.page)?;
        impact.links = page.items;
        Ok(impact)
    }

    // -- TAPI-09 -------------------------------------------------------------

    /// `traceability.find_design_gaps` — missing implementation and tests.
    pub fn find_design_gaps(&self, ctx: &RequestContext, request: &GapQuery) -> Result<GapReport> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let mut state = self.lock();
        let instant = self.clock.now();
        self.reindex(&mut state, &instant);
        let requested = Self::scope_of(ctx);
        if request.scope.tenant_id != requested.0 || request.scope.project_id != requested.1 {
            return Err(TraceError::CrossScopeDenied {
                requested: format!("{}/{}", request.scope.tenant_id, request.scope.project_id),
                actual: format!("{}/{}", requested.0, requested.1),
            });
        }
        let explicit: BTreeSet<&str> = request
            .requirement_refs
            .iter()
            .map(|reference| reference.id.as_str())
            .collect();
        let requirements = Self::scoped_requirements(&state, &requested, Some(&explicit));
        let links = Self::scoped_links(&state, &requested);
        Ok(analysis::gaps(&requirements, &links))
    }

    // -- TAPI-17 ------------------------------------------------------------

    /// `traceability.design_verify` (W-2.16, ADR-INT-011): a single view over
    /// `GapReport` (TAPI-09) + coverage (TAPI-07). The code dimension is a
    /// forward/reverse/both check; the determination is proposed as a
    /// `TraceLink` (SPECIFIES, Document→Code, evidence = chunk id + confidence)
    /// through the real propose path, so the result is coverable,
    /// revalidatable and auditable.
    pub fn design_verify(
        &self,
        ctx: &RequestContext,
        request: &DesignVerify,
    ) -> Result<DesignVerifyResult> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        self.authorizer.require_scope(ctx, SCOPE_WRITE)?;
        if request.design_ref.trim().is_empty() {
            return Err(TraceError::InvalidArgument {
                field: "design_ref".to_string(),
                reason: "must be non-empty".to_string(),
            });
        }
        // A single view computation over GapReport (TAPI-09) + coverage
        // (TAPI-07); no new analysis logic is introduced.
        let (verdict, gaps, coverage, doc_registered, target_code) = {
            let mut state = self.lock();
            let instant = self.clock.now();
            self.reindex(&mut state, &instant);
            let requested = Self::scope_of(ctx);
            if let Some(endpoint) = state.endpoints.get(&request.design_ref) {
                if endpoint.scope != requested {
                    return Err(TraceError::CrossScopeDenied {
                        requested: format!("{}/{}", requested.0, requested.1),
                        actual: format!("{}/{}", endpoint.scope.0, endpoint.scope.1),
                    });
                }
            }
            // TAPI-07 coverage view.
            let requirements = Self::scoped_requirements(&state, &requested, None);
            let links = Self::scoped_links(&state, &requested);
            let coverage = analysis::coverage(&CoverageInputs {
                requirements: &requirements,
                links: &links,
                implementation_kinds: vec![TraceKind::Implements],
                accepted_only: false,
                include_unindexed: false,
                snapshot_id: format!("snapshot-live-{}", state.sequence),
            });
            // The code dimension (forward / reverse / both).
            let code_filter: BTreeSet<String> = request.code_refs.iter().cloned().collect();
            let code_endpoints: Vec<String> = state
                .endpoints
                .iter()
                .filter(|(_, endpoint)| {
                    endpoint.kind == EndpointKind::Code && endpoint.scope == requested
                })
                .filter(|(id, _)| code_filter.is_empty() || code_filter.contains(id.as_str()))
                .map(|(id, _)| id.clone())
                .collect();
            // forward: the design doc's doc→code links exist and are Applicable.
            let all_doc_code: Vec<&TraceLink> = links
                .iter()
                .filter(|link| link.source.id == request.design_ref && !link.state.is_terminal())
                .filter(|link| {
                    state
                        .endpoints
                        .get(&link.target.id)
                        .map(|endpoint| endpoint.kind == EndpointKind::Code)
                        .unwrap_or(false)
                })
                .collect();
            let forward = if all_doc_code.is_empty() {
                (DesignVerdict::Unknown, Vec::new())
            } else {
                let applicable = all_doc_code
                    .iter()
                    .filter(|link| {
                        link.validity.current_applicability == CurrentApplicability::Applicable
                    })
                    .count();
                if applicable == all_doc_code.len() {
                    (DesignVerdict::Consistent, Vec::new())
                } else {
                    let gap_ids: Vec<String> = all_doc_code
                        .iter()
                        .filter(|link| {
                            link.validity.current_applicability != CurrentApplicability::Applicable
                        })
                        .map(|link| link.target.id.clone())
                        .collect();
                    (DesignVerdict::Divergent, gap_ids)
                }
            };
            // reverse: every in-scope code endpoint is covered by an Applicable
            // doc→code link.
            let reverse = if code_endpoints.is_empty() {
                (DesignVerdict::Unknown, Vec::new())
            } else {
                let gap_ids: Vec<String> = code_endpoints
                    .iter()
                    .filter(|id| {
                        !links.iter().any(|link| {
                            link.target.id == **id
                                && !link.state.is_terminal()
                                && link.validity.current_applicability
                                    == CurrentApplicability::Applicable
                                && state
                                    .endpoints
                                    .get(&link.source.id)
                                    .map(|endpoint| endpoint.kind == EndpointKind::Document)
                                    .unwrap_or(false)
                        })
                    })
                    .cloned()
                    .collect();
                if gap_ids.is_empty() {
                    (DesignVerdict::Consistent, Vec::new())
                } else {
                    (DesignVerdict::Divergent, gap_ids)
                }
            };
            let (verdict, gaps) = match request.direction {
                DesignVerifyDirection::Forward => forward,
                DesignVerifyDirection::Reverse => reverse,
                DesignVerifyDirection::Both => {
                    let (f_verdict, f_gaps) = forward;
                    let (r_verdict, r_gaps) = reverse;
                    let verdict = if f_verdict == DesignVerdict::Divergent
                        || r_verdict == DesignVerdict::Divergent
                    {
                        DesignVerdict::Divergent
                    } else if f_verdict == DesignVerdict::Unknown
                        || r_verdict == DesignVerdict::Unknown
                    {
                        DesignVerdict::Unknown
                    } else {
                        DesignVerdict::Consistent
                    };
                    let mut gaps = f_gaps;
                    gaps.extend(r_gaps);
                    gaps.sort();
                    gaps.dedup();
                    (verdict, gaps)
                }
            };
            let doc_registered = state.endpoints.contains_key(&request.design_ref);
            // The code endpoint the determination is proposed against (a gapped
            // one when divergent, otherwise any in-scope code endpoint).
            let target_code = if !gaps.is_empty() {
                gaps.first().cloned()
            } else {
                code_endpoints.first().cloned()
            };
            (verdict, gaps, coverage, doc_registered, target_code)
        };
        // Propose the determination as a TraceLink (the real propose path, so
        // the result is coverable, revalidatable and auditable).
        let proposed_link = match (doc_registered, &target_code) {
            (true, Some(code_ref)) => {
                let input = TraceLinkInput {
                    source: Ref::new(request.design_ref.clone(), "document", String::new()),
                    target: Ref::new(code_ref.clone(), "code", String::new()),
                    kind: TraceKind::Specifies,
                    evidence: vec![Evidence {
                        evidence_id: format!("chunk:{}", request.design_ref),
                        source_ref: request.design_ref.clone(),
                        confidence: 0.8,
                    }],
                    rationale: Some(format!("design_verify:{}", request.dimension)),
                };
                self.propose_link(ctx, &ProposeLink { link: input })
                    .map(|link| link.reference)
                    .ok()
            }
            _ => None,
        };
        Ok(DesignVerifyResult {
            design_ref: request.design_ref.clone(),
            dimension: request.dimension.clone(),
            direction: request.direction,
            verdict,
            gaps,
            proposed_link,
            coverage_denominator: coverage.denominator,
            coverage_numerator: coverage.numerator,
            coverage_unknown_count: coverage.unknown.len() as u32,
            coverage_ratio: coverage.coverage_ratio,
            coverage_incomplete: coverage.coverage_incomplete,
        })
    }

    // -- TAPI-10 -------------------------------------------------------------

    /// `traceability.compare_revisions` — diff two recorded snapshots.
    pub fn compare_revisions(
        &self,
        ctx: &RequestContext,
        request: &TraceRevisionDiff,
    ) -> Result<TraceRevisionDiffResult> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let state = self.lock();
        let requested = Self::scope_of(ctx);
        if request.scope.tenant_id != requested.0 || request.scope.project_id != requested.1 {
            return Err(TraceError::CrossScopeDenied {
                requested: format!("{}/{}", request.scope.tenant_id, request.scope.project_id),
                actual: format!("{}/{}", requested.0, requested.1),
            });
        }
        let from_key = format!("{}/{}/{}", requested.0, requested.1, request.from_revision);
        let to_key = format!("{}/{}/{}", requested.0, requested.1, request.to_revision);
        let from = state
            .snapshots
            .get(&from_key)
            .ok_or_else(|| TraceError::SourceUnavailable {
                reference: format!("snapshot {}", request.from_revision),
            })?;
        let to = state
            .snapshots
            .get(&to_key)
            .ok_or_else(|| TraceError::SourceUnavailable {
                reference: format!("snapshot {}", request.to_revision),
            })?;
        let mut added = Vec::new();
        let mut changed = Vec::new();
        let mut removed = Vec::new();
        for (id, (etag, state_token)) in &to.links {
            match from.links.get(id) {
                None => {
                    if let Some(link) = state.links.get(id) {
                        added.push(link.clone());
                    }
                }
                Some((previous_etag, previous_state)) => {
                    if previous_etag != etag || previous_state != state_token {
                        if let Some(link) = state.links.get(id) {
                            changed.push(link.clone());
                        }
                    }
                }
            }
        }
        for id in from.links.keys() {
            if !to.links.contains_key(id) {
                if let Some(link) = state.links.get(id) {
                    removed.push(link.clone());
                }
            }
        }
        added.sort_by(|left, right| left.reference.id.cmp(&right.reference.id));
        changed.sort_by(|left, right| left.reference.id.cmp(&right.reference.id));
        removed.sort_by(|left, right| left.reference.id.cmp(&right.reference.id));
        Ok(TraceRevisionDiffResult {
            added,
            changed,
            removed,
        })
    }

    // -- TAPI-11 -------------------------------------------------------------

    /// `traceability.explain_with_evidence` — explain a claim from links.
    pub fn explain_with_evidence(
        &self,
        ctx: &RequestContext,
        request: &ExplainEvidence,
    ) -> Result<EvidenceReport> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let state = self.lock();
        let requested = Self::scope_of(ctx);
        let readable: BTreeSet<String> = state
            .endpoints
            .iter()
            .filter(|(_, endpoint)| endpoint.scope == requested && endpoint.authorised)
            .map(|(id, _)| id.clone())
            .collect();
        let links: Vec<TraceLink> = state.links.values().cloned().collect();
        analysis::explain(
            &request.claim,
            &request.refs,
            &links,
            &readable,
            request.max_tokens,
        )
    }

    // -- TAPI-12 -------------------------------------------------------------

    /// `traceability.revalidate_stale` — queue stale links for revalidation.
    ///
    /// A link whose sources are not available stays `stale`: the job never
    /// auto-accepts anything (§35.2).
    pub fn revalidate_stale(
        &self,
        ctx: &RequestContext,
        request: &RevalidateStale,
    ) -> Result<JobHandle> {
        self.authorizer.require_scope(ctx, SCOPE_VERIFY)?;
        if !request.asynchronous {
            return Err(TraceError::InvalidArgument {
                field: "asynchronous".to_string(),
                reason: "revalidation is asynchronous; pass `asynchronous: true` (§35.2)"
                    .to_string(),
            });
        }
        if request.link_refs.is_empty() {
            return Err(TraceError::InvalidArgument {
                field: "link_refs".to_string(),
                reason: "at least one link is required".to_string(),
            });
        }
        if request.policy_id.trim().is_empty() {
            return Err(TraceError::InvalidArgument {
                field: "policy_id".to_string(),
                reason: "must be non-empty".to_string(),
            });
        }
        let instant = self.clock.now();
        let mut state = self.lock();
        let sequence = state.next_sequence();
        // The job id carries tenant **and** project: a sibling project in the
        // same tenant must not read another project's job status by guessing
        // the sequential id (`get_revalidation_job` enforces the same prefix).
        let job_id = format!(
            "job:trace-revalidation:{}:{}:{}",
            ctx.scope.tenant_id, ctx.scope.project_id, sequence
        );
        let mut revalidated = 0u32;
        let mut still_stale = 0u32;
        let mut skipped = 0u32;
        let mut diagnostics = Vec::new();
        let requested = Self::scope_of(ctx);
        // Pass 1 — resolve and scope-check every link before mutating anything:
        // a CrossScopeDenied on a later link must not leave earlier links
        // half-revalidated with no job recorded.
        let mut walkable: Vec<(String, TraceLink)> = Vec::new();
        for reference in &request.link_refs {
            let Some(link) = state.links.get(&reference.id).cloned() else {
                still_stale += 1;
                diagnostics.push(format!("{} is unavailable and stays stale", reference.id));
                continue;
            };
            // Tenant isolation: a link is only revalidatable by a caller whose
            // scope owns its endpoints (the same check `get_link` applies).
            for endpoint in [&link.source, &link.target] {
                if let Some(record) = state.endpoints.get(&endpoint.id) {
                    if record.scope != requested {
                        return Err(TraceError::CrossScopeDenied {
                            requested: format!("{}/{}", requested.0, requested.1),
                            actual: format!("{}/{}", record.scope.0, record.scope.1),
                        });
                    }
                }
            }
            if link.state != TraceState::Stale {
                // A requested link that is not stale was not revalidated: the
                // job is partial, never "committed with 0 revalidated".
                skipped += 1;
                diagnostics.push(format!(
                    "{} is {} and was not revalidated",
                    reference.id,
                    link.state.as_str()
                ));
                continue;
            }
            let mut available = true;
            for (endpoint, asserted) in [
                (&link.source, &link.source_revision),
                (&link.target, &link.target_revision),
            ] {
                match state.endpoints.get(&endpoint.id) {
                    None => available = false,
                    Some(record) => match &record.head_revision {
                        None => available = false,
                        Some(head) => {
                            if head != asserted {
                                // The head moved on: the link needs a new revision,
                                // not a silent revalidation.
                                available = false;
                                diagnostics.push(format!(
                                    "{} asserted {} but {} is at {}",
                                    reference.id, asserted, endpoint.id, head
                                ));
                            }
                        }
                    },
                }
            }
            if !available {
                still_stale += 1;
                continue;
            }
            walkable.push((reference.id.clone(), link));
        }
        // Pass 2 — mutate the links that passed every check.
        for (link_id, link) in walkable {
            let mut updated = link;
            crate::link::transition(&mut updated, TraceState::Validated, &instant)?;
            let revision = state.next_sequence() as u32 + 1;
            updated.etag = link_etag(&updated.reference.id, revision);
            updated.reference.revision = updated.etag.clone();
            let heads = self.heads_for(&state.endpoints, &updated);
            let index = state
                .endpoints
                .get(&updated.source.id)
                .map(|endpoint| endpoint.index)
                .unwrap_or(IndexFreshness::Unknown);
            updated.validity = crate::link::assess(&updated, &heads, index, &instant);
            state.links.insert(link_id, updated);
            revalidated += 1;
        }
        let incomplete = still_stale > 0 || skipped > 0;
        let stage = if incomplete { "partial" } else { "committed" };
        diagnostics.push(format!(
            "{revalidated} revalidated, {still_stale} still stale, {skipped} skipped (not stale)"
        ));
        state.jobs.insert(
            job_id.clone(),
            RevalidationJob {
                job_id: job_id.clone(),
                stage: stage.to_string(),
                diagnostics,
                committed: !incomplete,
            },
        );
        self.emit(
            "trace.revalidation.accepted",
            &job_id,
            state.sequence,
            json!({ "operation_id": "traceability.revalidate_stale", "projection_type": "trace" }),
        );
        Ok(JobHandle {
            job_id,
            kind: "traceability.revalidate_stale".to_string(),
            stage: stage.to_string(),
        })
    }

    // -- TAPI-13 -------------------------------------------------------------

    /// `traceability.get_revalidation_job` — live view of a revalidation job.
    pub fn get_revalidation_job(
        &self,
        ctx: &RequestContext,
        request: &GetTraceJob,
    ) -> Result<JobView> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        // The same tenant+project prefix `revalidate_stale` mints: a sibling
        // project's job is not readable by guessing the sequential id.
        let expected = format!(
            "job:trace-revalidation:{}:{}:",
            ctx.scope.tenant_id, ctx.scope.project_id
        );
        if !request.job_id.starts_with(&expected) {
            return Err(TraceError::JobNotFound {
                job_id: request.job_id.clone(),
            });
        }
        let state = self.lock();
        let job = state
            .jobs
            .get(&request.job_id)
            .ok_or_else(|| TraceError::JobNotFound {
                job_id: request.job_id.clone(),
            })?;
        Ok(JobView {
            job_id: job.job_id.clone(),
            kind: "traceability.revalidate_stale".to_string(),
            stage: job.stage.clone(),
            canonical_committed: job.committed,
            diagnostics: job.diagnostics.clone(),
        })
    }

    /// `traceability.revalidation_policy_set` (W-2.2, TAPI-12 input).
    ///
    /// Install the revalidation policy that drives auto-invalidation. A policy
    /// maps each of the four endpoint change triggers to an action and a
    /// confidence weight. A policy **never auto-accepts**: `Invalidate`
    /// invalidates, `Review` queues for review; in both cases the link stays
    /// stale until an explicit revalidation job or a human decision.
    pub fn set_revalidation_policy(
        &self,
        ctx: &RequestContext,
        request: &RevalidationPolicySet,
    ) -> Result<PolicySetResult> {
        self.authorizer.require_scope(ctx, SCOPE_ADMIN)?;
        if request.policy_id.trim().is_empty() {
            return Err(TraceError::InvalidArgument {
                field: "policy_id".to_string(),
                reason: "must be non-empty".to_string(),
            });
        }
        for rule in &request.triggers {
            if let Some(confidence) = rule.confidence {
                if !confidence.is_finite() || !(0.0..=1.0).contains(&confidence) {
                    return Err(TraceError::InvalidArgument {
                        field: "confidence".to_string(),
                        reason: "must be finite and in [0,1]".to_string(),
                    });
                }
            }
        }
        let mut state = self.lock();
        // The policy is scoped like the endpoints: `(tenant, project)` keys
        // the installed policy and its version counter.
        let key = (ctx.scope.tenant_id.clone(), ctx.scope.project_id.clone());
        let version = state
            .policies
            .get(&key)
            .map(|(version, _)| version + 1)
            .unwrap_or(1);
        state.policies.insert(key, (version, request.clone()));
        Ok(PolicySetResult {
            policy_id: request.policy_id.clone(),
            version,
        })
    }

    /// The installed revalidation policy, if any (TAPI-14). Scoped: a caller
    /// reads the policy of its own `(tenant, project)`, never another's.
    pub fn revalidation_policy(
        &self,
        ctx: &RequestContext,
    ) -> Result<Option<RevalidationPolicySet>> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let key = (ctx.scope.tenant_id.clone(), ctx.scope.project_id.clone());
        Ok(self
            .lock()
            .policies
            .get(&key)
            .map(|(_, policy)| policy.clone()))
    }

    /// Number of links currently stored (maintenance visibility).
    pub fn link_count(&self) -> usize {
        self.lock().links.len()
    }

    // -- U8: the single derivation record (W-2.4) ---------------------------

    /// `traceability.derivation_record` (W-2.4, TAPI-15).
    ///
    /// Store the single derivation record (U8). The record must be
    /// well-formed (precondition `derivation_wellformed`): the `method` is
    /// one of `extract`/`compile`/`derive`/`merge`, `confidence` is in
    /// `[0,1]`, and the id, producer and both hashes are non-empty. A
    /// `memory.derivation.recorded` audit event (U3) is emitted; a
    /// `TraceKind::DerivedFrom` link carries the stored record as evidence
    /// (the link's `evidence_id` references the `derivation_id`).
    pub fn derivation_record(
        &self,
        ctx: &RequestContext,
        request: &DerivationRecord,
    ) -> Result<DerivationProvenance> {
        self.authorizer.require_scope(ctx, SCOPE_APPROVE)?;
        request.derivation.check_wellformed()?;
        let index_generation = ctx
            .required_generation
            .clone()
            .or_else(|| ctx.snapshot_id.clone())
            .unwrap_or_else(|| "1".to_string());
        let mut state = self.lock();
        let revision = state.next_sequence();
        state.derivations.insert(
            request.derivation.derivation_id.clone(),
            request.derivation.clone(),
        );
        self.emit(
            "memory.derivation.recorded",
            &request.derivation.derivation_id,
            revision,
            json!({
                "operation_id": "traceability.derivation_record",
                "derivation_id": request.derivation.derivation_id,
                "method": request.derivation.method,
                "producer": request.derivation.producer,
                "source_hash": request.derivation.source_hash,
                "target_hash": request.derivation.target_hash,
                "index_generation": index_generation,
            }),
        );
        Ok(request.derivation.clone())
    }

    /// `traceability.derivation_get` (W-2.4, TAPI-16).
    ///
    /// Fetch a recorded derivation (precondition `derivation_exists`).
    pub fn derivation_get(
        &self,
        ctx: &RequestContext,
        request: &DerivationGet,
    ) -> Result<DerivationProvenance> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        match self.lock().derivations.get(&request.derivation_id) {
            Some(derivation) => Ok(derivation.clone()),
            None => Err(TraceError::NotFound {
                resource: request.derivation_id.clone(),
            }),
        }
    }

    /// The recorded derivations (maintenance visibility, `trace:read`).
    pub fn derivation_count(&self) -> usize {
        self.lock().derivations.len()
    }
}

/// The §37 `TraceabilityPort`.
#[allow(async_fn_in_trait)]
pub trait TraceabilityPort: Send + Sync {
    /// TAPI-01.
    async fn propose_link(&self, ctx: &RequestContext, request: &ProposeLink) -> Result<TraceLink>;
    /// TAPI-02.
    async fn validate_link(
        &self,
        ctx: &RequestContext,
        request: &ValidateLink,
    ) -> Result<TraceLink>;
    /// TAPI-03.
    async fn accept_link(&self, ctx: &RequestContext, request: &AcceptLink) -> Result<TraceLink>;
    /// TAPI-04.
    async fn revoke_link(&self, ctx: &RequestContext, request: &RevokeLink) -> Result<TraceLink>;
    /// TAPI-05.
    async fn get_link(&self, ctx: &RequestContext, request: &GetLink) -> Result<TraceLink>;
    /// TAPI-06.
    async fn list_links(
        &self,
        ctx: &RequestContext,
        request: &ListLinks,
    ) -> Result<Page<TraceLink>>;
    /// TAPI-07.
    async fn query_coverage(
        &self,
        ctx: &RequestContext,
        request: &CoverageQuery,
    ) -> Result<CoverageReport>;
    /// TAPI-08.
    async fn analyze_change_impact(
        &self,
        ctx: &RequestContext,
        request: &TraceImpactQuery,
    ) -> Result<TraceImpact>;
    /// TAPI-09.
    async fn find_design_gaps(&self, ctx: &RequestContext, request: &GapQuery)
        -> Result<GapReport>;
    /// TAPI-10.
    async fn compare_revisions(
        &self,
        ctx: &RequestContext,
        request: &TraceRevisionDiff,
    ) -> Result<TraceRevisionDiffResult>;
    /// TAPI-11.
    async fn explain_with_evidence(
        &self,
        ctx: &RequestContext,
        request: &ExplainEvidence,
    ) -> Result<EvidenceReport>;
    /// TAPI-12.
    async fn revalidate_stale(
        &self,
        ctx: &RequestContext,
        request: &RevalidateStale,
    ) -> Result<JobHandle>;
    /// TAPI-13.
    async fn get_revalidation_job(
        &self,
        ctx: &RequestContext,
        request: &GetTraceJob,
    ) -> Result<JobView>;
}

impl TraceabilityPort for TraceabilityService {
    async fn propose_link(&self, ctx: &RequestContext, request: &ProposeLink) -> Result<TraceLink> {
        TraceabilityService::propose_link(self, ctx, request)
    }
    async fn validate_link(
        &self,
        ctx: &RequestContext,
        request: &ValidateLink,
    ) -> Result<TraceLink> {
        TraceabilityService::validate_link(self, ctx, request)
    }
    async fn accept_link(&self, ctx: &RequestContext, request: &AcceptLink) -> Result<TraceLink> {
        TraceabilityService::accept_link(self, ctx, request)
    }
    async fn revoke_link(&self, ctx: &RequestContext, request: &RevokeLink) -> Result<TraceLink> {
        TraceabilityService::revoke_link(self, ctx, request)
    }
    async fn get_link(&self, ctx: &RequestContext, request: &GetLink) -> Result<TraceLink> {
        TraceabilityService::get_link(self, ctx, request)
    }
    async fn list_links(
        &self,
        ctx: &RequestContext,
        request: &ListLinks,
    ) -> Result<Page<TraceLink>> {
        TraceabilityService::list_links(self, ctx, request)
    }
    async fn query_coverage(
        &self,
        ctx: &RequestContext,
        request: &CoverageQuery,
    ) -> Result<CoverageReport> {
        TraceabilityService::query_coverage(self, ctx, request)
    }
    async fn analyze_change_impact(
        &self,
        ctx: &RequestContext,
        request: &TraceImpactQuery,
    ) -> Result<TraceImpact> {
        TraceabilityService::analyze_change_impact(self, ctx, request)
    }
    async fn find_design_gaps(
        &self,
        ctx: &RequestContext,
        request: &GapQuery,
    ) -> Result<GapReport> {
        TraceabilityService::find_design_gaps(self, ctx, request)
    }
    async fn compare_revisions(
        &self,
        ctx: &RequestContext,
        request: &TraceRevisionDiff,
    ) -> Result<TraceRevisionDiffResult> {
        TraceabilityService::compare_revisions(self, ctx, request)
    }
    async fn explain_with_evidence(
        &self,
        ctx: &RequestContext,
        request: &ExplainEvidence,
    ) -> Result<EvidenceReport> {
        TraceabilityService::explain_with_evidence(self, ctx, request)
    }
    async fn revalidate_stale(
        &self,
        ctx: &RequestContext,
        request: &RevalidateStale,
    ) -> Result<JobHandle> {
        TraceabilityService::revalidate_stale(self, ctx, request)
    }
    async fn get_revalidation_job(
        &self,
        ctx: &RequestContext,
        request: &GetTraceJob,
    ) -> Result<JobView> {
        TraceabilityService::get_revalidation_job(self, ctx, request)
    }
}

/// Whether a report's conclusion is decisive (§35.1).
pub fn is_decisive(conclusion: Conclusion) -> bool {
    matches!(conclusion, Conclusion::Supported | Conclusion::Contradicted)
}

/// Whether a report is complete (§35.1).
pub fn is_complete(completeness: Completeness) -> bool {
    completeness == Completeness::Complete
}

/// Convenience: an evidence list from raw tuples.
pub fn evidence(entries: &[(String, String, f64)]) -> Vec<Evidence> {
    entries
        .iter()
        .map(|(id, source, confidence)| Evidence {
            evidence_id: id.clone(),
            source_ref: source.clone(),
            confidence: *confidence,
        })
        .collect()
}

/// Convenience: an empty page request.
pub fn default_page() -> PageRequest {
    PageRequest::default()
}

/// Convenience: the link kind used for implementation coverage.
pub fn implements() -> TraceKind {
    TraceKind::Implements
}

/// Convenience: the wire token of a state.
pub fn state_token(state: TraceState) -> &'static str {
    state.as_str()
}

/// Convenience: whether an applicability value counts as covered (§40.3).
pub fn counts_as_covered(applicability: CurrentApplicability) -> bool {
    applicability == CurrentApplicability::Applicable
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helper_predicates_match_the_spec() {
        assert!(is_decisive(Conclusion::Supported));
        assert!(is_decisive(Conclusion::Contradicted));
        assert!(!is_decisive(Conclusion::Insufficient));
        assert!(is_complete(Completeness::Complete));
        assert!(!is_complete(Completeness::Partial));
        assert_eq!(implements(), TraceKind::Implements);
        assert_eq!(state_token(TraceState::Stale), "stale");
        assert!(counts_as_covered(CurrentApplicability::Applicable));
        assert!(!counts_as_covered(
            CurrentApplicability::RequiresRevalidation
        ));
        assert_eq!(default_page().limit, 50);
        let list = evidence(&[("e1".into(), "artifact:sha256:aa".into(), 0.9)]);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].evidence_id, "e1");
    }

    #[test]
    fn fixed_clock_is_deterministic_and_advances() {
        let clock = FixedClock::new(0);
        assert_eq!(clock.now(), "1970-01-01T00:00:00Z");
        clock.advance(3_600);
        assert_eq!(clock.now(), "1970-01-01T01:00:00Z");
    }

    /// The validated link's etag carries the service-sequence revision: the
    /// old `previous.etag.len()` derivation read the fixed-width hash length,
    /// pinning every validation at revision 19 (the 2026-12 audit finding).
    #[test]
    fn validate_link_revision_follows_the_sequence() {
        use ukma_contracts::Consistency;
        let service = TraceabilityService::new();
        let ctx = RequestContext {
            request_id: "req".into(),
            trace_id: "trace".into(),
            scope: ScopeRef {
                tenant_id: "t".into(),
                project_id: "p".into(),
                repo_id: None,
                workspace_id: None,
                agent_id: None,
                session_id: None,
            },
            principal_id: "principal".into(),
            scopes: vec![
                SCOPE_READ.to_string(),
                SCOPE_WRITE.to_string(),
                SCOPE_VERIFY.to_string(),
                SCOPE_APPROVE.to_string(),
                SCOPE_ADMIN.to_string(),
            ],
            deadline_at: None,
            consistency: Consistency::ReadYourWrites,
            required_generation: None,
            snapshot_id: None,
            idempotency_key: None,
            expected_etag: None,
            delegation_token: None,
        };
        service
            .register_endpoint(
                &ctx,
                &Ref::new("src", "code", "r1"),
                EndpointKind::Code,
                true,
                true,
                IndexFreshness::Current,
            )
            .expect("register source");
        service
            .register_endpoint(
                &ctx,
                &Ref::new("tgt", "requirement", "r1"),
                EndpointKind::Requirement,
                true,
                true,
                IndexFreshness::Current,
            )
            .expect("register target");
        let link = service
            .propose_link(
                &ctx,
                &ProposeLink {
                    link: TraceLinkInput {
                        source: Ref::new("src", "code", "r1"),
                        target: Ref::new("tgt", "requirement", "r1"),
                        kind: TraceKind::Implements,
                        evidence: vec![Evidence {
                            evidence_id: "e1".into(),
                            source_ref: "artifact:sha256:e1".into(),
                            confidence: 0.9,
                        }],
                        rationale: None,
                    },
                },
            )
            .expect("propose");
        let validated = service
            .validate_link(
                &ctx,
                &ValidateLink {
                    link: link.reference.clone(),
                    evidence_ids: vec!["e1".into()],
                    expected_etag: link.etag.clone(),
                },
            )
            .expect("validate");
        // propose consumed sequence 1; validate consumed sequence 2, so the
        // revision is 3 — the etag-length bug would have pinned 19.
        assert_eq!(validated.etag, link_etag(&link.reference.id, 3));
        assert_ne!(validated.etag, link_etag(&link.reference.id, 19));
    }
}
