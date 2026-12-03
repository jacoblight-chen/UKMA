//! ukma — command-line client over the public API (§13, §39.2, P8-WP4).
//!
//! The CLI is a thin projection of the registry: it lists tools and routes from
//! [`ukma_mcp::manifest`], and it dispatches through the same gateway the server
//! uses. It never re-declares an operation, a scope or an error code, and it never
//! talks to a database directly (ADR-021).
//!
//! Normative source: `docs/UKMA_v1.2.3_Full_Spec.md` §13, §39.2.

pub mod setup;

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde_json::Value;
use ukma_contracts::{Consistency, RequestContext, RequestEnvelope, ScopeRef};
use ukma_mcp::{manifest, rest, Gateway};

/// The embedding port plus selected profile, and the effective backend mode
/// (CodeGraph `--embedding-model` parity). Factored out to keep
/// `ParsedArgs::embedding_backend`'s signature clippy `type_complexity`-clean.
pub type EmbeddingBackend = (
    Option<(std::sync::Arc<dyn ukma_mcp::EmbeddingPort>, String)>,
    ukma_mcp::BackendMode,
);

/// Everything that can go wrong while running a command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliError {
    /// The command line itself was wrong.
    Usage(String),
    /// The operation is not in the registry.
    UnknownOperation(String),
    /// The JSON body could not be parsed.
    BadJson(String),
    /// The gateway answered with an error envelope.
    Api { code: String, message: String },
    /// No handler answered for the operation.
    Unhandled(String),
    /// A setup command (install, init, upgrade, ...) failed.
    Setup(String),
}

impl std::fmt::Display for CliError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CliError::Usage(detail) => write!(f, "usage: {detail}"),
            CliError::UnknownOperation(operation) => {
                write!(f, "unknown operation `{operation}`")
            }
            CliError::BadJson(detail) => write!(f, "body is not JSON: {detail}"),
            CliError::Api { code, message } => write!(f, "{code}: {message}"),
            CliError::Unhandled(operation) => write!(f, "no handler for `{operation}`"),
            CliError::Setup(detail) => write!(f, "{detail}"),
        }
    }
}

impl std::error::Error for CliError {}

/// Exit code for a failure.
pub fn exit_code(error: &CliError) -> i32 {
    match error {
        CliError::Usage(_) => 2,
        CliError::UnknownOperation(_) => 2,
        CliError::BadJson(_) => 2,
        CliError::Unhandled(_) => 3,
        CliError::Api { .. } => 1,
        CliError::Setup(_) => 4,
    }
}

/// Options that shape the request context.
#[derive(Debug, Clone)]
pub struct Options {
    /// Tenant id.
    pub tenant_id: String,
    /// Project id.
    pub project_id: String,
    /// Authenticated principal.
    pub principal_id: String,
    /// Scopes the caller expects.
    pub scopes: Vec<String>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            tenant_id: "tenant-dev".into(),
            project_id: "project-dev".into(),
            principal_id: "principal-dev".into(),
            scopes: Vec::new(),
        }
    }
}

impl Options {
    /// Request context for one call, with the operation's scopes as expectations.
    pub fn context(&self, operation: &str) -> RequestContext {
        let scopes = if self.scopes.is_empty() {
            manifest::tool_for_operation(operation)
                .map(|tool| {
                    tool.required_scopes
                        .iter()
                        .map(|scope| (*scope).to_string())
                        .collect()
                })
                .unwrap_or_default()
        } else {
            self.scopes.clone()
        };
        RequestContext {
            request_id: format!("cli-{operation}"),
            trace_id: "trace-cli".into(),
            scope: ScopeRef {
                tenant_id: self.tenant_id.clone(),
                project_id: self.project_id.clone(),
                repo_id: None,
                workspace_id: None,
                agent_id: None,
                session_id: None,
            },
            principal_id: self.principal_id.clone(),
            scopes,
            deadline_at: None,
            consistency: Consistency::Eventual,
            required_generation: None,
            snapshot_id: None,
            idempotency_key: Some(format!("cli-{operation}")),
            expected_etag: Some("\"cli-etag\"".into()),
            delegation_token: None,
        }
    }
}

/// One parsed command line.
#[derive(Debug, Clone)]
pub struct Parsed {
    /// Positional commands (health, call, ...).
    pub positional: Vec<String>,
    /// Context options.
    pub options: Options,
    /// The tool to run by name or operation id (`--run-tool`).
    pub run_tool: Option<String>,
    /// The JSON arguments for `--run-tool`.
    pub tool_args: Option<String>,
    /// Whether to serve the MCP stdio protocol instead of printing.
    pub mcp: bool,
    /// Whether to serve the LSP stdio protocol instead of printing
    /// (mutually exclusive with `--mcp`).
    pub lsp: bool,
    /// The directory to index as a `@cwd` revision (`--index-cwd`).
    pub index_cwd: Option<String>,
    /// Additional workspace roots to index and merge (`--workspace`, repeatable).
    pub workspaces: Vec<String>,
    /// Path globs to skip while indexing (`--exclude`, repeatable).
    pub excludes: Vec<String>,
    /// Cap on the number of files to index (`--max-files`).
    pub max_files: Option<usize>,
    /// The tool-surface profile (`--profile`): `all`, `core`, `graph`,
    /// `memory`, `security`. Filters the MCP tools exposed by `--mcp`.
    pub profile: Option<String>,
    /// Re-index on change by polling mtimes (`--watch`).
    pub watch: bool,
    /// `ukma worker --once`: run a single maintenance pass and exit.
    pub worker_once: bool,
    /// `ukma worker --loop`: run passes until interrupted.
    pub worker_loop: bool,
    /// Seconds between passes in `--loop` mode.
    pub worker_interval: Option<u64>,
    /// Database path for the worker's durable queue (`--db`).
    pub worker_db: Option<String>,
    /// Lease owner id (`--owner`).
    pub worker_owner: Option<String>,
    /// Job kinds to run (`--kind`, repeatable); empty means every runnable kind.
    pub worker_kinds: Vec<String>,
    /// Seconds between scheduled backups (`--backup-interval`).
    pub worker_backup_interval: Option<u64>,
    /// Backups to keep (`--backup-retention`).
    pub worker_backup_retention: Option<usize>,
    /// `ukma hook --event <kind>`: the lifecycle event to run.
    pub hook_event: Option<String>,
    /// `ukma hook install --target <runtime>`: the runtime to configure.
    pub hook_target: Option<String>,
    /// Skip the persisted snapshot cache and rescan the tree (`--no-cache`).
    pub no_cache: bool,
    /// Enable online OSV dependency lookups (`--online`). A network operation;
    /// the offline manifest is the fallback when the build has no `osv`
    /// feature or the network is unavailable.
    pub online: bool,
    /// Split camelCase identifiers (`--split-identifiers` / `--no-split-identifiers`).
    pub split_identifiers: Option<bool>,
    /// Embed the symbol body (`--full-body-embedding` / `--no-full-body-embedding`).
    pub full_body: Option<bool>,
    /// Structural-only ranking (`--graph-only`).
    pub graph_only: bool,
    /// The selectable embedding model (`--embedding-model`): `bge-small`,
    /// `jina-code-v2`, `granite-97m`, `qwen3-embedding-0.6b-int8`,
    /// `bge-m3-int8`, `static` (aliases: `static-code`, `model2vec`). When
    /// absent, the default model `qwen3-embedding-0.6b-int8` is selected
    /// (see [`ukma_mcp::EmbeddingModel::DEFAULT`]).
    pub embedding_model: Option<String>,
    /// The domain filter for `tools`.
    pub domain: Option<String>,
    /// Whether the caller asked for the usage text.
    pub help: bool,
    /// Whether the caller asked for the version.
    pub version: bool,
    /// The agents to wire (`install` / `uninstall`, repeatable).
    pub targets: Vec<String>,
    /// Compute a setup report without writing (`--dry-run`).
    pub dry_run: bool,
    /// Confirmed: destructive setup commands require it (`--yes`).
    pub yes: bool,
    /// Keep the CLI when uninstalling (`--keep-cli`).
    pub keep_cli: bool,
    /// Delete the CLI when uninstalling (`--remove-cli`).
    pub remove_cli: bool,
    /// Only check for a newer release (`--check`).
    pub check: bool,
    /// Install a local binary instead of downloading (`--from`).
    pub from: Option<String>,
    /// The release manifest path or URL (`--manifest`).
    pub manifest: Option<String>,
    /// The expected SHA-256 of `--from` (`--sha256`).
    pub sha256: Option<String>,
    /// The install directory for `upgrade` (`--install-dir`).
    pub install_dir: Option<String>,
    /// Whether to write the agent rules file (`--rules` / `--no-rules`).
    pub rules: Option<bool>,
    /// Discard the cache and rescan (`--force`).
    pub force: bool,
    /// Hash every file, not just the ones whose stat moved (`--verify`).
    pub verify: bool,
    /// The binary path written into agent configurations (`--binary`).
    pub binary: Option<String>,
    /// The home directory agent configurations are resolved against (`--home`).
    pub home: Option<String>,
    /// The project directory project-scoped configuration uses (`--cwd`).
    pub cwd: Option<String>,
}

/// Parse the command line.
pub fn parse(args: &[String]) -> Result<Parsed, CliError> {
    let mut parsed = Parsed {
        positional: Vec::new(),
        options: Options::default(),
        run_tool: None,
        tool_args: None,
        mcp: false,
        worker_once: false,
        worker_loop: false,
        worker_interval: None,
        worker_db: None,
        worker_owner: None,
        worker_kinds: Vec::new(),
        worker_backup_interval: None,
        worker_backup_retention: None,
        hook_event: None,
        hook_target: None,
        lsp: false,
        index_cwd: None,
        workspaces: Vec::new(),
        excludes: Vec::new(),
        max_files: None,
        profile: None,
        watch: false,
        no_cache: false,
        online: false,
        split_identifiers: None,
        full_body: None,
        graph_only: false,
        embedding_model: None,
        domain: None,
        help: false,
        version: false,
        targets: Vec::new(),
        dry_run: false,
        yes: false,
        keep_cli: false,
        remove_cli: false,
        check: false,
        verify: false,
        from: None,
        manifest: None,
        sha256: None,
        install_dir: None,
        rules: None,
        force: false,
        binary: None,
        home: None,
        cwd: None,
    };
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--tenant" => {
                parsed.options.tenant_id = take(args, &mut index, "--tenant")?;
            }
            "--project" => {
                parsed.options.project_id = take(args, &mut index, "--project")?;
            }
            "--principal" => {
                parsed.options.principal_id = take(args, &mut index, "--principal")?;
            }
            "--scope" => {
                parsed
                    .options
                    .scopes
                    .push(take(args, &mut index, "--scope")?);
            }
            "--run-tool" => {
                let tool = take(args, &mut index, "--run-tool")?;
                if parsed.run_tool.is_some() {
                    return Err(CliError::Usage("only one --run-tool is allowed".into()));
                }
                parsed.run_tool = Some(tool);
            }
            "--tool-args" => {
                let tool_args = take(args, &mut index, "--tool-args")?;
                if parsed.tool_args.is_some() {
                    return Err(CliError::Usage("only one --tool-args is allowed".into()));
                }
                parsed.tool_args = Some(tool_args);
            }
            "--mcp" => {
                if parsed.lsp {
                    return Err(CliError::Usage(
                        "--mcp cannot be combined with --lsp".into(),
                    ));
                }
                parsed.mcp = true;
            }
            "--lsp" => {
                if parsed.mcp {
                    return Err(CliError::Usage(
                        "--lsp cannot be combined with --mcp".into(),
                    ));
                }
                parsed.lsp = true;
            }
            "--index-cwd" => {
                let path = take(args, &mut index, "--index-cwd")?;
                if parsed.index_cwd.is_some() {
                    return Err(CliError::Usage("only one --index-cwd is allowed".into()));
                }
                parsed.index_cwd = Some(path);
            }
            "--domain" => {
                let domain = take(args, &mut index, "--domain")?;
                if parsed.domain.is_some() {
                    return Err(CliError::Usage("only one --domain is allowed".into()));
                }
                parsed.domain = Some(domain);
            }
            "--workspace" => {
                parsed
                    .workspaces
                    .push(take(args, &mut index, "--workspace")?);
            }
            "--exclude" => {
                parsed.excludes.push(take(args, &mut index, "--exclude")?);
            }
            "--max-files" => {
                let raw = take(args, &mut index, "--max-files")?;
                let max_files = raw.parse::<usize>().map_err(|_| {
                    CliError::Usage("--max-files must be a non-negative integer".into())
                })?;
                if parsed.max_files.is_some() {
                    return Err(CliError::Usage("only one --max-files is allowed".into()));
                }
                parsed.max_files = Some(max_files);
            }
            "--profile" => {
                let profile = take(args, &mut index, "--profile")?;
                if !ukma_mcp::ToolProfile::NAMES.contains(&profile.as_str()) {
                    return Err(CliError::Usage(
                        "--profile must be one of all, core, graph, memory, security".into(),
                    ));
                }
                if parsed.profile.is_some() {
                    return Err(CliError::Usage("only one --profile is allowed".into()));
                }
                parsed.profile = Some(profile);
            }
            "--watch" => {
                parsed.watch = true;
            }
            "--once" => {
                parsed.worker_once = true;
            }
            "--loop" => {
                parsed.worker_loop = true;
            }
            "--interval" => {
                let value = take(args, &mut index, "--interval")?;
                let seconds: u64 = value.parse().map_err(|_| {
                    CliError::Usage("--interval must be a whole number of seconds".into())
                })?;
                if seconds == 0 {
                    return Err(CliError::Usage("--interval must be at least 1".into()));
                }
                parsed.worker_interval = Some(seconds);
            }
            "--db" => {
                parsed.worker_db = Some(take(args, &mut index, "--db")?);
            }
            "--owner" => {
                parsed.worker_owner = Some(take(args, &mut index, "--owner")?);
            }
            "--kind" => {
                parsed.worker_kinds.push(take(args, &mut index, "--kind")?);
            }
            "--event" => {
                parsed.hook_event = Some(take(args, &mut index, "--event")?);
            }
            "--hook-target" => {
                parsed.hook_target = Some(take(args, &mut index, "--hook-target")?);
            }
            "--backup-interval" => {
                let raw = take(args, &mut index, "--backup-interval")?;
                let seconds: u64 = raw.parse().map_err(|_| {
                    CliError::Usage(format!("--backup-interval expects seconds, got `{raw}`"))
                })?;
                if seconds == 0 {
                    return Err(CliError::Usage(
                        "--backup-interval must be at least 1".into(),
                    ));
                }
                parsed.worker_backup_interval = Some(seconds);
            }
            "--backup-retention" => {
                let raw = take(args, &mut index, "--backup-retention")?;
                let count: usize = raw.parse().map_err(|_| {
                    CliError::Usage(format!("--backup-retention expects a count, got `{raw}`"))
                })?;
                if count == 0 {
                    return Err(CliError::Usage(
                        "--backup-retention must be at least 1".into(),
                    ));
                }
                parsed.worker_backup_retention = Some(count);
            }
            "--no-cache" => {
                parsed.no_cache = true;
            }
            "--verify" => {
                parsed.verify = true;
            }
            "--online" => {
                parsed.online = true;
            }
            "--split-identifiers" => {
                parsed.split_identifiers = Some(true);
            }
            "--no-split-identifiers" => {
                parsed.split_identifiers = Some(false);
            }
            "--full-body-embedding" => {
                parsed.full_body = Some(true);
            }
            "--no-full-body-embedding" => {
                parsed.full_body = Some(false);
            }
            "--graph-only" => {
                parsed.graph_only = true;
            }
            "--embedding-model" => {
                let model = take(args, &mut index, "--embedding-model")?;
                if ukma_mcp::EmbeddingModel::from_name(&model).is_none() {
                    return Err(CliError::Usage(
                        "--embedding-model must be one of bge-small, jina-code-v2, granite-97m, qwen3-embedding-0.6b-int8, bge-m3-int8, static (aliases: static-code, model2vec)"
                            .into(),
                    ));
                }
                if parsed.embedding_model.is_some() {
                    return Err(CliError::Usage(
                        "only one --embedding-model is allowed".into(),
                    ));
                }
                parsed.embedding_model = Some(model);
            }
            "--help" | "-h" => {
                parsed.help = true;
            }
            "--version" | "-V" => {
                parsed.version = true;
            }
            "--target" => parsed.targets.push(take(args, &mut index, "--target")?),
            "--dry-run" => {
                parsed.dry_run = true;
            }
            "--yes" | "-y" => {
                parsed.yes = true;
            }
            "--keep-cli" => {
                parsed.keep_cli = true;
            }
            "--remove-cli" => {
                parsed.remove_cli = true;
            }
            "--check" => {
                parsed.check = true;
            }
            "--from" => {
                let from = take(args, &mut index, "--from")?;
                if parsed.from.is_some() {
                    return Err(CliError::Usage("only one --from is allowed".into()));
                }
                parsed.from = Some(from);
            }
            "--manifest" => {
                let manifest = take(args, &mut index, "--manifest")?;
                if parsed.manifest.is_some() {
                    return Err(CliError::Usage("only one --manifest is allowed".into()));
                }
                parsed.manifest = Some(manifest);
            }
            "--sha256" => {
                let sha256 = take(args, &mut index, "--sha256")?;
                if parsed.sha256.is_some() {
                    return Err(CliError::Usage("only one --sha256 is allowed".into()));
                }
                parsed.sha256 = Some(sha256);
            }
            "--install-dir" => {
                let dir = take(args, &mut index, "--install-dir")?;
                if parsed.install_dir.is_some() {
                    return Err(CliError::Usage("only one --install-dir is allowed".into()));
                }
                parsed.install_dir = Some(dir);
            }
            "--rules" => {
                parsed.rules = Some(true);
            }
            "--no-rules" => {
                parsed.rules = Some(false);
            }
            "--force" => {
                parsed.force = true;
            }
            "--binary" => {
                let binary = take(args, &mut index, "--binary")?;
                if parsed.binary.is_some() {
                    return Err(CliError::Usage("only one --binary is allowed".into()));
                }
                parsed.binary = Some(binary);
            }
            "--home" => {
                let home = take(args, &mut index, "--home")?;
                if parsed.home.is_some() {
                    return Err(CliError::Usage("only one --home is allowed".into()));
                }
                parsed.home = Some(home);
            }
            "--cwd" => {
                let cwd = take(args, &mut index, "--cwd")?;
                if parsed.cwd.is_some() {
                    return Err(CliError::Usage("only one --cwd is allowed".into()));
                }
                parsed.cwd = Some(cwd);
            }
            other => parsed.positional.push(other.to_string()),
        }
        index += 1;
    }
    Ok(parsed)
}

impl Parsed {
    /// The scanner options implied by the index flags: the explicit
    /// `--exclude` globs (the built-in build/binary/secret exclusion set is
    /// always applied by the scanner) plus the `--max-files` cap.
    pub fn index_options(&self) -> ukma_mcp::index::IndexOptions {
        ukma_mcp::index::IndexOptions {
            excludes: self.excludes.clone(),
            max_files: self.max_files,
        }
    }

    /// The tool-surface profile implied by `--profile` (default: `all`).
    pub fn tool_profile(&self) -> ukma_mcp::ToolProfile {
        self.profile
            .as_deref()
            .and_then(ukma_mcp::ToolProfile::from_name)
            .unwrap_or_default()
    }

    /// The search / embedding policy implied by the embedding flags
    /// (defaults: split `true`, body `false`, graph-only `false`).
    pub fn search_policy(&self) -> ukma_mcp::SearchPolicy {
        let mut policy = ukma_mcp::SearchPolicy::default();
        if let Some(v) = self.split_identifiers {
            policy.split_identifiers = v;
        }
        if let Some(v) = self.full_body {
            policy.full_body = v;
        }
        policy.graph_only = self.graph_only;
        policy
    }

    /// The effective mode after the RAM gate (CodeGraph
    /// `CODEGRAPH_SKIP_MEMORY_CHECK` parity). A model that requires the ONNX
    /// runtime — including the default `qwen3-embedding-0.6b-int8` —
    /// degrades to `GraphOnly` when its gate fails; `static` never does.
    pub fn backend_mode(&self) -> ukma_mcp::BackendMode {
        let model = self.selected_model();
        if model.requires_onnx() {
            let probe = ukma_mcp::SystemMemoryProbe::new();
            let available = ukma_mcp::MemoryProbe::available_bytes(&probe);
            if !ukma_mcp::model_gate_passes(available) {
                return ukma_mcp::BackendMode::GraphOnly;
            }
        }
        ukma_mcp::BackendMode::WithModel
    }

    /// The effective selectable model: the one from `--embedding-model`, or
    /// [`ukma_mcp::EmbeddingModel::DEFAULT`] (`qwen3-embedding-0.6b-int8`)
    /// when none was specified.
    pub fn selected_model(&self) -> ukma_mcp::EmbeddingModel {
        self.embedding_model
            .as_deref()
            .and_then(ukma_mcp::EmbeddingModel::from_name)
            .unwrap_or_default()
    }

    /// The embedding port + selected profile and the effective mode
    /// (CodeGraph `--embedding-model` parity). The selected model defaults
    /// to `qwen3-embedding-0.6b-int8`; an unavailable ONNX profile degrades
    /// the semantic channel to the static fallback at query time.
    pub fn embedding_backend(&self) -> EmbeddingBackend {
        let m = self.selected_model();
        // Static model2vec channel (feature `onnx`): `static` /
        // `static-code` / `model2vec` use the provisioned lookup-table
        // directory when present (CodeGraph `CODEGRAPH_STATIC_MODEL`
        // convention, defaulting to
        // `~/.codegraph/static_models/jina-code-static-256`); a
        // missing or unreadable directory falls through to the
        // deterministic static channel below.
        #[cfg(feature = "onnx")]
        if matches!(m, ukma_mcp::EmbeddingModel::Static) {
            if let Some(dir) = ukma_mcp::resolve_static_model_dir().filter(|d| d.is_dir()) {
                if let Ok(real) =
                    ukma_mcp::Model2VecEmbedder::load(&dir, m.profile_id(), m.dimension())
                {
                    return (
                        Some((std::sync::Arc::new(real), m.profile_id().to_string())),
                        self.backend_mode(),
                    );
                }
            }
        }
        // Real ONNX Runtime (feature `onnx`): use the provisioned model
        // when `UKMA_ONNX_MODEL_PATH` is set and the model loads.
        // The model-matching tokenizer is taken from
        // `UKMA_ONNX_TOKENIZER_PATH` or `tokenizer.json` beside the
        // model file; without it the deterministic (non-semantic)
        // whitespace tokenizer is used instead.
        #[cfg(feature = "onnx")]
        if let Some(path) = std::env::var("UKMA_ONNX_MODEL_PATH")
            .ok()
            .filter(|s| !s.is_empty())
        {
            // Per-model pooling + context window (ground truth from the
            // each model's HF config / official pooling).
            let (pooling, max_len) = match m {
                ukma_mcp::EmbeddingModel::Qwen3Embedding06bInt8 => {
                    (ukma_mcp::Pooling::LastToken, 8192)
                }
                ukma_mcp::EmbeddingModel::BgeM3Int8 => (ukma_mcp::Pooling::Mean, 8192),
                ukma_mcp::EmbeddingModel::BgeSmall => (ukma_mcp::Pooling::Cls, 512),
                ukma_mcp::EmbeddingModel::JinaCodeV2 => (ukma_mcp::Pooling::Mean, 8192),
                ukma_mcp::EmbeddingModel::Granite97m => (ukma_mcp::Pooling::Cls, 32768),
                _ => (ukma_mcp::Pooling::Mean, 8192),
            };
            let tok_path = std::env::var("UKMA_ONNX_TOKENIZER_PATH")
                .ok()
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    std::path::Path::new(&path)
                        .parent()
                        .map(|p| p.join("tokenizer.json").to_string_lossy().into_owned())
                });
            let loaded = match tok_path {
                Some(tp) => match ukma_mcp::HfTokenizer::from_file(&tp) {
                    Ok(tok) => ukma_mcp::RealOnnxEmbedder::load_with_config(
                        &path,
                        m.profile_id(),
                        m.dimension(),
                        Box::new(tok),
                        pooling,
                        max_len,
                    ),
                    // Unreadable/unparseable tokenizer file: fall back
                    // to the wiring tokenizer so a provisioned model
                    // still loads.
                    Err(_) => {
                        ukma_mcp::RealOnnxEmbedder::load(&path, m.profile_id(), m.dimension())
                    }
                },
                None => ukma_mcp::RealOnnxEmbedder::load(&path, m.profile_id(), m.dimension()),
            };
            if let Ok(real) = loaded {
                return (
                    Some((std::sync::Arc::new(real), m.profile_id().to_string())),
                    self.backend_mode(),
                );
            }
        }
        // Fallback: deterministic/static embedder; the ONNX models degrade
        // to the static channel when the runtime is absent.
        let embedder: std::sync::Arc<dyn ukma_mcp::EmbeddingPort> =
            std::sync::Arc::new(ukma_mcp::OnnxEmbedder::new());
        (
            Some((embedder, m.profile_id().to_string())),
            self.backend_mode(),
        )
    }

    /// The OSV online vulnerability source when `--online` is set and the
    /// `osv` feature is enabled; `None` otherwise (offline manifest).
    #[cfg(feature = "osv")]
    pub fn vulnerability_source(
        &self,
    ) -> Option<std::sync::Arc<dyn ukma_mcp::VulnerabilitySource>> {
        if self.online {
            Some(std::sync::Arc::new(
                ukma_mcp::OsVulnerabilitySource::default(),
            ))
        } else {
            None
        }
    }

    /// Without the `osv` feature, online lookups are unavailable; always
    /// offline (the manifest is reported).
    #[cfg(not(feature = "osv"))]
    pub fn vulnerability_source(
        &self,
    ) -> Option<std::sync::Arc<dyn ukma_mcp::VulnerabilitySource>> {
        let _ = self.online;
        None
    }
}

/// Resolve a `--run-tool` name: either an MCP tool name
/// (`ukma_code_find_symbols_v1`) or a canonical operation id
/// (`code.find_symbols`).
pub fn resolve_tool(name: &str) -> Option<String> {
    if manifest::tool_by_name(name).is_some() {
        manifest::tool_by_name(name).map(|tool| tool.operation_id.to_string())
    } else {
        manifest::tool_for_operation(name).map(|tool| tool.operation_id.to_string())
    }
}

/// Usage text.
pub fn usage() -> String {
    [
        "ukma — UKMA command-line client (spec 1.2.3)",
        "",
        "  ukma health                              health payload",
        "  ukma capabilities                        system.capabilities",
        "  ukma tools [--domain <domain>]           registered MCP tools",
        "  ukma routes                              REST routes",
        "  ukma describe <operation>                one operation from the registry",
        "  ukma manifest                            tool-manifest.json",
        "  ukma call <operation> <json> [options]   dispatch one operation",
        "",
        "  ukma worker --once [--db <path>] [--kind <kind>]",
        "                                           run one maintenance pass",
        "  ukma worker --loop [--interval <secs>]   keep running passes",
        "",
        "agent hooks (session lifecycle over JSON on stdin):",
        "  ukma hook --event <kind>                 run one hook; one JSON event in,",
        "                                           one JSON outcome out (exit 0 even",
        "                                           when the hook degrades)",
        "  ukma hook install --hook-target <id>     write the hook + mcp config",
        "                                           (claude-code | copilot | codex)",
        "",
        "  ukma --run-tool <name> [--tool-args json]  run one tool and exit",
        "  ukma --mcp [--index-cwd <path>]          serve the MCP stdio protocol",
        "  ukma --lsp [--index-cwd <path>]          serve the LSP stdio protocol",
        "",
        "setup (CodeGraph `install` / `init` / `uninstall` / `upgrade` parity):",
        "  ukma init [dir]                          create .ukma/ and index the project",
        "  ukma sync [dir] [--force]                incremental refresh of .ukma/index.db",
        "  ukma sync [dir] --verify                 also hash unchanged stats (finds a",
        "                                           same-size edit with a restored mtime)",
        "  ukma status [dir] [--verify]             snapshot revision + pending files",
        "  ukma daemon start|stop|status [dir]      shared per-project daemon",
        "  ukma uninit [dir] --yes                  remove the .ukma/ directory",
        "  ukma install [--target <id>] [--dry-run] [--no-rules]",
        "                                           wire the MCP server into detected agents",
        "  ukma uninstall [--target <id>] --yes [--keep-cli]",
        "                                           remove the agent wiring and the CLI",
        "                                           (--keep-cli keeps the binary)",
        "  ukma upgrade [--check] [--from <file> [--sha256 <hex>]]",
        "                                           install a newer ukma binary",
        "  ukma --version                           print the version",
        "",
        "setup options: --target <id>|all --dry-run --yes --home <dir> --cwd <dir>",
        "               --binary <path> --rules/--no-rules --install-dir <dir>",
        "               --manifest <path-or-url>",
        "",
        "cache: --no-cache  ignore .ukma/index.db and rescan the tree",
        "       --force     discard the cache and rescan (`ukma sync`)",
        "",
        "options: --tenant <id> --project <id> --principal <id> --scope <scope>",
        "",
        "indexing (CodeGraph-style):",
        "  --index-cwd <path>        index the working tree as revision `@cwd`",
        "  --workspace <path>        index an extra root (repeatable, merged)",
        "  --exclude <glob>          skip matching paths (repeatable)",
        "  --max-files <n>           cap on files indexed",
        "  --watch                  re-index on change (mtime polling)",
        "  --profile <all|core|graph|memory|security>",
        "                            filter the MCP tool surface (with --mcp)",
        "  --split-identifiers / --no-split-identifiers",
        "                            split camelCase ids (default: split)",
        "  --full-body-embedding / --no-full-body-embedding",
        "                            embed the symbol body (default: off)",
        "  --graph-only              structural (keyword-only) ranking",
        "  --embedding-model <bge-small|jina-code-v2|granite-97m|qwen3-embedding-0.6b-int8|bge-m3-int8|static|static-code|model2vec>",
        "                            select the embedding model (default:",
        "                            qwen3-embedding-0.6b-int8; static-code/",
        "                            model2vec are aliases of static and use",
        "                            the provisioned model2vec directory)",
        "                            (ONNX models degrade to the static channel",
        "                             when the runtime is absent; CODEGRAPH_SKIP_",
        "                             MEMORY_CHECK bypasses the ~1.5GB RAM gate)",
        "",
        "With --index-cwd/--workspace, the scanned tree becomes revision `@cwd`:",
        "use \"commit_sha\": \"@cwd\" in a --tool-args revision.",
    ]
    .join("\n")
}

/// Run one command line and return the text to print.
///
/// `cwd_index` is the indexed working directory, when `--index-cwd` was
/// given (the gateway must have been built with the same index).
pub fn run(
    gateway: &Gateway,
    parsed: &Parsed,
    cwd_index: Option<&ukma_mcp::CwdIndex>,
) -> Result<String, CliError> {
    let positional = parsed.positional.clone();
    let options = parsed.options.clone();
    let domain = parsed.domain.clone();

    // --run-tool: run one tool and exit (CodeGraph `--run-tool` style).
    if let Some(name) = &parsed.run_tool {
        let operation = resolve_tool(name).ok_or_else(|| {
            // `CliError::UnknownOperation` renders its own backticks, so the
            // message is supplied without them (no doubled `` ` `` marks).
            CliError::UnknownOperation(format!("{name} is neither a tool name nor an operation id"))
        })?;
        let body = parsed.tool_args.clone().unwrap_or_else(|| "{}".to_string());
        let mut input: Value =
            serde_json::from_str(&body).map_err(|error| CliError::BadJson(error.to_string()))?;
        if let Some(index) = cwd_index {
            ukma_mcp::resolve_cwd_alias(&mut input, index);
        }
        return dispatch(gateway, &operation, input, &options);
    }

    if parsed.help {
        return Ok(usage());
    }

    if parsed.version {
        return Ok(format!("ukma {}", env!("CARGO_PKG_VERSION")));
    }

    let Some(command) = positional.first().cloned() else {
        return Ok(usage());
    };
    match command.as_str() {
        "init" => setup_init(parsed),
        "sync" => setup_sync(parsed),
        "status" => setup_status(parsed),
        "daemon" => setup_daemon(parsed),
        "uninit" => setup_uninit(parsed),
        "install" => setup_install(parsed),
        "uninstall" => setup_uninstall(parsed),
        "upgrade" => setup_upgrade(parsed),
        "worker" => worker(parsed),
        "hook" => hook(parsed),
        "health" => Ok(rest::health_json()),
        "manifest" => Ok(manifest::manifest_json()),
        "capabilities" => Ok(dispatch(
            gateway,
            "system.capabilities",
            Value::Null,
            &options,
        )?),
        "tools" => Ok(tools(domain.as_deref())),
        "routes" => Ok(routes()),
        "describe" => {
            let operation = positional
                .get(1)
                .cloned()
                .ok_or_else(|| CliError::Usage("describe needs an operation id".to_string()))?;
            if manifest::tool_for_operation(&operation).is_none() {
                return Err(CliError::UnknownOperation(operation));
            }
            Ok(dispatch(
                gateway,
                "system.get_operation",
                serde_json::json!({ "operation_id": operation }),
                &options,
            )?)
        }
        "call" => {
            let operation = positional
                .get(1)
                .cloned()
                .ok_or_else(|| CliError::Usage("call needs an operation id".to_string()))?;
            let body = positional
                .get(2)
                .cloned()
                .unwrap_or_else(|| "{}".to_string());
            let mut input: Value = serde_json::from_str(&body)
                .map_err(|error| CliError::BadJson(error.to_string()))?;
            // The `@cwd` alias works on every surface, `call` included.
            if let Some(index) = cwd_index {
                ukma_mcp::resolve_cwd_alias(&mut input, index);
            }
            dispatch(gateway, &operation, input, &options)
        }
        other => Err(CliError::Usage(format!(
            "unknown command `{other}`; try ukma --help"
        ))),
    }
}

/// The setup context implied by `--home` / `--cwd` / `--binary`.
fn setup_context(parsed: &Parsed) -> Result<setup::SetupContext, CliError> {
    setup::SetupContext::resolve(
        parsed.home.as_deref(),
        parsed.cwd.as_deref(),
        parsed.binary.as_deref(),
    )
    .map_err(|error| CliError::Setup(error.to_string()))
}

fn setup_error(error: setup::SetupError) -> CliError {
    CliError::Setup(error.to_string())
}

/// The project directory a setup command acts on (the first positional after
/// the command, defaulting to the working directory).
fn setup_root(parsed: &Parsed) -> String {
    parsed
        .positional
        .get(1)
        .cloned()
        .unwrap_or_else(|| ".".to_string())
}

fn setup_init(parsed: &Parsed) -> Result<String, CliError> {
    let root = setup_root(parsed);
    let report = setup::project::init(
        std::path::Path::new(&root),
        &parsed.workspaces,
        &parsed.index_options(),
    )
    .map_err(setup_error)?;
    let git = setup::git_state::capture(&report.root);
    setup::git_state::persist(&report.root, &git).map_err(setup_error)?;
    Ok(format!(
        "project   {}\nmanifest  {}\nsnapshot  {}\nrevision  {} ({} files, {} read)\nstate     {}\ngit       {}\nnext: run `ukma install` to wire your agents; a bare `ukma --mcp` in the project picks the manifest up.",
        report.root.display(),
        report
            .project_dir
            .join(setup::project::MANIFEST_FILE)
            .display(),
        if report.cached {
            setup::cache::index_db_path(&report.root).display().to_string()
        } else {
            "skipped (multi-root project)".to_string()
        },
        report.revision,
        report.files,
        report.read,
        if report.created {
            "created"
        } else {
            "refreshed"
        },
        git.summary(),
    ))
}

/// Incrementally refresh `.ukma/index.db` (`ukma sync`).
fn setup_sync(parsed: &Parsed) -> Result<String, CliError> {
    use storage_ports::snapshot::SnapshotStore;

    let root = setup_root(parsed);
    let root_path =
        setup::project::resolve_root(std::path::Path::new(&root)).map_err(setup_error)?;
    let options = setup::project::effective_options(&root_path, &parsed.index_options())
        .map_err(setup_error)?;
    let store = if parsed.force {
        setup::cache::recreate(&root_path).map_err(setup_error)?
    } else {
        setup::cache::open_store(&root_path).map_err(setup_error)?
    };
    let report = setup::snapshot::sync_with(&root_path, &options, &store, parsed.verify)
        .map_err(|error| CliError::Setup(error.to_string()))?;
    let git = setup::git_state::capture(&root_path);
    setup::git_state::persist(&root_path, &git).map_err(setup_error)?;
    Ok(format!(
        "project   {}\nsnapshot  {}\nrevision  {} ({} files)\nchange    {} added, {} modified, {} touched, {} removed, {} unchanged\nread      {} of {} files ({})\ngit       {}\n",
        root_path.display(),
        store.path().display(),
        report.revision,
        report.files,
        report.added,
        report.modified,
        report.touched,
        report.removed,
        report.unchanged,
        report.read,
        report.files,
        if report.full {
            "full rescan".to_string()
        } else if report.read == 0 {
            "nothing to read".to_string()
        } else if report.verified > 0 {
            format!("incremental, {} verified by content", report.verified)
        } else {
            "incremental".to_string()
        },
        git.summary(),
    ))
}

/// Report the cached revision and the files that drifted (`ukma status`).
fn setup_status(parsed: &Parsed) -> Result<String, CliError> {
    let root = setup_root(parsed);
    let root_path =
        setup::project::resolve_root(std::path::Path::new(&root)).map_err(setup_error)?;
    let options = setup::project::effective_options(&root_path, &parsed.index_options())
        .map_err(setup_error)?;
    let db = setup::cache::index_db_path(&root_path);
    let store = if db.exists() {
        Some(setup::cache::open_store(&root_path).map_err(setup_error)?)
    } else {
        None
    };
    let report = setup::snapshot::status_with(
        &root_path,
        &options,
        store
            .as_ref()
            .map(|store| store as &dyn storage_ports::snapshot::SnapshotStore),
        parsed.verify,
    )
    .map_err(|error| CliError::Setup(error.to_string()))?;

    let mut text = format!("project   {}\n", report.root.display());
    match (&report.meta, &report.store) {
        (Some(meta), Some(path)) => {
            let _ = writeln!(
                text,
                "snapshot  {}\nrevision  {} ({} files, updated {})",
                path.display(),
                meta.revision,
                meta.files,
                meta.updated_at
            );
            if let Some(store) = &store {
                if let Ok(entries) = storage_ports::snapshot::ParseCache::len(store) {
                    let _ = writeln!(text, "parses    {entries} cached parse(s)");
                }
            }
        }
        (None, Some(path)) => {
            let _ = writeln!(
                text,
                "snapshot  {} (empty; run `ukma init`)",
                path.display()
            );
        }
        _ => {
            let _ = writeln!(text, "snapshot  none (run `ukma init`)");
        }
    }
    let _ = writeln!(
        text,
        "scope     {}\non disk   {} files",
        if report.stale_scope {
            "stale (scan options changed; run `ukma sync`)"
        } else {
            "current"
        },
        report.on_disk
    );
    if report.verified > 0 {
        let _ = writeln!(
            text,
            "verify    {} file(s) hashed by content",
            report.verified
        );
    }
    let _ = writeln!(
        text,
        "daemon    {}",
        match setup::daemon::status(&root_path) {
            Some((handle, value)) => format!(
                "running (pid {}, port {}, revision {})",
                handle.pid,
                handle.port,
                value["revision"].as_str().unwrap_or("-")
            ),
            None => "not running (share one warm index with `ukma daemon start`)".to_string(),
        }
    );
    let _ = writeln!(
        text,
        "git       {}",
        setup::git_state::load(&root_path)
            .map(|state| state.summary())
            .unwrap_or_else(|| "not captured (run `ukma sync`)".to_string())
    );
    if report.is_current() {
        let _ = write!(text, "state     up to date");
        return Ok(text);
    }
    let _ = write!(
        text,
        "state     {} file(s) pending sync",
        report.pending.len()
    );
    if report.touched > 0 {
        let _ = write!(text, " (+{} touched, content unchanged)", report.touched);
    }
    if !report.pending.is_empty() {
        text.push_str("\n### Pending sync:");
        for change in &report.pending {
            let _ = write!(text, "\n  {:<9} {}", change.kind.label(), change.path);
        }
    }
    Ok(text)
}

/// The maintenance worker (`ukma worker --once|--loop`).
///
/// The queue is durable, so the worker needs a real profile: the `memory`
/// profile has nothing to recover. It also must not open the same SQLite file
/// twice, so the domain and the queue share one composed router.
fn worker(parsed: &Parsed) -> Result<String, CliError> {
    worker_loop(parsed)
}

/// `ukma hook --event <kind>` — run one lifecycle hook from stdin.
///
/// The plugin contract (M9-S13): one JSON event in, one JSON outcome out, and a
/// non-zero exit only for a usage error. A hook that fails its memory work still
/// exits 0 with `"ok": false`, because the agent calling it must continue.
fn hook(parsed: &Parsed) -> Result<String, CliError> {
    let sub = parsed.positional.get(1).cloned().unwrap_or_default();
    if sub == "install" {
        return hook_install(parsed);
    }
    let event_token = parsed
        .hook_event
        .clone()
        .or(Some(sub))
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            CliError::Usage("hook needs --event <session_start|turn_end|session_end|error>".into())
        })?;
    let kind = ukma_hooks::HookEventKind::parse(&event_token).ok_or_else(|| {
        CliError::Usage(format!(
            "unknown hook event `{event_token}`; expected session_start, turn_end, session_end or error"
        ))
    })?;

    let mut raw = String::new();
    std::io::Read::read_to_string(&mut std::io::stdin(), &mut raw)
        .map_err(|error| CliError::Usage(format!("cannot read the event from stdin: {error}")))?;
    // An empty stdin is a valid event: the plugin passes the kind on the command
    // line and the details in the body, and a start hook can carry no query.
    let mut event = if raw.trim().is_empty() {
        ukma_hooks::HookEvent {
            event: kind,
            session_id: std::env::var("UKMA_SESSION_ID").unwrap_or_else(|_| "cli-session".into()),
            agent_id: None,
            user_message: None,
            assistant_message: None,
            error: None,
        }
    } else {
        match ukma_hooks::decode_event(&raw) {
            Ok(event) => event,
            // A malformed event is reported as the protocol's own degraded outcome,
            // not as a crash: the agent must survive a bad payload.
            Err(outcome) => {
                return Ok(serde_json::to_string(&outcome).unwrap_or_else(|_| "{}".into()))
            }
        }
    };
    if event.event != kind {
        event.event = kind;
    }

    let service = hook_memory_service()?;
    let runner = ukma_hooks::HookRunner::new(std::sync::Arc::new(service));
    let outcome = runner.run(&hook_context(), &event);
    serde_json::to_string(&outcome)
        .map_err(|error| CliError::Usage(format!("cannot encode the outcome: {error}")))
}

/// `ukma hook install --hook-target <runtime>` — write the hook and MCP config.
fn hook_install(parsed: &Parsed) -> Result<String, CliError> {
    let token = parsed
        .hook_target
        .clone()
        .or_else(|| parsed.targets.first().cloned())
        .ok_or_else(|| {
            CliError::Usage("hook install needs --hook-target <claude-code|copilot|codex>".into())
        })?;
    let target = ukma_hooks::HookTarget::parse(&token).ok_or_else(|| {
        CliError::Usage(format!(
            "unknown hook target `{token}`; expected claude-code, copilot or codex"
        ))
    })?;
    let root = parsed.cwd.clone().unwrap_or_else(|| ".".to_string());
    let binary = parsed.binary.clone().unwrap_or_else(|| "ukma".to_string());
    let plan = ukma_hooks::plan_install(target, &binary);
    let mut workspace = ukma_hooks::installer::FsWorkspace::new(&root);
    let report = ukma_hooks::install(&plan, &mut workspace);
    Ok(serde_json::json!({
        "target": target.as_str(),
        "root": root,
        "hooks_supported": target.hooks_supported(),
        "written": report.written,
        "unchanged": report.unchanged,
        "failures": report.failures.iter().map(|(path, reason)| serde_json::json!({
            "path": path,
            "reason": reason,
        })).collect::<Vec<_>>(),
        "ok": report.ok(),
        "noop": report.is_noop(),
    })
    .to_string())
}

/// The memory service a hook runs against.
///
/// A hook is on the agent's critical path, so it uses whatever profile the
/// environment configures and falls back to an in-memory store rather than
/// refusing to run: a hook with no durable storage is still useful within one
/// agent session, and refusing would make the plugin useless in development.
fn hook_memory_service() -> Result<memory_domain::service::MemoryService, CliError> {
    match ukma_composition::profile_from_env() {
        Ok(Some(config)) => ukma_composition::memory_service(&config).map_err(CliError::Setup),
        Ok(None) => Ok(memory_domain::service::MemoryService::new()),
        Err(error) => Err(CliError::Setup(error)),
    }
}

/// The request context a hook acts under.
///
/// Scopes come from `UKMA_HOOK_SCOPES` (comma separated) and default to read and
/// write: a hook's whole purpose is to append a turn and read context back.
fn hook_context() -> ukma_contracts::RequestContext {
    let scopes = std::env::var("UKMA_HOOK_SCOPES")
        .map(|value| {
            value
                .split(',')
                .map(str::trim)
                .filter(|scope| !scope.is_empty())
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .unwrap_or_else(|_| vec!["memory:read".to_string(), "memory:write".to_string()]);
    ukma_contracts::RequestContext {
        request_id: format!("hook-req-{}", std::process::id()),
        trace_id: format!("hook-trace-{}", std::process::id()),
        scope: ukma_contracts::ScopeRef {
            tenant_id: std::env::var("UKMA_TENANT_ID").unwrap_or_else(|_| "default".into()),
            project_id: std::env::var("UKMA_PROJECT_ID").unwrap_or_else(|_| "default".into()),
            repo_id: None,
            workspace_id: None,
            agent_id: Some(std::env::var("UKMA_AGENT_ID").unwrap_or_else(|_| "agent".into())),
            session_id: std::env::var("UKMA_SESSION_ID").ok(),
        },
        principal_id: "ukma-hook".into(),
        scopes,
        deadline_at: None,
        consistency: ukma_contracts::Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    }
}

/// The worker loop shared by `ukma worker` and `ukma daemon start --worker`.
fn worker_loop(parsed: &Parsed) -> Result<String, CliError> {
    if parsed.worker_once == parsed.worker_loop {
        return Err(CliError::Usage(
            "worker needs exactly one of --once or --loop".into(),
        ));
    }
    let config = worker_profile(parsed)?;
    let composed = ukma_composition::build(&config).map_err(CliError::Setup)?;
    if composed.profile == "memory" {
        return Err(CliError::Setup(
            "the `memory` profile has no durable queue; set UKMA_PROFILE=sqlite \
             and UKMA_DB_PATH, or pass --db <path>"
                .into(),
        ));
    }
    let service = std::sync::Arc::new(
        ukma_composition::memory_service_on(&composed, &config).map_err(CliError::Setup)?,
    );
    let owner = parsed
        .worker_owner
        .clone()
        .unwrap_or_else(|| format!("ukma-worker-{}", std::process::id()));
    let store = ukma_worker::JobStore::new(
        ukma_composition::scope_of(&config),
        std::sync::Arc::clone(composed.router.metadata()),
    );
    let worker = ukma_worker::Worker::new(
        owner.clone(),
        store,
        ukma_worker::Maintenance::new(std::sync::Arc::clone(&service)),
        Box::new(|| now_seconds() as i64),
    );
    let recovered = worker.recover().map_err(|error| CliError::Api {
        code: error.code().to_string(),
        message: error.to_string(),
    })?;

    // ADR-066: the outbox drain is the consumer side of the domain events the
    // service records. Each pass projects the pending events (validating the
    // type) and acks them, giving at-least-once delivery with dedup.
    let drain = ukma_worker::OutboxDrain::new(
        ukma_composition::scope_of(&config),
        "memory-audit",
        std::sync::Arc::clone(composed.router.outbox()),
    );

    // Scheduled backups (ADR-070). The scheduler shares the profile's metadata
    // port, so a backup lands beside the state it snapshots and survives the
    // process that wrote it.
    let backup_store = std::sync::Arc::new(ukma_pack::PackStore::on(
        ukma_composition::scope_of(&config),
        std::sync::Arc::clone(composed.router.metadata()),
    ));
    let schedule = ukma_worker::backup::BackupSchedule {
        interval_secs: parsed
            .worker_backup_interval
            .map(|seconds| seconds as i64)
            .unwrap_or(24 * 60 * 60),
        retention: parsed.worker_backup_retention.unwrap_or(7),
        encrypt: ukma_crypto::Cipher::from_env().ok().flatten().is_some(),
        owner: owner.clone(),
    };
    let mut backups = ukma_worker::backup::BackupScheduler::new(
        backup_store,
        std::sync::Arc::clone(&service),
        schedule,
    );
    if let Ok(Some(cipher)) = ukma_crypto::Cipher::from_env() {
        backups = backups.with_cipher(cipher);
    }

    // Which kinds to run: the ones the operator named, or every kind this build
    // can actually execute. Availability is a fact about the wired service
    // (its injected ports), so it is queried on the same service the worker runs.
    let availability = ukma_worker::Maintenance::new(std::sync::Arc::clone(&service));
    let wanted: Vec<memory_domain::jobs::JobKind> = if parsed.worker_kinds.is_empty() {
        memory_domain::jobs::JobKind::ALL
            .into_iter()
            .filter(|kind| availability.available(*kind))
            .collect()
    } else {
        let mut kinds = Vec::new();
        for token in &parsed.worker_kinds {
            let kind = memory_domain::jobs::JobKind::parse(token)
                .ok_or_else(|| CliError::Usage(format!("unknown job kind `{token}`")))?;
            kinds.push(kind);
        }
        kinds
    };
    let unavailable: Vec<&str> = memory_domain::jobs::JobKind::ALL
        .into_iter()
        .filter(|kind| !availability.available(*kind))
        .map(|kind| kind.as_str())
        .collect();

    let tenant = config.tenant_id.clone();
    // One job per kind per *time bucket*, not per process pass: a restarted
    // worker must not re-run a bucket it already served, and a long-running one
    // must not stop because a counter reset.
    let seed = |bucket: u64| -> Result<usize, CliError> {
        let mut submitted = 0usize;
        for kind in &wanted {
            worker
                .submit(
                    &tenant,
                    *kind,
                    &format!("periodic:{}:{bucket}", kind.as_str()),
                )
                .map_err(|error| CliError::Api {
                    code: error.code().to_string(),
                    message: error.to_string(),
                })?;
            submitted += 1;
        }
        Ok(submitted)
    };

    let interval = parsed.worker_interval.unwrap_or(30);
    let mut pass = 0u64;
    let mut lines: Vec<String> = Vec::new();
    loop {
        pass += 1;
        let bucket = now_seconds() / interval;
        let submitted = seed(bucket)?;
        let report = worker.run_once().map_err(|error| CliError::Api {
            code: error.code().to_string(),
            message: error.to_string(),
        })?;
        let events = drain
            .run_once(&|event| {
                if event.event_type.is_empty() {
                    Err(memory_domain::domain::MemoryError::InvalidArgument {
                        field: "event_type".to_string(),
                        reason: "empty event type".to_string(),
                    })
                } else {
                    Ok(())
                }
            })
            .map_err(|error| CliError::Api {
                code: error.code().to_string(),
                message: error.to_string(),
            })?;
        let backup = backups
            .run(now_seconds() as i64)
            .map_err(|error| CliError::Api {
                code: error.code().to_string(),
                message: error.to_string(),
            })?;
        lines.push(
            serde_json::json!({
                "pass": pass,
                "bucket": bucket,
                "owner": owner,
                "profile": composed.profile,
                "recovered": recovered,
                "submitted": submitted,
                "unavailable_kinds": unavailable,
                "completed": report.completed,
                "retried": report.retried,
                "dead_lettered": report.dead_lettered,
                "busy": report.busy,
                "jobs": report.jobs,
                "failures": report.failures,
                "events_delivered": events.delivered,
                "events_dead_lettered": events.dead_lettered,
                "backup": backup,
            })
            .to_string(),
        );
        if parsed.worker_once {
            break;
        }
        std::thread::sleep(std::time::Duration::from_secs(interval));
    }
    Ok(lines.join("\n"))
}

/// Run the worker in the background of another process (the daemon, the HTTP
/// server).
///
/// The thread owns the queue; a start-up failure is reported once and the thread
/// exits, so a misconfigured worker never looks like a running one.
fn spawn_worker_thread(parsed: &Parsed) -> Result<(), CliError> {
    let owned = parsed.clone();
    std::thread::Builder::new()
        .name("ukma-worker".to_string())
        .spawn(move || {
            if let Err(error) = worker_loop(&owned) {
                eprintln!("ukma: worker stopped: {error}");
            }
        })
        .map(|_| ())
        .map_err(|error| CliError::Setup(format!("cannot start the worker thread: {error}")))
}

/// Seconds since the Unix epoch, or 0 when the clock is before it.
fn now_seconds() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}

/// The profile the worker runs against: `--db <path>` wins over the environment.
fn worker_profile(parsed: &Parsed) -> Result<ukma_composition::AdapterProfileConfig, CliError> {
    if let Some(path) = &parsed.worker_db {
        return Ok(ukma_composition::AdapterProfileConfig {
            kind: ukma_composition::AdapterProfileKind::Sqlite { path: path.clone() },
            tenant_id: parsed.options.tenant_id.clone(),
            project_id: parsed.options.project_id.clone(),
        });
    }
    match ukma_composition::profile_from_env() {
        Ok(Some(config)) => Ok(config),
        Ok(None) => Ok(ukma_composition::AdapterProfileConfig {
            kind: ukma_composition::AdapterProfileKind::Memory,
            tenant_id: parsed.options.tenant_id.clone(),
            project_id: parsed.options.project_id.clone(),
        }),
        Err(error) => Err(CliError::Setup(error)),
    }
}

/// The shared per-project daemon (`ukma daemon start|stop|status`, plus the
/// internal `serve` the starter spawns).
fn setup_daemon(parsed: &Parsed) -> Result<String, CliError> {
    let verb = parsed
        .positional
        .get(1)
        .cloned()
        .unwrap_or_else(|| "status".to_string());
    let dir = parsed
        .positional
        .get(2)
        .cloned()
        .unwrap_or_else(|| ".".to_string());
    let root = setup::project::resolve_root(std::path::Path::new(&dir)).map_err(setup_error)?;
    let options =
        setup::project::effective_options(&root, &parsed.index_options()).map_err(setup_error)?;
    match verb.as_str() {
        "serve" => {
            // `ukma daemon start --worker` runs the maintenance worker next to
            // the index daemon: same process, same profile, one place to watch.
            if parsed.worker_loop {
                spawn_worker_thread(parsed)?;
            }
            // Blocks until shutdown idles out; the starter owns the handle file.
            let code = setup::daemon::serve(&root, options, setup::daemon::idle_timeout())
                .map_err(setup_error)?;
            if code == 0 {
                Ok(String::new())
            } else {
                Err(CliError::Setup("the daemon reported an error".into()))
            }
        }
        "start" => {
            let executable = std::env::current_exe()
                .map_err(|error| CliError::Setup(format!("locate the binary: {error}")))?;
            let handle = setup::daemon::start_with_options(
                &executable,
                &root,
                &options,
                parsed.worker_loop,
            )
            .map_err(setup_error)?;
            Ok(format!(
                "project   {}\ndaemon    running (pid {}, port {})\nhandle    {}\nnext: `ukma --mcp` in this project now delegates tool calls to it.",
                root.display(),
                handle.pid,
                handle.port,
                setup::daemon::handle_path(&root).display(),
            ))
        }
        "stop" => {
            let stopped = setup::daemon::stop(&root).map_err(setup_error)?;
            Ok(format!(
                "project   {}\ndaemon    {}",
                root.display(),
                if stopped { "stopped" } else { "not running" }
            ))
        }
        "status" => match setup::daemon::status(&root) {
            Some((handle, value)) => Ok(format!(
                "project   {}\ndaemon    running (pid {}, port {}, v{}, up since {})\nrevision  {} ({} files, {} sync(s), last {})\nwatcher   {}\nrequests  {}",
                root.display(),
                handle.pid,
                handle.port,
                handle.version,
                handle.started_at,
                value["revision"].as_str().unwrap_or("-"),
                value["files"].as_u64().unwrap_or_default(),
                value["syncs"].as_u64().unwrap_or_default(),
                value["synced_at"].as_str().unwrap_or("-"),
                value["watcher"].as_str().unwrap_or("-"),
                value["requests"].as_u64().unwrap_or_default(),
            )),
            None => Ok(format!(
                "project   {}\ndaemon    not running (start it with `ukma daemon start`)",
                root.display()
            )),
        },
        other => Err(CliError::Usage(format!(
            "unknown daemon command `{other}`; try start, stop or status"
        ))),
    }
}

fn setup_uninit(parsed: &Parsed) -> Result<String, CliError> {
    if !parsed.yes && !parsed.dry_run {
        return Err(CliError::Setup(
            "`ukma uninit` removes the .ukma/ project directory; \
             re-run with `--yes` (or `--dry-run` to preview)"
                .into(),
        ));
    }
    let root = setup_root(parsed);
    if parsed.dry_run {
        let project_dir = std::path::Path::new(&root).join(setup::project::PROJECT_DIR);
        let state = if project_dir.is_dir() {
            "would remove"
        } else {
            "nothing to remove"
        };
        return Ok(format!(
            "project   {}\nstate     {state} (dry run)",
            project_dir.display()
        ));
    }
    // A running daemon holds `.ukma/index.db` open (and would keep serving a
    // project that no longer exists), so it goes first.
    let root_path =
        setup::project::resolve_root(std::path::Path::new(&root)).map_err(setup_error)?;
    let stopped_daemon = setup::daemon::stop(&root_path).map_err(setup_error)?;

    let report = setup::project::uninit(std::path::Path::new(&root)).map_err(setup_error)?;
    Ok(format!(
        "project   {}\ndaemon    {}\nstate     {}",
        report.project_dir.display(),
        if stopped_daemon {
            "stopped"
        } else {
            "not running"
        },
        if report.removed {
            "removed"
        } else {
            "nothing to remove"
        }
    ))
}

fn setup_install(parsed: &Parsed) -> Result<String, CliError> {
    let ctx = setup_context(parsed)?;
    let request = setup::install::InstallRequest {
        targets: parsed.targets.clone(),
        dry_run: parsed.dry_run,
        rules: parsed.rules.unwrap_or(true),
        index_root: parsed.index_cwd.clone().unwrap_or_else(|| ".".to_string()),
    };
    setup::install::install(&ctx, &request)
        .map(|report| report.text())
        .map_err(setup_error)
}

fn setup_uninstall(parsed: &Parsed) -> Result<String, CliError> {
    let ctx = setup_context(parsed)?;
    let request = setup::install::UninstallRequest {
        targets: parsed.targets.clone(),
        dry_run: parsed.dry_run,
        // CodeGraph parity: `uninstall` removes the CLI too; `--keep-cli` opts
        // out, and `--remove-cli` stays accepted as an explicit synonym.
        remove_cli: parsed.remove_cli || !parsed.keep_cli,
        keep_cli: parsed.keep_cli,
        yes: parsed.yes,
    };
    setup::install::uninstall(&ctx, &request)
        .map(|report| report.text())
        .map_err(setup_error)
}

fn setup_upgrade(parsed: &Parsed) -> Result<String, CliError> {
    let ctx = setup_context(parsed)?;
    let request = setup::upgrade::UpgradeRequest {
        check: parsed.check,
        from: parsed.from.clone().map(std::path::PathBuf::from),
        dir: parsed.install_dir.clone().map(std::path::PathBuf::from),
        manifest: parsed.manifest.clone(),
        sha256: parsed.sha256.clone(),
        dry_run: parsed.dry_run,
    };
    setup::upgrade::run(&ctx, &request)
        .map(|report| report.text())
        .map_err(setup_error)
}

fn take(args: &[String], index: &mut usize, flag: &str) -> Result<String, CliError> {
    *index += 1;
    args.get(*index)
        .cloned()
        .ok_or_else(|| CliError::Usage(format!("{flag} needs a value")))
}

fn tools(domain: Option<&str>) -> String {
    let mut by_domain: BTreeMap<&str, usize> = BTreeMap::new();
    let mut lines = Vec::new();
    for tool in manifest::tools() {
        *by_domain.entry(tool.domain).or_default() += 1;
        if let Some(wanted) = domain {
            if tool.domain != wanted {
                continue;
            }
        }
        lines.push(format!(
            "{:<44} {:<32} {}",
            tool.name, tool.operation_id, tool.rest
        ));
    }
    let summary: Vec<String> = by_domain
        .iter()
        .map(|(domain, count)| format!("{domain}={count}"))
        .collect();
    lines.push(format!(
        "total={} ({})",
        manifest::tools().len(),
        summary.join(", ")
    ));
    lines.join("\n")
}

fn routes() -> String {
    let mut lines: Vec<String> = manifest::tools()
        .into_iter()
        .map(|tool| format!("{:<48} {}", tool.rest, tool.operation_id))
        .collect();
    lines.push(format!("{:<48} {}", "GET /api/v1/health", "system.health"));
    lines.push(format!(
        "{:<48} {}",
        "GET /api/v1/jobs/{job_id}", "system.get_job"
    ));
    lines.join("\n")
}

fn dispatch(
    gateway: &Gateway,
    operation: &str,
    input: Value,
    options: &Options,
) -> Result<String, CliError> {
    if manifest::tool_for_operation(operation).is_none() {
        return Err(CliError::UnknownOperation(operation.to_string()));
    }
    if gateway.unhandled().contains(&operation) {
        return Err(CliError::Unhandled(operation.to_string()));
    }
    let response = gateway.dispatch(RequestEnvelope {
        api_version: "1.2.3".into(),
        operation: operation.to_string(),
        context: options.context(operation),
        input,
    });
    match response.error {
        Some(error) => Err(CliError::Api {
            code: error.code,
            message: error.safe_message,
        }),
        None => Ok(serde_json::to_string_pretty(&response).unwrap_or_default()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|arg| arg.to_string()).collect()
    }

    #[test]
    fn the_exit_codes_separate_usage_from_api_failures() {
        assert_eq!(exit_code(&CliError::Usage("x".into())), 2);
        assert_eq!(
            exit_code(&CliError::Api {
                code: "NOT_FOUND".into(),
                message: "x".into()
            }),
            1
        );
        assert_eq!(exit_code(&CliError::Unhandled("x".into())), 3);
    }

    #[test]
    fn the_unknown_operation_error_renders_single_backticks() {
        let error = CliError::UnknownOperation(
            "bogus is neither a tool name nor an operation id".to_string(),
        );
        let text = format!("{error}");
        assert_eq!(
            text, "unknown operation `bogus is neither a tool name nor an operation id`",
            "no doubled or unbalanced backticks"
        );
    }

    #[test]
    fn options_default_to_the_operation_scopes() {
        let context = Options::default().context("memory.store_episode");
        assert_eq!(context.scopes, vec!["memory:write".to_string()]);
        assert_eq!(context.scope.tenant_id, "tenant-dev");
    }

    #[test]
    fn parse_accepts_the_new_flags() {
        let parsed = parse(&args(&[
            "--run-tool",
            "system.capabilities",
            "--tool-args",
            "{}",
            "--mcp",
            "--index-cwd",
            ".",
            "--domain",
            "memory",
        ]))
        .expect("the flags are valid");
        assert_eq!(parsed.run_tool.as_deref(), Some("system.capabilities"));
        assert_eq!(parsed.tool_args.as_deref(), Some("{}"));
        assert!(parsed.mcp);
        assert_eq!(parsed.index_cwd.as_deref(), Some("."));
        assert_eq!(parsed.domain.as_deref(), Some("memory"));
    }

    #[test]
    fn parse_rejects_a_duplicate_run_tool() {
        let error = parse(&args(&["--run-tool", "a", "--run-tool", "b"]))
            .expect_err("duplicates are a usage error");
        assert_eq!(exit_code(&error), 2);
    }

    #[test]
    fn parse_accepts_the_lsp_flag() {
        let parsed = parse(&args(&["--lsp", "--index-cwd", "."])).expect("the flag is valid");
        assert!(parsed.lsp);
        assert!(!parsed.mcp);
    }

    #[test]
    fn parse_rejects_mcp_and_lsp_together() {
        let error =
            parse(&args(&["--mcp", "--lsp"])).expect_err("the transports are mutually exclusive");
        assert!(matches!(error, CliError::Usage(_)));
        let error = parse(&args(&["--lsp", "--mcp"]))
            .expect_err("the transports are mutually exclusive, in either order");
        assert!(matches!(error, CliError::Usage(_)));
    }

    #[test]
    fn parse_rejects_a_flag_without_a_value() {
        let error = parse(&args(&["--tool-args"])).expect_err("a flag needs a value");
        assert!(matches!(error, CliError::Usage(_)));
    }

    #[test]
    fn parse_accepts_the_indexing_flags() {
        let parsed = parse(&args(&[
            "--index-cwd",
            ".",
            "--workspace",
            "other",
            "--workspace",
            "third",
            "--profile",
            "core",
            "--exclude",
            "**/*.md",
            "--exclude",
            "vendor/**",
            "--max-files",
            "100",
            "--watch",
        ]))
        .expect("the indexing flags are valid");
        assert_eq!(parsed.index_cwd.as_deref(), Some("."));
        assert_eq!(
            parsed.workspaces,
            vec!["other".to_string(), "third".to_string()]
        );
        assert_eq!(parsed.profile.as_deref(), Some("core"));
        assert_eq!(
            parsed.excludes,
            vec!["**/*.md".to_string(), "vendor/**".to_string()]
        );
        assert_eq!(parsed.max_files, Some(100));
        assert!(parsed.watch);
    }

    #[test]
    fn parse_rejects_an_unknown_profile() {
        let error = parse(&args(&["--profile", "bogus"]))
            .expect_err("only the five profile names are valid");
        assert_eq!(exit_code(&error), 2);
    }

    #[test]
    fn parse_accepts_the_security_profile() {
        let parsed = parse(&args(&["--profile", "security"])).expect("security is valid");
        assert_eq!(parsed.profile.as_deref(), Some("security"));
        assert!(
            matches!(parsed.tool_profile(), ukma_mcp::ToolProfile::Security),
            "the parsed profile maps to ToolProfile::Security"
        );
    }

    #[test]
    fn parse_accepts_the_embedding_flags() {
        let parsed = parse(&args(&[
            "--no-split-identifiers",
            "--full-body-embedding",
            "--graph-only",
        ]))
        .expect("embedding flags are valid");
        assert_eq!(parsed.split_identifiers, Some(false));
        assert_eq!(parsed.full_body, Some(true));
        assert!(parsed.graph_only);
        let policy = parsed.search_policy();
        assert!(!policy.split_identifiers);
        assert!(policy.full_body);
        assert!(policy.graph_only);
    }

    #[test]
    fn parse_accepts_the_embedding_model() {
        let parsed =
            parse(&args(&["--embedding-model", "static"])).expect("static is a valid model");
        assert_eq!(parsed.embedding_model.as_deref(), Some("static"));
        // `static` never requires the ONNX runtime, so the mode is `WithModel`.
        assert!(
            matches!(parsed.backend_mode(), ukma_mcp::BackendMode::WithModel),
            "static degrades to no model (WithModel)"
        );
        let (embedder, mode) = parsed.embedding_backend();
        assert!(embedder.is_some(), "static wires an embedder");
        assert!(
            matches!(mode, ukma_mcp::BackendMode::WithModel),
            "the backend mode is WithModel for static"
        );
    }

    #[test]
    fn parse_accepts_the_static_model_aliases() {
        for alias in ["static-code", "model2vec"] {
            let parsed =
                parse(&args(&["--embedding-model", alias])).expect("static alias is valid");
            assert_eq!(parsed.embedding_model.as_deref(), Some(alias));
            assert!(
                matches!(parsed.backend_mode(), ukma_mcp::BackendMode::WithModel),
                "{alias} never requires the ONNX RAM gate"
            );
            let (backend, _mode) = parsed.embedding_backend();
            let Some((_, profile)) = backend.as_ref() else {
                panic!("{alias} wires an embedder")
            };
            assert_eq!(profile, "static-256");
        }
    }

    /// With the `onnx` feature, a `static`/alias whose model directory is
    /// missing must still wire the deterministic static channel (no crash,
    /// same profile) rather than refusing to start.
    #[test]
    #[cfg(feature = "onnx")]
    fn static_alias_falls_back_when_no_model_dir() {
        std::env::set_var(
            "CODEGRAPH_STATIC_MODEL",
            "definitely-not-a-static-model-dir",
        );
        let parsed = parse(&args(&["--embedding-model", "static"])).expect("valid");
        let (backend, _mode) = parsed.embedding_backend();
        let Some((_, profile)) = backend.as_ref() else {
            panic!("deterministic static fallback wires")
        };
        assert_eq!(profile, "static-256");
        std::env::remove_var("CODEGRAPH_STATIC_MODEL");
    }

    #[test]
    fn parse_rejects_an_unknown_embedding_model() {
        let error = parse(&args(&["--embedding-model", "bogus"]))
            .expect_err("only the six model names (plus static aliases) are valid");
        assert_eq!(exit_code(&error), 2);
        // A lookalike that is not an alias must be rejected.
        let error = parse(&args(&["--embedding-model", "static_code"])).expect_err("not an alias");
        assert_eq!(exit_code(&error), 2);
    }

    #[test]
    fn parse_accepts_the_int8_onnx_embedding_models() {
        for model in ["qwen3-embedding-0.6b-int8", "bge-m3-int8"] {
            let parsed =
                parse(&args(&["--embedding-model", model])).expect("valid INT8 ONNX model");
            assert_eq!(parsed.embedding_model.as_deref(), Some(model));
            // Both require the ONNX runtime, so the embedder wires the ONNX
            // profile; without provisioned weights the semantic channel degrades
            // to the static fallback at query time.
            let (embedder, _mode) = parsed.embedding_backend();
            assert!(embedder.is_some(), "{model} wires an embedder");
        }
    }

    /// With no `--embedding-model`, the default model
    /// (`qwen3-embedding-0.6b-int8`) is selected: `selected_model()` reports
    /// it, and `embedding_backend()` wires its profile (degrading to the
    /// deterministic static fallback when the ONNX runtime is absent).
    #[test]
    fn no_model_flag_selects_the_default_qwen3_model() {
        let parsed = parse(&args(&[])).expect("no flags");
        assert_eq!(
            parsed.selected_model(),
            ukma_mcp::EmbeddingModel::Qwen3Embedding06bInt8,
            "the default model is qwen3-embedding-0.6b-int8"
        );
        let (embedder, _mode) = parsed.embedding_backend();
        let Some((_, profile)) = embedder.as_ref() else {
            panic!("the default model wires an embedder")
        };
        assert_eq!(
            profile, "qwen3-embedding-0.6b-int8-1024",
            "the default model wires the qwen3 INT8 profile"
        );
    }

    /// An explicit `--embedding-model` overrides the default: `static` stays
    /// `static-256` and never goes through the ONNX RAM gate.
    #[test]
    fn an_explicit_model_overrides_the_default() {
        let parsed = parse(&args(&["--embedding-model", "static"])).expect("static");
        assert_eq!(
            parsed.selected_model(),
            ukma_mcp::EmbeddingModel::Static,
            "an explicit model overrides the default"
        );
    }

    #[test]
    fn the_search_policy_defaults_preserve_current_behaviour() {
        let parsed = parse(&args(&[])).expect("no flags");
        let policy = parsed.search_policy();
        assert!(policy.split_identifiers, "default splits identifiers");
        assert!(!policy.full_body, "default does not embed the body");
        assert!(!policy.graph_only, "default is not graph-only");
    }

    #[test]
    fn parse_rejects_a_non_integer_max_files() {
        let error = parse(&args(&["--max-files", "abc"])).expect_err("the cap must be an integer");
        assert_eq!(exit_code(&error), 2);
    }

    #[test]
    fn the_profile_no_longer_shapes_excludes() {
        // `--profile` is a tool-surface filter, not an exclude preset: the
        // scanner options now carry only the explicit `--exclude` globs.
        let parsed = parse(&args(&["--profile", "graph", "--exclude", "docs/**"]))
            .expect("profile + exclude");
        let options = parsed.index_options();
        assert_eq!(
            options.excludes,
            vec!["docs/**".to_string()],
            "only the explicit --exclude is carried (no preset globs)"
        );
        assert!(
            matches!(parsed.tool_profile(), ukma_mcp::ToolProfile::Graph),
            "the profile is exposed separately as a tool-surface filter"
        );
    }

    #[test]
    fn resolve_tool_accepts_tool_names_and_operation_ids() {
        assert_eq!(
            resolve_tool("ukma_system_capabilities_v1").as_deref(),
            Some("system.capabilities")
        );
        assert_eq!(
            resolve_tool("memory.search").as_deref(),
            Some("memory.search")
        );
    }

    #[test]
    fn resolve_tool_rejects_unknown_names() {
        assert_eq!(resolve_tool("ukma_nope_nope_v1"), None);
        assert_eq!(resolve_tool("nope.nope"), None);
    }

    #[test]
    fn run_tool_runs_one_tool_and_prints_the_envelope() {
        let gateway = ukma_mcp::default_gateway();
        let parsed = parse(&args(&[
            "--run-tool",
            "ukma_system_capabilities_v1",
            "--tool-args",
            "null",
        ]))
        .expect("a valid command line");
        let output = run(&gateway, &parsed, None).expect("the tool runs");
        assert!(output.contains("capabilities"), "the envelope is printed");
    }

    #[test]
    fn run_tool_with_an_unknown_name_is_an_error() {
        let gateway = ukma_mcp::default_gateway();
        let parsed = parse(&args(&["--run-tool", "ukma_nope_nope_v1"])).unwrap();
        let error = run(&gateway, &parsed, None).expect_err("unknown tool");
        assert_eq!(exit_code(&error), 2);
    }

    #[test]
    fn run_tool_with_bad_json_is_a_bad_json_error() {
        let gateway = ukma_mcp::default_gateway();
        let parsed = parse(&args(&[
            "--run-tool",
            "system.capabilities",
            "--tool-args",
            "{not json",
        ]))
        .unwrap();
        let error = run(&gateway, &parsed, None).expect_err("bad json");
        assert_eq!(exit_code(&error), 2);
        assert!(matches!(error, CliError::BadJson(_)));
    }

    #[test]
    fn run_tool_with_cwd_index_resolves_the_alias_end_to_end() {
        use ukma_mcp::gateway_with_indexed_cwd;

        let root = std::env::temp_dir().join(format!("ukma-cli-cwd-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("src")).expect("create the tree");
        std::fs::write(
            root.join("src/lib.rs"),
            "pub fn ukma_hello() -> u32 { 1 }\n",
        )
        .expect("write the source");

        let (gateway, index) = gateway_with_indexed_cwd(&root).expect("the tree indexes");
        assert_eq!(index.commit_sha.len(), 40, "a 40-char hex revision id");
        assert!(index.files >= 1, "the source file was indexed");

        // Build the index for the @cwd revision.
        let analyze = parse(&args(&[
            "--run-tool",
            "code.analyze_repository",
            "--tool-args",
            r#"{"revision":{"repository_id":"repo-1","vcs":"git","commit_sha":"@cwd","tree_sha":null,"dirty_policy":"snapshot"},"parser_profile":"default","include_globs":[],"exclude_globs":[],"asynchronous":true}"#,
        ]))
        .expect("a valid analyze line");
        let output = run(&gateway, &analyze, Some(&index))
            .expect("the analysis runs through the @cwd alias");
        assert!(output.contains("job_id"), "a job handle comes back");

        // Query the symbols through the bare-string @cwd alias.
        let search = parse(&args(&[
            "--run-tool",
            "ukma_code_find_symbols_v1",
            "--tool-args",
            r#"{"repository_id":"repo-1","revision":"@cwd","query":"ukma_hello","kinds":[],"path_glob":null,"language":null,"page":{"cursor":null,"limit":10}}"#,
        ]))
        .expect("a valid search line");
        let output = run(&gateway, &search, Some(&index)).expect("the symbol search runs");
        assert!(
            output.contains("ukma_hello"),
            "the indexed symbol is found through @cwd"
        );

        std::fs::remove_dir_all(&root).expect("clean up");
    }
}
