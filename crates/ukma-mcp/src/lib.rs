//! UKMA gateway: registry-driven MCP tool + REST dispatch for all 337
//! registered operations (282 domain + 55 system).
//!
//! Normative source: `docs/UKMA_v0.2.0_Full_Spec.md` §31.
//!
//! Properties this crate enforces:
//! - the operation registry is the only source of tools, routes and error sets;
//!   the manifest is projected from it and drift is reported, never hand-written;
//! - the gateway authenticates and injects the trusted scope — client-declared
//!   scopes are expectations only (§31.4);
//! - deny-by-default authorization, and an invisible object is reported as
//!   `NOT_FOUND` so existence never leaks across tenants (§40.7);
//! - a handler can never emit a code its operation did not declare: undeclared
//!   codes are normalised to `INTERNAL` with a warning.

pub mod alias;
pub mod bot_channels;
pub mod context;
pub mod defaults;
pub mod error;
pub mod error_shape;
pub mod gateway;
pub mod handlers;
pub mod index;
pub mod instant;
pub mod lsp;
pub mod manifest;
pub mod namespace;
pub mod oauth;
pub mod parse_cache;
pub mod pending;
pub mod reader_model;
pub mod rest;
pub mod sdk;
pub mod spans;
pub mod stdio;
pub mod studio_pages;

#[cfg(feature = "osv")]
pub use code_intelligence::pro::OsVulnerabilitySource;
pub use code_intelligence::pro::{
    DependencyRef, OfflineVulnerabilitySource, OsVulnerability, VulnerabilitySource,
};
pub use code_intelligence::search::SearchPolicy;
use code_intelligence::service::SourceSnapshotPort;
pub use context::{visibility, visibility_error, OpContext, Visibility};
pub use defaults::{default_directory, default_storage_status};
pub use embedding_engine::{
    effective_mode, model_gate_passes, skip_memory_check, standard_registry, BackendMode,
    EmbeddingModel, EmbeddingPort, MemoryProbe, OnnxEmbedder, SystemMemoryProbe, RAM_GATE_BYTES,
};
#[cfg(feature = "onnx")]
pub use embedding_engine::{
    resolve_onnx_model_dir, resolve_onnx_models_root, resolve_static_model_dir, HfTokenizer,
    Model2VecEmbedder, Pooling, RealOnnxEmbedder, RealOnnxReranker,
};
pub use error::{DomainFailure, GatewayError};
pub use gateway::{Gateway, GatewayOutcome, Handler};
pub use handlers::{
    build, default_gateway, hooks::IngestSourceStore, kanban::KanbanStore,
    mcp_tool::McpToolRegistry, skill::SkillStore, system::SystemOpsState, JobIndex, JobRecord,
    Services,
};
pub use index::{
    glob_match, index_directory, index_multi, is_skipped_dir, is_skipped_file, resolve_cwd_alias,
    revision_of, tree_signature, CwdIndex, IndexOptions, IndexedSources,
};
pub use lsp::{run_lsp, LspSession};
pub use manifest::{drift, manifest_json, tool_by_name, tools, Tool, ToolProfile};
pub use oauth::OAuthBroker;
pub use parse_cache::{CachingParser, PARSE_CACHE_VERSION};
pub use pending::{banner, PendingFile, PendingProbe, SnapshotProbe, SnapshotStat};
pub use rest::{resolve, Route};
pub use sdk::{ApiError, Client, ClientError, InProcess, Transport};
pub use stdio::{
    run_stdio, run_stdio_profile, run_stdio_profile_with_probe, run_stdio_with, DaemonCall,
    SessionOptions, StdioSession,
};

/// The single-surface HTTP port for a workspace.
///
/// Both the `ukma --mcp` process (which spawns the embedded HTTP thread) and
/// the IDE clients derive the same port from the workspace root, so the
/// client needs no separate port configuration or a second process. The
/// derivation is a 32-bit FNV-1a of the raw path bytes, mapped onto
/// `20000..=29999` (above the well-known/ephemeral-adjacent range). It is
/// pure and stable across restarts; two distinct roots collide only when
/// their hashes mod 10000 match (≈1/10000), and a busy port simply leaves the
/// HTTP surface off for that run (the stdio MCP surface is unaffected).
///
/// **Mirror in the clients** (VS Code / JetBrains) must byte-for-byte
/// reproduce this: FNV-1a over the UTF-8 bytes of the same path string, with
/// `offset=2166136261`, `prime=16777619`, `port = 20000 + (hash % 10000)`.
pub fn port_for_workspace(path: &str) -> u16 {
    const FNV_OFFSET: u32 = 2166136261;
    const FNV_PRIME: u32 = 16777619;
    let mut hash = FNV_OFFSET;
    for byte in path.as_bytes() {
        hash ^= u32::from(*byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    // `hash % 10_000` is always < 10_000, so the sum stays in 20_000..=29_999
    // and always fits a `u16`.
    20_000u16 + (hash % 10_000) as u16
}

/// Build a gateway whose code domain is bound to an indexed working
/// directory (CodeGraph-style `auto-index cwd`). Returns the gateway and the
/// revision id of the scan.
pub fn gateway_with_indexed_cwd(root: &std::path::Path) -> Result<(Gateway, CwdIndex), String> {
    gateway_with_indexed(&[root], &IndexOptions::default())
}

/// Build a gateway whose code domain is bound to one or more indexed
/// directory trees (CodeGraph-style `auto-index`), honouring the scan options
/// (`--exclude`, `--max-files`, `--profile`). Returns the gateway and the
/// revision id of the scan.
pub fn gateway_with_indexed(
    roots: &[&std::path::Path],
    options: &IndexOptions,
) -> Result<(Gateway, CwdIndex), String> {
    gateway_with_indexed_policy(
        roots,
        options,
        code_intelligence::search::SearchPolicy::default(),
    )
}

/// Like [`gateway_with_indexed`], but the code domain is built with an
/// explicit search / embedding policy (CodeGraph `--split-identifiers`,
/// `--full-body-embedding`, `--graph-only`).
pub fn gateway_with_indexed_policy(
    roots: &[&std::path::Path],
    options: &IndexOptions,
    policy: code_intelligence::search::SearchPolicy,
) -> Result<(Gateway, CwdIndex), String> {
    let (gateway, index, _services) =
        gateway_with_indexed_policy_with_services(roots, options, policy)?;
    Ok((gateway, index))
}

/// Like [`gateway_with_indexed_policy`], but also returns the wired
/// [`Services`]. Hosts that build surfaces directly on the domain services
/// (ukma-server mounts the WebDAV surface on `services.memory`) need the
/// handle: the gateway alone hides them behind handler closures.
pub fn gateway_with_indexed_policy_with_services(
    roots: &[&std::path::Path],
    options: &IndexOptions,
    policy: code_intelligence::search::SearchPolicy,
) -> Result<(Gateway, CwdIndex, Services), String> {
    let (index, services) = compose_indexed_policy(roots, options, policy, None, None)?;
    // Local-trusted profile: the CLI/MCP stdio/LSP channel already
    // authenticated the caller, so the envelope's scopes are granted.
    let gateway = crate::gateway::local_trusted(build(&services)?);
    Ok((gateway, index, services))
}

/// Indexes the roots and composes the code-domain wiring over the caller's
/// durable posture **without building** — the host decides which surface the
/// returned [`Services`] feeds (`ukma_mcp::build`, a WebDAV mount, a hot-swap
/// handle). Use it when the gateway must serve state the indexed constructor
/// cannot know about: the shared event outbox and the live-document
/// persistence (ukma-server binds both at boot so `--index-cwd` serves the
/// same durable domains as the non-indexed path).
///
/// The add-ons are attached **after** the document service is fully rebuilt,
/// so the attachments land on the service the gateway will serve (the
/// rebuild-order rule of [`Services::with_event_outbox`]). `None` for either
/// add-on keeps the honest in-memory posture: mutations succeed, events are
/// not recorded, documents stay process-scoped.
pub fn compose_indexed_policy(
    roots: &[&std::path::Path],
    options: &IndexOptions,
    policy: code_intelligence::search::SearchPolicy,
    outbox: Option<(
        std::sync::Arc<dyn storage_ports::OutboxPort>,
        ukma_contracts::ScopeRef,
    )>,
    document_persistence: Option<
        std::sync::Arc<dyn document_intelligence::service::DocumentPersistencePort>,
    >,
) -> Result<(CwdIndex, Services), String> {
    let mut indexed = index::index_multi(roots, options)
        .map_err(|error| format!("indexing {roots:?}: {error}"))?;
    // The `@cwd` alias stands for the scanned revision on every transport
    // (HTTP, CLI, MCP), not only in the CLI argument layer.
    indexed.sources = indexed
        .sources
        .with_alias("@cwd", &indexed.index.commit_sha);
    let sources = std::sync::Arc::new(indexed.sources);
    let revision = indexed.index.commit_sha.clone();
    let mut services = Services::with_code_sources_policy(sources.clone(), policy)
        .with_file_documents()
        .with_db_drivers_from_env()
        .with_db_connections_from_config()
        .with_pro_from(sources, &revision, None)
        .with_llm_from_env();
    #[cfg(feature = "init-docs")]
    {
        services = services
            .with_init_documents(roots.first().copied().unwrap_or(std::path::Path::new(".")));
    }
    if let Some((port, scope)) = outbox {
        services = services.with_event_outbox(port, scope);
    }
    if let Some(port) = document_persistence {
        services = services.with_document_persistence(port);
    }
    Ok((indexed.index, services))
}

/// Like [`gateway_with_indexed`], but the code domain is bound to a
/// [`SwappableSources`] set, so the returned handle can hot-swap a re-index
/// into the live gateway (`--watch` / platform auto-follow).
///
/// Wiring is deliberately **code-domain-only** (plus the Pro corpus the
/// swap refreshes): the document/database/LLM domains carry their own
/// state and none of it can be re-seeded from a swapped code snapshot, so
/// wiring them here would serve state the swap does not refresh. The
/// init-documents import is the one exception (it reads the CLI cache, not
/// the tree) and is wired under `init-docs`; a deployment that wants the
/// other domains composes them after the build and accepts that their
/// state is boot-time state.
pub fn gateway_with_indexed_hot(
    roots: &[&std::path::Path],
    options: &IndexOptions,
) -> Result<(Gateway, SwappableIndexHandle), String> {
    let (gateway, handle, _services) = gateway_with_indexed_hot_with_services(roots, options)?;
    Ok((gateway, handle))
}

/// Like [`gateway_with_indexed_hot`], but also returns the wired
/// [`Services`] (see [`gateway_with_indexed_policy_with_services`]).
pub fn gateway_with_indexed_hot_with_services(
    roots: &[&std::path::Path],
    options: &IndexOptions,
) -> Result<(Gateway, SwappableIndexHandle, Services), String> {
    let (handle, services) = compose_indexed_hot(roots, options, None, None)?;
    // Local-trusted profile: the CLI/MCP stdio/LSP channel already
    // authenticated the caller, so the envelope's scopes are granted.
    let gateway = crate::gateway::local_trusted(build(&services)?);
    Ok((gateway, handle, services))
}

/// Like [`compose_indexed_policy`], but the code domain is bound to a
/// [`SwappableSources`] set so the returned handle can hot-swap a re-index
/// into the live gateway (`--watch` / platform auto-follow).
///
/// The swap wiring stays deliberately **code-domain-only** (plus the Pro
/// corpus the swap refreshes and the `init-docs` import that reads the CLI
/// cache): the durable add-ons attached here are boot-time state the swap
/// does not refresh, exactly as documented on
/// [`gateway_with_indexed_hot_with_services`].
pub fn compose_indexed_hot(
    roots: &[&std::path::Path],
    options: &IndexOptions,
    outbox: Option<(
        std::sync::Arc<dyn storage_ports::OutboxPort>,
        ukma_contracts::ScopeRef,
    )>,
    document_persistence: Option<
        std::sync::Arc<dyn document_intelligence::service::DocumentPersistencePort>,
    >,
) -> Result<(SwappableIndexHandle, Services), String> {
    let mut indexed = index::index_multi(roots, options)
        .map_err(|error| format!("indexing {roots:?}: {error}"))?;
    indexed.sources = indexed
        .sources
        .with_alias("@cwd", &indexed.index.commit_sha);
    let revision = indexed.index.commit_sha.clone();
    let swappable = std::sync::Arc::new(code_intelligence::service::SwappableSources::new(
        indexed.sources,
    ));
    // The pro corpus is seeded from the snapshot the handle already holds —
    // no second read of the tree, and the corpus can never diverge from the
    // indexed snapshot it was built from.
    let files = swappable.files_for(&revision).unwrap_or_default();
    let pro = std::sync::Arc::new(code_intelligence::pro::ProService::new());
    pro.index(&revision, files, Vec::new())
        .expect("pro corpus indexing cannot fail for an empty symbol set");
    // The hot gateway wires the code domain only — the same domain the
    // `--watch` loop swaps. No document, database, LLM or init-documents
    // wiring: those domains carry their own state and none of them can be
    // re-seeded from a swapped code snapshot, so a hot path that wired them
    // would serve state the swap does not refresh (a file-document source,
    // for one, would keep answering from bytes the swap replaced). A
    // deployment that wants those domains on the same process composes them
    // with `with_file_documents` / `with_db_drivers_from_env` /
    // `with_init_documents` after the gateway is built, and accepts that
    // their state is boot-time state.
    let mut services = Services::with_code_sources_policy(
        std::sync::Arc::clone(&swappable) as _,
        code_intelligence::search::SearchPolicy::default(),
    )
    .with_pro(std::sync::Arc::clone(&pro));
    #[cfg(feature = "init-docs")]
    {
        services = services
            .with_init_documents(roots.first().copied().unwrap_or(std::path::Path::new(".")));
    }
    if let Some((port, scope)) = outbox {
        services = services.with_event_outbox(port, scope);
    }
    if let Some(port) = document_persistence {
        services = services.with_document_persistence(port);
    }
    Ok((
        SwappableIndexHandle {
            sources: swappable,
            pro,
            roots: roots.iter().map(|root| (*root).to_path_buf()).collect(),
            options: options.clone(),
        },
        services,
    ))
}

/// Like [`gateway_with_indexed_policy`], but the code domain is also bound to
/// an embedding port + selected profile and the effective mode after the RAM
/// gate (CodeGraph `--embedding-model` + `CODEGRAPH_SKIP_MEMORY_CHECK` parity).
/// `vuln` is the optional OSV online source (`--online`); `None` is offline.
pub fn gateway_with_indexed_embedding(
    roots: &[&std::path::Path],
    options: &IndexOptions,
    policy: code_intelligence::search::SearchPolicy,
    embedder: Option<(std::sync::Arc<dyn EmbeddingPort>, String)>,
    backend_mode: BackendMode,
    vuln: Option<std::sync::Arc<dyn code_intelligence::pro::VulnerabilitySource>>,
) -> Result<(Gateway, CwdIndex), String> {
    let mut indexed = index::index_multi(roots, options)
        .map_err(|error| format!("indexing {roots:?}: {error}"))?;
    indexed.sources = indexed
        .sources
        .with_alias("@cwd", &indexed.index.commit_sha);
    let sources = std::sync::Arc::new(indexed.sources);
    let revision = indexed.index.commit_sha.clone();
    let services =
        Services::with_embedding_backend(sources.clone(), policy, embedder, backend_mode)
            .with_file_documents()
            .with_pro_from(sources, &revision, vuln)
            .with_llm_from_env();
    // Local-trusted profile: the CLI/MCP stdio/LSP channel already
    // authenticated the caller, so the envelope's scopes are granted.
    let gateway = crate::gateway::local_trusted(build(&services)?);
    Ok((gateway, indexed.index))
}

/// Watch the trees by polling mtimes and re-indexing on change (CodeGraph-style
/// `--watch`). Blocks until the process is interrupted; diagnostics go to
/// stderr. Honest boundary: this re-indexes a *fresh* snapshot each time and
/// logs the new revision — it does not hot-swap a live gateway or MCP session.
/// For the hot variant use [`watch_loop_hot`] with a
/// [`SwappableIndexHandle`].
pub fn watch_loop(roots: &[&std::path::Path], options: &IndexOptions) {
    let initial = match index::tree_signature(roots) {
        Ok(signature) => signature,
        Err(error) => {
            eprintln!("ukma: watch: cannot read the tree: {error}");
            return;
        }
    };
    eprintln!(
        "ukma: watching {} root(s); re-indexing on change (Ctrl+C to stop)",
        roots.len()
    );
    let mut last = initial;
    loop {
        std::thread::sleep(std::time::Duration::from_secs(2));
        let current = match index::tree_signature(roots) {
            Ok(signature) => signature,
            Err(_) => continue,
        };
        if current == last {
            continue;
        }
        last = current;
        match index::index_multi(roots, options) {
            Ok(indexed) => eprintln!(
                "ukma: re-indexed {} files at revision {}",
                indexed.index.files, indexed.index.commit_sha
            ),
            Err(error) => eprintln!("ukma: re-index failed: {error}"),
        }
    }
}

/// Run the hot watch loop (poll mtimes, hot-swap the re-index) on a spawned
/// background thread and return its join handle. This is the single entry a
/// platform surface uses to "follow the workspace automatically": the handle
/// keeps the thread alive for the process lifetime, and the gateway keeps
/// serving while the tree changes underneath it.
///
/// The baseline signature is captured **synchronously, before the thread
/// starts**: a caller that mutates the tree immediately after spawning must
/// not race the thread's own capture — a baseline that already contains the
/// change would never see a diff and would never swap.
///
/// Diagnostics go to stderr (the same convention as [`watch_loop`]); a failed
/// re-index is logged and the previous snapshot stays live — a transient
/// filesystem error never leaves the gateway without an index.
pub fn spawn_watch_loop(
    handle: std::sync::Arc<SwappableIndexHandle>,
) -> std::thread::JoinHandle<()> {
    spawn_watch_loop_with_interval(handle, std::time::Duration::from_secs(2))
}

/// Like [`spawn_watch_loop`], but the loop re-checks the tree every
/// `interval` instead of the 2 s default. A platform surface watching a tree
/// with many files (an IDE workspace) can raise the interval to keep the poll
/// cheap.
pub fn spawn_watch_loop_with_interval(
    handle: std::sync::Arc<SwappableIndexHandle>,
    interval: std::time::Duration,
) -> std::thread::JoinHandle<()> {
    let roots: Vec<std::path::PathBuf> = handle.roots.clone();
    // The baseline is taken here, synchronously: the caller has just built
    // (or is about to mutate) the tree, and the diff the loop detects must be
    // relative to *this* moment, not to whenever the thread happens to start.
    let borrowed: Vec<&std::path::Path> = roots.iter().map(std::path::Path::new).collect();
    let baseline = index::tree_signature(&borrowed).ok();
    std::thread::spawn(move || {
        let roots: Vec<&std::path::Path> = roots.iter().map(std::path::Path::new).collect();
        let mut last = match baseline {
            Some(signature) => signature,
            None => match index::tree_signature(&roots) {
                Ok(signature) => signature,
                Err(error) => {
                    eprintln!("ukma: watch: cannot read the tree: {error}");
                    return;
                }
            },
        };
        eprintln!(
            "ukma: watching {} root(s) every {:?}; hot-swapping on change",
            roots.len(),
            interval
        );
        loop {
            std::thread::sleep(interval);
            let current = match index::tree_signature(&roots) {
                Ok(signature) => signature,
                Err(_) => continue,
            };
            if current == last {
                continue;
            }
            last = current;
            match handle.replace() {
                Ok(index) => eprintln!(
                    "ukma: hot-swapped {} files at revision {}",
                    index.files, index.commit_sha
                ),
                Err(error) => eprintln!("ukma: hot-swap re-index failed: {error}"),
            }
        }
    })
}

/// A handle for hot-swapping an indexed gateway (CodeGraph `--watch`
/// hot-apply). `replace` re-indexes the trees and atomically swaps the new
/// snapshot into both the code domain (read on every call) and the Pro corpus.
pub struct SwappableIndexHandle {
    sources: std::sync::Arc<code_intelligence::service::SwappableSources>,
    pro: std::sync::Arc<code_intelligence::pro::ProService>,
    roots: Vec<std::path::PathBuf>,
    options: IndexOptions,
}

impl SwappableIndexHandle {
    /// Read the current (possibly hot-swapped) snapshot for a revision.
    pub fn snapshot(
        &self,
        revision: &code_intelligence::domain::RepoRevision,
    ) -> code_intelligence::CodeResult<code_intelligence::domain::SourceSnapshot> {
        self.sources.snapshot(revision)
    }

    /// Re-index the trees and atomically swap the result into the live
    /// gateway. Returns the new revision id.
    pub fn replace(&self) -> Result<CwdIndex, String> {
        let roots_refs: Vec<&std::path::Path> =
            self.roots.iter().map(std::path::Path::new).collect();
        let indexed = index::index_multi(&roots_refs, &self.options)
            .map_err(|error| format!("re-index: {error}"))?;
        let files = indexed
            .sources
            .files_for(&indexed.index.commit_sha)
            .unwrap_or_default();
        let new_sources = indexed
            .sources
            .with_alias("@cwd", &indexed.index.commit_sha);
        // 1) Swap the code-domain snapshot (visible on the next call).
        self.sources.replace(new_sources);
        // 2) Re-index the Pro corpus from the new files.
        self.pro
            .index(&indexed.index.commit_sha, files, Vec::new())
            .expect("pro corpus indexing cannot fail for an empty symbol set");
        Ok(indexed.index)
    }
}

/// Everything needed to bind a live (`--watch`) session to an already
/// materialized snapshot.
pub struct HotSnapshot {
    /// The revision the files add up to.
    pub revision: String,
    /// The snapshot's files.
    pub files: Vec<code_intelligence::domain::SourceFile>,
    /// The roots the watch loop re-scans.
    pub roots: Vec<std::path::PathBuf>,
    /// The scan options for those re-scans.
    pub options: IndexOptions,
    /// The search policy.
    pub policy: code_intelligence::search::SearchPolicy,
    /// The embedding backend.
    pub embedder: Option<(std::sync::Arc<dyn EmbeddingPort>, String)>,
    /// The backend mode after the RAM gate.
    pub backend_mode: BackendMode,
    /// The optional vulnerability source (`--online`).
    pub vuln: Option<std::sync::Arc<dyn code_intelligence::pro::VulnerabilitySource>>,
    /// The parser in front of the code domain (the parse cache, when wired).
    pub parser: Option<std::sync::Arc<dyn code_intelligence::ParserPort>>,
}

/// Like [`gateway_with_indexed_embedding_hot`], but starting from a snapshot
/// that is already materialized (the persisted cache), so a `--watch` session
/// does not scan the tree it already has on disk.
pub fn gateway_hot(snapshot: HotSnapshot) -> Result<(Gateway, SwappableIndexHandle), String> {
    let HotSnapshot {
        revision,
        files,
        roots,
        options,
        policy,
        embedder,
        backend_mode,
        vuln,
        parser,
    } = snapshot;
    let revision = revision.as_str();
    let initial_sources = code_intelligence::service::InMemorySources::new()
        .with_dirty_commit(revision, files)
        .with_alias("@cwd", revision);
    let files_for_pro = initial_sources.files_for(revision).unwrap_or_default();
    let swappable = std::sync::Arc::new(code_intelligence::service::SwappableSources::new(
        initial_sources,
    ));
    let mut pro = code_intelligence::pro::ProService::new();
    if let Some(source) = vuln {
        pro = pro.with_vulnerability_source(source);
    }
    let pro = std::sync::Arc::new(pro);
    pro.index(revision, files_for_pro, Vec::new())
        .expect("pro corpus indexing cannot fail for an empty symbol set");
    let services = Services::with_embedding_backend_and_parser(
        swappable.clone(),
        policy,
        embedder,
        backend_mode,
        parser,
    )
    .with_pro(std::sync::Arc::clone(&pro))
    .with_llm_from_env();
    // Local-trusted profile: the CLI/MCP stdio/LSP channel already
    // authenticated the caller, so the envelope's scopes are granted.
    let gateway = crate::gateway::local_trusted(build(&services)?);
    let handle = SwappableIndexHandle {
        sources: swappable,
        pro,
        roots,
        options,
    };
    Ok((gateway, handle))
}

/// Like [`gateway_with_indexed_embedding`], but the code domain is bound to a
/// [`code_intelligence::service::SwappableSources`] so `--watch` can hot-swap
/// the index into the live gateway. Returns the gateway plus a handle that
/// atomically re-indexes and swaps.
pub fn gateway_with_indexed_embedding_hot(
    roots: &[&std::path::Path],
    options: &IndexOptions,
    policy: code_intelligence::search::SearchPolicy,
    embedder: Option<(std::sync::Arc<dyn EmbeddingPort>, String)>,
    backend_mode: BackendMode,
    vuln: Option<std::sync::Arc<dyn code_intelligence::pro::VulnerabilitySource>>,
) -> Result<(Gateway, SwappableIndexHandle), String> {
    let files = index::scan_roots(roots, options)
        .map_err(|error| format!("indexing {roots:?}: {error}"))?;
    let revision = index::revision_of(
        files
            .iter()
            .map(|file| (file.path.as_str(), file.content.as_str())),
    );
    gateway_hot(HotSnapshot {
        revision,
        files,
        roots: roots.iter().map(|root| root.to_path_buf()).collect(),
        options: options.clone(),
        policy,
        embedder,
        backend_mode,
        vuln,
        parser: None,
    })
}

/// Watch the trees by polling mtimes and, on change, hot-swap the re-indexed
/// snapshot into a live gateway (CodeGraph `--watch` hot-apply). Blocks until
/// the process is interrupted; diagnostics go to stderr.
pub fn watch_loop_hot(handle: &SwappableIndexHandle) {
    let roots: Vec<&std::path::Path> = handle.roots.iter().map(std::path::Path::new).collect();
    let initial = match index::tree_signature(&roots) {
        Ok(signature) => signature,
        Err(error) => {
            eprintln!("ukma: watch: cannot read the tree: {error}");
            return;
        }
    };
    eprintln!(
        "ukma: watching {} root(s); hot-swapping the re-index into the live session (Ctrl+C to stop)",
        roots.len()
    );
    let mut last = initial;
    loop {
        std::thread::sleep(std::time::Duration::from_secs(2));
        let current = match index::tree_signature(&roots) {
            Ok(signature) => signature,
            Err(_) => continue,
        };
        if current == last {
            continue;
        }
        last = current;
        match handle.replace() {
            Ok(index) => eprintln!(
                "ukma: hot-swapped {} files at revision {}",
                index.files, index.commit_sha
            ),
            Err(error) => eprintln!("ukma: hot-swap re-index failed: {error}"),
        }
    }
}

#[cfg(test)]
mod hot_swap_tests {
    use super::*;
    use code_intelligence::domain::{RepoRevision, SourceFile};
    use code_intelligence::service::{
        CodeAuthorizer, InMemorySources, ScopeAuthorizer, SourceSnapshotPort, SwappableSources,
        SCOPE_READ,
    };
    use std::fs;
    use std::path::PathBuf;
    use ukma_contracts::{Consistency, RequestContext, ScopeRef};

    fn temp_dir(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("ukma-hot-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create the test tree");
        path
    }

    fn ctx(scopes: Vec<&str>) -> RequestContext {
        RequestContext {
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
            scopes: scopes.into_iter().map(String::from).collect(),
            deadline_at: None,
            consistency: Consistency::ReadYourWrites,
            required_generation: None,
            snapshot_id: None,
            idempotency_key: None,
            expected_etag: None,
            delegation_token: None,
        }
    }

    fn sources_with(sha: &str, content: &str) -> InMemorySources {
        InMemorySources::new()
            .with_commit(sha, vec![SourceFile::new("main.rs", content)])
            .with_alias("@cwd", sha)
    }

    /// Positive: a re-index + hot-swap is visible to a subsequent read of the
    /// live (swappable) index.
    #[test]
    fn positive_a_hot_swap_is_visible_to_subsequent_reads() {
        let root = temp_dir("positive");
        fs::write(root.join("main.rs"), "v1\n").unwrap();
        let options = IndexOptions::default();
        let roots = [root.as_path()];
        let (_gateway, handle) = gateway_with_indexed_embedding_hot(
            &roots,
            &options,
            SearchPolicy::default(),
            None,
            BackendMode::GraphOnly,
            None,
        )
        .expect("build the hot gateway");
        let before = handle
            .snapshot(&RepoRevision::git("repo", "@cwd"))
            .expect("read the initial snapshot");
        assert_eq!(before.files[0].content, "v1\n");
        // Mutate the tree and hot-swap.
        fs::write(root.join("main.rs"), "v2\n").unwrap();
        let swapped = handle.replace().expect("re-index and swap");
        let after = handle
            .snapshot(&RepoRevision::git("repo", "@cwd"))
            .expect("read the swapped snapshot");
        assert_eq!(after.files[0].content, "v2\n", "the swap is visible");
        assert_eq!(after.commit_sha, swapped.commit_sha);
        fs::remove_dir_all(&root).unwrap();
    }

    /// Negative: after a swap replaces the snapshot set, the superseded
    /// revision is no longer resolvable.
    #[test]
    fn negative_a_superseded_revision_is_no_longer_resolvable() {
        let old = "0123456789abcdef0123456789abcdef01234567";
        let new = "abcdefabcdefabcdefabcdefabcdefabcdefabcd";
        let swappable = SwappableSources::new(sources_with(old, "v1"));
        assert!(swappable.snapshot(&RepoRevision::git("repo", old)).is_ok());
        swappable.replace(sources_with(new, "v2"));
        assert!(
            swappable.snapshot(&RepoRevision::git("repo", old)).is_err(),
            "the superseded revision is gone"
        );
    }

    /// Authorization: reading a snapshot requires `code:read`; deny by default.
    #[test]
    fn authorization_reading_requires_the_code_read_scope() {
        let authorizer = ScopeAuthorizer;
        assert!(
            authorizer.require_scope(&ctx(vec![]), SCOPE_READ).is_err(),
            "no scope -> denied"
        );
        assert!(
            authorizer
                .require_scope(&ctx(vec!["code:read"]), SCOPE_READ)
                .is_ok(),
            "with the scope -> allowed"
        );
    }

    /// Version: `resolve("@cwd")` returns the concrete (new) commit sha after a
    /// swap, so the `@cwd` alias always names the current revision.
    #[test]
    fn version_the_cwd_alias_tracks_the_swapped_revision() {
        let swappable = SwappableSources::new(sources_with("aaa", "v1"));
        assert_eq!(swappable.resolve("@cwd"), "aaa");
        swappable.replace(sources_with("bbb", "v2"));
        assert_eq!(swappable.resolve("@cwd"), "bbb");
    }

    /// Failure: reading a revision that was never registered is an error.
    #[test]
    fn failure_an_unregistered_revision_is_an_error() {
        let swappable = SwappableSources::new(InMemorySources::new());
        let unregistered = "1111111111111111111111111111111111111111";
        assert!(swappable
            .snapshot(&RepoRevision::git("repo", unregistered))
            .is_err());
    }
}

#[cfg(test)]
mod indexed_services_tests {
    use super::*;
    use memory_domain::domain::core::{Remember, RememberKind};
    use std::fs;
    use ukma_contracts::{Consistency, RequestContext, ScopeRef};

    fn temp_tree(name: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!(
            "ukma-indexed-services-{name}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create the test tree");
        fs::write(path.join("main.rs"), "fn main() {}\n").expect("write a source file");
        path
    }

    fn ctx() -> RequestContext {
        let mut ctx = RequestContext {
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
            scopes: vec!["memory:write".to_string()],
            deadline_at: None,
            consistency: Consistency::ReadYourWrites,
            required_generation: None,
            snapshot_id: None,
            idempotency_key: None,
            expected_etag: None,
            delegation_token: None,
        };
        ctx.idempotency_key = Some("idem-indexed-services".into());
        ctx
    }

    /// Positive: the `_with_services` factory returns the wired services, and
    /// the memory handle they carry is live — this is the same handle the
    /// server binary hands to `Server::with_webdav` (the WebDAV boot mount).
    #[test]
    fn positive_indexed_gateway_returns_a_live_memory_service() {
        let root = temp_tree("policy");
        let roots = [root.as_path()];
        let (_gateway, index, services) = gateway_with_indexed_policy_with_services(
            &roots,
            &IndexOptions::default(),
            SearchPolicy::default(),
        )
        .expect("build the indexed gateway");
        assert!(index.files >= 1, "the tree was indexed");
        let result = services
            .memory
            .remember(
                &ctx(),
                &Remember {
                    content: "the services handle is live".into(),
                    kind: RememberKind::Semantic,
                    confidence: None,
                    scope: None,
                },
            )
            .expect("the returned memory service accepts a write");
        assert!(!result.memory_ref.is_empty());
    }

    /// Positive: the hot factory returns the same live services alongside the
    /// swap handle.
    #[test]
    fn positive_hot_gateway_returns_a_live_memory_service() {
        let root = temp_tree("hot");
        let roots = [root.as_path()];
        let (_gateway, _handle, services) =
            gateway_with_indexed_hot_with_services(&roots, &IndexOptions::default())
                .expect("build the hot gateway");
        let result = services
            .memory
            .remember(
                &ctx(),
                &Remember {
                    content: "the hot services handle is live".into(),
                    kind: RememberKind::Semantic,
                    confidence: None,
                    scope: None,
                },
            )
            .expect("the returned memory service accepts a write");
        assert!(!result.memory_ref.is_empty());
    }

    /// Positive: the plain factory still drops the services (unchanged shape).
    #[test]
    fn positive_plain_factory_shape_is_unchanged() {
        let root = temp_tree("plain");
        let (_gateway, index) = gateway_with_indexed(&[root.as_path()], &IndexOptions::default())
            .expect("build the indexed gateway");
        assert!(index.files >= 1, "the tree was indexed");
    }

    /// A minimal document persistence port: the tests only observe the
    /// attach slot, never the stored scope.
    struct EmptyPersistence;

    impl document_intelligence::service::DocumentPersistencePort for EmptyPersistence {
        fn put_document(
            &self,
            _record: &document_intelligence::service::PersistedDocument,
        ) -> std::result::Result<(), document_intelligence::service::DocumentPersistenceError>
        {
            Ok(())
        }
        fn load_scope(
            &self,
            _tenant_id: &str,
            _project_id: &str,
        ) -> std::result::Result<
            Vec<document_intelligence::service::PersistedDocument>,
            document_intelligence::service::DocumentPersistenceError,
        > {
            Ok(Vec::new())
        }
        fn put_tombstone(
            &self,
            _tenant_id: &str,
            _project_id: &str,
            _document_id: &str,
        ) -> std::result::Result<(), document_intelligence::service::DocumentPersistenceError>
        {
            Ok(())
        }
        fn load_tombstones(
            &self,
            _tenant_id: &str,
            _project_id: &str,
        ) -> std::result::Result<
            Vec<String>,
            document_intelligence::service::DocumentPersistenceError,
        > {
            Ok(Vec::new())
        }
    }

    /// Positive: `compose_indexed_policy` applies the durable add-ons — the
    /// live document service carries the persistence port, and the
    /// traceability domain records its link events into the supplied outbox
    /// (the ukma-server `--index-cwd` boot path binds both).
    #[test]
    fn positive_compose_indexed_policy_applies_the_durable_addons() {
        use traceability_engine::domain::{
            EndpointKind, Evidence, IndexFreshness, ProposeLink, Ref, TraceKind, TraceLinkInput,
        };

        let root = temp_tree("compose-addons");
        let roots = [root.as_path()];
        let outbox = std::sync::Arc::new(storage_ports::testing::InMemoryOutbox::new());
        let scope = ctx().scope;
        let (index, services) = compose_indexed_policy(
            &roots,
            &IndexOptions::default(),
            SearchPolicy::default(),
            Some((std::sync::Arc::clone(&outbox) as _, scope.clone())),
            Some(std::sync::Arc::new(EmptyPersistence)),
        )
        .expect("compose the indexed services with the durable add-ons");
        assert!(index.files >= 1, "the tree was indexed");

        // The document service carries the persistence port: a second attach
        // is refused because the slot is taken.
        assert!(services.document.is_persistent());
        assert!(
            !services
                .document
                .attach_persistence(std::sync::Arc::new(EmptyPersistence)),
            "the persistence slot is taken by the composed port"
        );

        // The traceability domain records into the supplied outbox: one
        // link proposal emits one event under the composed scope.
        let mut ctx = ctx();
        ctx.scopes
            .push(traceability_engine::service::SCOPE_WRITE.to_string());
        ctx.scopes
            .push(traceability_engine::service::SCOPE_ADMIN.to_string());
        services
            .trace
            .register_endpoint(
                &ctx,
                &Ref::new("src", "code", "r1"),
                EndpointKind::Code,
                true,
                true,
                IndexFreshness::Current,
            )
            .expect("register the source endpoint");
        services
            .trace
            .register_endpoint(
                &ctx,
                &Ref::new("req", "requirement", "r1"),
                EndpointKind::Requirement,
                true,
                true,
                IndexFreshness::Current,
            )
            .expect("register the target endpoint");
        services
            .trace
            .propose_link(
                &ctx,
                &ProposeLink {
                    link: TraceLinkInput {
                        source: Ref::new("src", "code", "r1"),
                        target: Ref::new("req", "requirement", "r1"),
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
            .expect("propose a link");
        assert!(
            !outbox.is_empty(&scope),
            "the trace domain recorded into the composed outbox"
        );
        let _ = fs::remove_dir_all(&root);
    }

    /// Positive: the hot compose path applies the same durable add-ons over
    /// the swappable code domain (boot-time state the swap does not refresh).
    #[test]
    fn positive_compose_indexed_hot_applies_the_durable_addons() {
        let root = temp_tree("compose-hot-addons");
        let roots = [root.as_path()];
        let outbox = std::sync::Arc::new(storage_ports::testing::InMemoryOutbox::new());
        let (_handle, services) = compose_indexed_hot(
            &roots,
            &IndexOptions::default(),
            Some((std::sync::Arc::clone(&outbox) as _, ctx().scope.clone())),
            Some(std::sync::Arc::new(EmptyPersistence)),
        )
        .expect("compose the hot indexed services with the durable add-ons");
        assert!(services.document.is_persistent());
        assert!(
            !services.document.attach_outbox(std::sync::Arc::new(
                storage_ports::testing::InMemoryOutbox::new()
            )),
            "the document outbox slot is taken by the composed port"
        );
        let _ = fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod watch_tests {
    use super::*;
    use code_intelligence::service::SourceSnapshotPort;
    use std::fs;
    use std::time::Duration;

    fn temp_dir(name: &str) -> std::path::PathBuf {
        // A Windows test *thread name* can contain `:`, which is illegal in a
        // path — sanitize it.
        let safe: String = std::thread::current()
            .name()
            .unwrap_or("test")
            .chars()
            .map(|ch| {
                if ch.is_alphanumeric() || ch == '_' || ch == '-' {
                    ch
                } else {
                    '_'
                }
            })
            .collect();
        let path =
            std::env::temp_dir().join(format!("ukma-watch-{safe}-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create the test tree");
        path
    }

    /// Positive: a tree change is picked up by the watch loop and hot-swapped
    /// into the live gateway, so `@cwd` answers the new content without a
    /// restart. This is the invariant every platform auto-follow surface
    /// (server `--watch`, vscode-extension, dsh-ukma) relies on.
    #[test]
    fn positive_the_watch_loop_swaps_a_changed_tree_into_the_live_gateway() {
        let root = temp_dir("follow");
        fs::write(root.join("main.rs"), "fn alpha() {}\n").unwrap();
        let root_ref = root.as_path();
        let (_gateway, handle) = gateway_with_indexed_hot(&[root_ref], &IndexOptions::default())
            .expect("build the hot gateway");
        let before = handle
            .sources
            .snapshot(&code_intelligence::domain::RepoRevision::git(
                "repo", "@cwd",
            ))
            .expect("read @cwd");
        assert!(
            before.files[0].content.contains("alpha"),
            "the initial tree is indexed"
        );
        let handle = std::sync::Arc::new(handle);
        let watcher = std::sync::Arc::clone(&handle);
        let _loop = spawn_watch_loop(watcher);
        // Mutate the tree; the loop polls every 2 s.
        fs::write(root.join("main.rs"), "fn beta() {}\n").unwrap();
        // The poll is bounded: a watch loop that never swaps must fail the
        // test with a message, not hang the suite forever. The bound is
        // generous (60 s) because the workspace suite runs hundreds of test
        // binaries in parallel and a 2 s poll can be starved past a tight
        // budget; the loop still answers within a second on an idle machine.
        let swapped = (0..200)
            .find_map(|_| {
                std::thread::sleep(Duration::from_millis(300));
                handle
                    .sources
                    .snapshot(&code_intelligence::domain::RepoRevision::git(
                        "repo", "@cwd",
                    ))
                    .ok()
                    .filter(|snapshot| snapshot.files[0].content.contains("beta"))
            })
            .expect("the watch loop hot-swaps the changed tree within 60 s");
        assert_eq!(swapped.files[0].content, "fn beta() {}\n");
        fs::remove_dir_all(&root).unwrap();
    }

    /// Failure: a re-index that cannot complete leaves the previous snapshot
    /// live — a transient error never takes the index away.
    #[test]
    fn failure_a_failed_reindex_keeps_the_previous_snapshot() {
        let root = temp_dir("failed");
        fs::write(root.join("main.rs"), "stable\n").unwrap();
        let root_ref = root.as_path();
        let (_gateway, handle) = gateway_with_indexed_hot(&[root_ref], &IndexOptions::default())
            .expect("build the hot gateway");
        let before = handle
            .sources
            .snapshot(&code_intelligence::domain::RepoRevision::git(
                "repo", "@cwd",
            ))
            .expect("read @cwd");
        // A replace against a tree that vanished fails; the old snapshot stays.
        let root_deleted = root.with_file_name(format!(
            "{}-gone",
            root.file_name().unwrap().to_string_lossy()
        ));
        let orphan = std::sync::Arc::new(SwappableIndexHandle {
            sources: std::sync::Arc::clone(&handle.sources),
            pro: std::sync::Arc::clone(&handle.pro),
            roots: vec![root_deleted],
            options: IndexOptions::default(),
        });
        assert!(orphan.replace().is_err(), "the vanished root fails");
        let after = handle
            .sources
            .snapshot(&code_intelligence::domain::RepoRevision::git(
                "repo", "@cwd",
            ))
            .expect("the old snapshot is untouched");
        assert_eq!(after.files[0].content, before.files[0].content);
        let _ = fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod port_tests {
    use super::*;

    /// Positive: the hash leg is a faithful FNV-1a 32 (verified against the
    /// standard test vector for "a"), so a client that mirrors the same
    /// algorithm derives the identical port; the mapping stays in-range.
    #[test]
    fn positive_the_hash_matches_the_standard_fnv1a_vector() {
        // FNV-1a 32("a") = 0xe40c292c (independently verified, e.g. Python).
        assert_eq!(
            port_for_workspace("a") as u32,
            20_000 + (0xe40c292cu32 % 10_000)
        );
        // FNV-1a 32("") = the offset basis 0x811c9dc5.
        assert_eq!(
            port_for_workspace("") as u32,
            20_000 + (0x811c9dc5u32 % 10_000)
        );
    }

    /// Positive / negative: every port lands in 20000..=29999 and the
    /// derivation is deterministic for a range of realistic roots.
    #[test]
    fn positive_and_negative_range_and_determinism() {
        for path in [
            "",
            ".",
            "/",
            "e:\\memory\\UKMA",
            "/home/user/proj",
            "a",
            "ab",
            "E:\\memory\\UKMA\\crates",
        ] {
            let port = port_for_workspace(path);
            assert!(
                (20_000..=29_999).contains(&port),
                "{path} -> {port} out of range"
            );
            assert_eq!(
                port_for_workspace(path),
                port,
                "{path} is not deterministic"
            );
        }
    }
}
