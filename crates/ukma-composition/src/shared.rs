//! The process-wide shared runtime: one durable `MemoryService` (plus its
//! storage status and event outbox) per process, built from `UKMA_PROFILE`.
//
//! Split out of the root (the 2000-line architecture ceiling): the runtime is
//! one construction path for every durable service, so it lives in one place.

use std::sync::{Arc, OnceLock};

use memory_domain::service::MemoryService;
use storage_ports::OutboxPort;
use ukma_contracts::{ScopeRef, StorageStatus};

use super::{build, memory_service_on, profile_from_env, scope_of, storage_status};

struct SharedRuntime {
    memory: Arc<MemoryService>,
    status: StorageStatus,
    /// The durable outbox every domain records to (the memory service writes
    /// under it; the traceability/document domains attach it through
    /// `Services::with_event_outbox`; the worker drains it).
    outbox: Arc<dyn OutboxPort>,
    /// The profile scope the outbox events are recorded under.
    scope: ScopeRef,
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
        outbox: Arc::clone(composed.router.outbox()),
        scope: scope_of(&config),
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

/// The process-wide runtime's durable outbox and the scope its events are
/// recorded under.
pub struct SharedEventOutbox {
    /// The durable outbox every domain records to (and the worker drains).
    pub port: Arc<dyn OutboxPort>,
    /// The profile scope the events are recorded under.
    pub scope: ScopeRef,
}

/// The process-wide runtime's durable outbox and its scope, when a profile is
/// configured (`None` means the development default: nothing durable).
///
/// This is the queue the traceability and document domains record their
/// registered events to (via `ukma_mcp::Services::with_event_outbox`) — the
/// same queue the memory domain writes to and the worker's drain projects.
pub fn shared_event_outbox_from_env() -> Result<Option<SharedEventOutbox>, String> {
    Ok(shared()?.map(|runtime| SharedEventOutbox {
        port: Arc::clone(&runtime.outbox),
        scope: runtime.scope.clone(),
    }))
}
