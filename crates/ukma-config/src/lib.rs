//! The single UKMA configuration surface (ADR-105): one file, every setting.
//!
//! Two layers, resolved per field with the 12-factor precedence:
//! 1. the **environment variable** (if set and non-empty) ??always wins;
//! 2. the **project layer** `<project>/.ukma/ukma.json`;
//! 3. the **user layer** `~/.ukma/ukma.json`;
//! 4. the **compiled default**.
//!
//! This file *replaces* `~/.ukma/llm.json` and `~/.ukma/db.json`
//! (both are deprecated; `ukma config migrate` moves them here).
//!
//! Design decisions this module enforces (not just documents):
//! - **credentials never live in the file**: a section names the
//!   *environment variable* that holds its credential (`*_env`), and the
//!   `resolve_*` helpers read it at use time. A file carrying a plaintext
//!   credential field (e.g. `llm.api_key`) fails to parse
//!   (`deny_unknown_fields`) ??a refused write is an honest refusal, a
//!   silent acceptance would be a credential leak;
//! - a **missing** file is a state ("not configured"), not an error;
//! - a **malformed** file is never silent: it is reported by
//!   [`LoadReport`] (naming the file and the reason) and the layer is
//!   skipped ??an operator who fixed the wrong field sees the refusal
//!   instead of a mystery default;
//! - every resolved value carries its **source** ([`Source`]), so
//!   `ukma config show` can say where a value came from.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

// -- source tracking ---------------------------------------------------------

/// Where a resolved value came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Hash)]
pub enum Source {
    /// Set by an environment variable.
    Env,
    /// From a config-file layer (project, or user when the project layer
    /// left the field unset).
    File,
    /// The compiled default.
    Default,
}

impl Source {
    pub fn token(&self) -> &'static str {
        match self {
            Source::Env => "env",
            Source::File => "file",
            Source::Default => "default",
        }
    }
}

/// A resolved value plus where it came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Hash)]
pub struct Resolved<T> {
    pub value: T,
    pub source: Source,
}

impl<T> Resolved<T> {
    pub fn new(value: T, source: Source) -> Self {
        Self { value, source }
    }
}

// -- the file schema ---------------------------------------------------------

/// The file shape. Every field is optional (a layer may set anything it
/// wants, partially); unknown fields ??notably plaintext credential
/// fields ??are a parse error.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct UkmaConfigFile {
    #[serde(default)]
    pub profile: Option<ProfileFile>,
    #[serde(default)]
    pub encryption: Option<EncryptionFile>,
    #[serde(default)]
    pub llm: Option<LlmFile>,
    #[serde(default)]
    pub vlm: Option<VlmFile>,
    #[serde(default)]
    pub embedding: Option<EmbeddingFile>,
    #[serde(default)]
    pub rerank: Option<RerankFile>,
    #[serde(default)]
    pub db: Option<DbFile>,
    #[serde(default)]
    pub gateway: Option<GatewayFile>,
    #[serde(default)]
    pub hooks: Option<HooksFile>,
    #[serde(default)]
    pub daemon: Option<DaemonFile>,
    #[serde(default)]
    pub extraction: Option<ExtractionFile>,
    #[serde(default)]
    pub media: Option<MediaFile>,
    #[serde(default)]
    pub security: Option<SecurityFile>,
    #[serde(default)]
    pub language: Option<LanguageFile>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileFile {
    /// `memory` / `embedded` / `sqlite` / `postgres` / `mysql`.
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub db_path: Option<String>,
    #[serde(default)]
    pub tenant_id: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub postgres_url: Option<String>,
    #[serde(default)]
    pub qdrant_url: Option<String>,
    /// MySQL DSN (`mysql://user[:pass@]host[:port]/database`), used when
    /// `kind` is `mysql`.
    #[serde(default)]
    pub mysql_url: Option<String>,
    /// Neo4j HTTP endpoint (`http://host:7474`), an optional graph add-on for
    /// `kind = "postgres"`: when set, the Graph port is served by Neo4j
    /// instead of the PostgreSQL graph tables. Credentials stay in the
    /// environment (`UKMA_NEO4J_USER` / `UKMA_NEO4J_PASSWORD` /
    /// `UKMA_NEO4J_DATABASE`), never in the file.
    #[serde(default)]
    pub neo4j_url: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EncryptionFile {
    /// The environment variable holding the at-rest key (the key value
    /// itself never appears in the file).
    #[serde(default)]
    pub key_env: Option<String>,
    #[serde(default)]
    pub key_id: Option<String>,
    /// When true, a missing key is a reported failure instead of a
    /// silent fallback to plaintext.
    #[serde(default)]
    pub required: Option<bool>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LlmFile {
    #[serde(default)]
    pub base_url: Option<String>,
    /// The environment variable holding the API key.
    #[serde(default)]
    pub api_key_env: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub timeout_secs: Option<u64>,
    /// `1` routes the model port through the local gateway proxy
    /// (ADR-104); anything else keeps the direct path.
    #[serde(default)]
    pub via_gateway: Option<String>,
    /// The environment variable holding the issued gateway key.
    #[serde(default)]
    pub gateway_key_env: Option<String>,
    #[serde(default)]
    pub gateway_port: Option<u16>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct VlmFile {
    #[serde(default)]
    pub base_url: Option<String>,
    /// The environment variable holding the API key.
    #[serde(default)]
    pub api_key_env: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EmbeddingFile {
    #[serde(default)]
    pub base_url: Option<String>,
    /// The environment variable holding the API key.
    #[serde(default)]
    pub api_key_env: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub dimension: Option<u32>,
    /// Provisioned ONNX model (the `model_int8.onnx` path).
    #[serde(default)]
    pub onnx_model_path: Option<String>,
    #[serde(default)]
    pub onnx_tokenizer_path: Option<String>,
    /// Root directory for provisioned ONNX models.
    #[serde(default)]
    pub onnx_models_dir: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RerankFile {
    /// Directory of a provisioned cross-encoder reranker.
    #[serde(default)]
    pub model_dir: Option<String>,
    /// The reranker model name the operator opts in with.
    #[serde(default)]
    pub model: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DbFile {
    #[serde(default)]
    pub tenant_id: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub connections: Option<Vec<DbConnectionFile>>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DbConnectionFile {
    #[serde(default)]
    pub connection_id: Option<String>,
    pub engine: String,
    pub endpoint: String,
    #[serde(default)]
    pub database: String,
    /// The environment variable holding the credential, when the target
    /// needs one. The value is read at connect time and never persisted.
    #[serde(default)]
    pub credential_env: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct GatewayFile {
    #[serde(default)]
    pub url: Option<String>,
    /// The environment variable holding the issued gateway key.
    #[serde(default)]
    pub key_env: Option<String>,
    #[serde(default)]
    pub port: Option<u16>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HooksFile {
    #[serde(default)]
    pub scopes: Option<String>,
    #[serde(default)]
    pub tenant_id: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub agent_id: Option<String>,
    #[serde(default)]
    pub session_id: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DaemonFile {
    #[serde(default)]
    pub poll_secs: Option<u64>,
    #[serde(default)]
    pub idle_secs: Option<u64>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ExtractionFile {
    #[serde(default)]
    pub compile_model: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct MediaFile {
    #[serde(default)]
    pub tesseract_bin: Option<String>,
    #[serde(default)]
    pub base_url: Option<String>,
    /// The environment variable holding the API key.
    #[serde(default)]
    pub api_key_env: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SecurityFile {
    /// The environment variable holding the root API key bootstrap.
    #[serde(default)]
    pub root_api_key_env: Option<String>,
}

/// The `[language]` section (ML-E1, docs/UKMA_L0-L5_Multilingual_Plan.md):
/// language-processing settings that previously lived only as the ad-hoc
/// `UKMA_CJK_ANALYZER` environment variable. Every field is optional; the
/// environment variable `UKMA_CJK_ANALYZER` remains as an override of
/// `analyzer` (backwards compatible).
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LanguageFile {
    /// The CJK analyser: `jieba` (dictionary segmentation — the default when
    /// neither this field nor `UKMA_CJK_ANALYZER` is set, ML-B1), `char`
    /// (single-character granularity) or `none` (disable). An unrecognised
    /// value is a named startup error when the composition root attaches the
    /// analyser, never a silent fallback.
    #[serde(default)]
    pub analyzer: Option<String>,
    /// Diacritic folding (ML-B7). Off by default; `true` (or
    /// `UKMA_LANGUAGE_FOLDING=1`) makes the retrieval index and the query path
    /// fold diacritics together, so an accented document meets a plain query.
    /// The fold table is conservative (see `storage_ports::fold`).
    #[serde(default)]
    pub folding: Option<bool>,
    /// Cross-lingual query expansion. Reserved: not enabled in this plan.
    #[serde(default)]
    pub cross_lingual_expansion: Option<bool>,
    /// Language detection on write. Reserved: detection always runs; the
    /// switch is a future gate.
    #[serde(default)]
    pub detection: Option<bool>,
}

// -- the resolved config -----------------------------------------------------

macro_rules! settings {
    ($name:ident, { $($field:ident: $ty:ty, $env:expr, $default:expr);+ $(;)? }) => {
        #[derive(Debug, Clone)]
        pub struct $name {
            $( pub $field: Resolved<$ty> ),+
        }

        impl $name {
            $(
                pub fn $field(&self) -> &Resolved<$ty> {
                    &self.$field
                }
            )+
        }
    };
}

// The memory-domain / storage profile settings (the factory inputs).
settings!(
    ProfileSettings, {
        kind: String, "UKMA_PROFILE", String::new();
        db_path: String, "UKMA_DB_PATH", String::new();
        tenant_id: String, "UKMA_TENANT_ID", "default".to_string();
        project_id: String, "UKMA_PROJECT_ID", "default".to_string();
        postgres_url: String, "UKMA_PG_URL", String::new();
        qdrant_url: String, "UKMA_QDRANT_URL", String::new();
        mysql_url: String, "UKMA_MYSQL_URL", String::new();
        neo4j_url: String, "UKMA_NEO4J_URL", String::new()
    }
);

settings!(
    VlmSettings, {
        base_url: Option<String>, "UKMA_VLM_BASE_URL", None;
        model: Option<String>, "UKMA_VLM_MODEL", Some("gpt-4o-mini".to_string())
    }
);

settings!(
    EmbeddingSettings, {
        base_url: Option<String>, "UKMA_EMBED_BASE_URL", None;
        model: Option<String>, "UKMA_EMBED_MODEL", None;
        dimension: Option<u32>, "UKMA_EMBED_DIMENSION", None;
        onnx_model_path: Option<String>, "UKMA_ONNX_MODEL_PATH", None;
        onnx_tokenizer_path: Option<String>, "UKMA_ONNX_TOKENIZER_PATH", None;
        onnx_models_dir: Option<String>, "UKMA_ONNX_MODELS_DIR", None
    }
);

settings!(
    RerankSettings, {
        model_dir: Option<String>, "UKMA_RERANKER_MODEL_DIR", None;
        model: Option<String>, "UKMA_RERANKER_MODEL", None
    }
);

settings!(
    HooksSettings, {
        scopes: Option<String>, "UKMA_HOOK_SCOPES", None;
        tenant_id: String, "UKMA_TENANT_ID", "default".to_string();
        project_id: String, "UKMA_PROJECT_ID", "default".to_string();
        agent_id: Option<String>, "UKMA_AGENT_ID", None;
        session_id: Option<String>, "UKMA_SESSION_ID", None
    }
);

settings!(
    DaemonSettings, {
        poll_secs: u64, "UKMA_DAEMON_POLL_SECS", 30u64;
        idle_secs: u64, "UKMA_DAEMON_IDLE_SECS", 3600u64
    }
);

settings!(
    ExtractionSettings, {
        compile_model: Option<String>, "UKMA_COMPILE_MODEL", None
    }
);

settings!(
    MediaSettings, {
        tesseract_bin: String, "UKMA_TESSERACT_BIN", "tesseract".to_string();
        base_url: Option<String>, "UKMA_MEDIA_BASE_URL", None;
        model: Option<String>, "UKMA_MEDIA_MODEL", None
    }
);

settings!(
    LanguageSettings, {
        analyzer: Option<String>, "UKMA_CJK_ANALYZER", None;
        folding: bool, "UKMA_LANGUAGE_FOLDING", false;
        cross_lingual_expansion: bool, "UKMA_LANGUAGE_CROSS_LINGUAL_EXPANSION", false;
        detection: bool, "UKMA_LANGUAGE_DETECTION", true
    }
);

// -- credential-bearing settings (special resolution) -------------------------

/// The at-rest encryption settings (the `ukma-crypto` input).
#[derive(Debug, Clone)]
pub struct EncryptionSettings {
    /// The variable the key lives in (default: `UKMA_ENCRYPTION_KEY`).
    pub key_env: Resolved<String>,
    pub key_id: Resolved<Option<String>>,
    /// When true, a missing key is a reported failure instead of a
    /// silent fallback to plaintext.
    pub required: Resolved<bool>,
}

impl EncryptionSettings {
    /// The key value, read from the named variable at use time.
    /// `Ok(None)` when no key is configured; `Err` (naming the variable,
    /// never its value) when it is named but unset or empty.
    pub fn resolve_key(&self) -> Result<Option<String>, String> {
        let name = self.key_env.value.trim();
        if name.is_empty() {
            return Ok(None);
        }
        match std::env::var(name) {
            Ok(value) if !value.trim().is_empty() => Ok(Some(value)),
            _ => Err(format!(
                "encryption key environment variable `{name}` is not set"
            )),
        }
    }

    /// Read the named variable exactly as a state probe: an unset (or empty)
    /// variable is simply "no key" ??not an error. Use this for the
    /// on/off/unavailable state checks; use [`Self::resolve_key`] for the
    /// fail-closed seal path.
    pub fn key_if_set(&self) -> Option<String> {
        let name = self.key_env.value.trim();
        if name.is_empty() {
            return None;
        }
        std::env::var(name)
            .ok()
            .filter(|value| !value.trim().is_empty())
    }
}

/// The resolved LLM settings, with the (never rendered) API key helpers.
#[derive(Debug, Clone)]
pub struct LlmSettings {
    pub base_url: Resolved<Option<String>>,
    pub model: Resolved<Option<String>>,
    pub timeout_secs: Resolved<u64>,
    pub via_gateway: Resolved<Option<String>>,
    pub gateway_port: Resolved<u16>,
    /// The variable the API key lives in (file layer only).
    pub api_key_env: Resolved<Option<String>>,
    /// The variable the issued gateway key lives in (file layer only).
    pub gateway_key_env: Resolved<Option<String>>,
}

impl LlmSettings {
    /// The API key, read at use time: the `UKMA_LLM_API_KEY` environment
    /// variable first (the 12-factor layer), then the variable named by
    /// the file. Never rendered in reports.
    pub fn resolve_api_key(&self) -> Option<String> {
        if let Some(value) = env_nonempty("UKMA_LLM_API_KEY") {
            return Some(value);
        }
        self.api_key_env.value.as_deref().and_then(env_nonempty)
    }
    /// The issued gateway key, read at use time.
    pub fn resolve_gateway_key(&self) -> Option<String> {
        if let Some(value) = env_nonempty("UKMA_GATEWAY_KEY") {
            return Some(value);
        }
        self.gateway_key_env.value.as_deref().and_then(env_nonempty)
    }
    /// The full endpoint tuple (base URL, API key, model, timeout).
    /// `None` when any field is missing (the fail-closed paths expect
    /// "unwired", not a guess).
    pub fn resolve_endpoint(&self) -> Option<(String, String, String, u64)> {
        let base = self.base_url.value.clone()?;
        let key = self.resolve_api_key()?;
        let model = self.model.value.clone()?;
        Some((base, key, model, self.timeout_secs.value))
    }
}

/// The resolved DB settings (the `db.json` replacement).
#[derive(Debug, Clone)]
pub struct DbSettings {
    pub tenant_id: Resolved<String>,
    pub project_id: Resolved<String>,
    pub connections: Resolved<Vec<DbConnectionSettings>>,
}

/// One declared connection. The endpoint and database are plain values;
/// the credential is an *environment variable name*, never the secret
/// itself.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DbConnectionSettings {
    #[serde(default)]
    pub connection_id: Option<String>,
    pub engine: String,
    pub endpoint: String,
    #[serde(default)]
    pub database: String,
    #[serde(default)]
    pub credential_env: Option<String>,
}

impl DbConnectionSettings {
    /// The credential, read from the environment variable named by
    /// `credential_env`. `Ok(None)` when the connection names no
    /// credential variable; `Err` (naming the variable, never its value)
    /// when the variable is named but unset or empty.
    pub fn resolve_credential(&self) -> Result<Option<String>, String> {
        let Some(name) = self.credential_env.as_deref() else {
            return Ok(None);
        };
        let name = name.trim();
        match std::env::var(name) {
            Ok(value) if !value.trim().is_empty() => Ok(Some(value)),
            _ => Err(format!(
                "credential environment variable `{name}` is not set"
            )),
        }
    }
}

impl DbSettings {
    pub fn scope(&self) -> (String, String) {
        (self.tenant_id.value.clone(), self.project_id.value.clone())
    }
}

/// The gateway settings; the key is read at use time.
#[derive(Debug, Clone)]
pub struct GatewaySettings {
    pub url: Resolved<Option<String>>,
    pub port: Resolved<Option<u16>>,
    /// The variable the issued gateway key lives in (file layer only).
    pub key_env: Resolved<Option<String>>,
}

impl GatewaySettings {
    /// The issued gateway key, read at use time: `UKMA_GATEWAY_KEY`
    /// first, then the variable named by the file.
    pub fn resolve_key(&self) -> Option<String> {
        if let Some(value) = env_nonempty("UKMA_GATEWAY_KEY") {
            return Some(value);
        }
        self.key_env.value.as_deref().and_then(env_nonempty)
    }
}

// -- the load report ---------------------------------------------------------

/// What happened to each layer while loading.
#[derive(Debug, Clone, Default)]
pub struct LoadReport {
    /// The project-layer path and its status.
    pub project: Option<LayerStatus>,
    /// The user-layer path and its status.
    pub user: Option<LayerStatus>,
    /// Refusals and deprecation notes (a malformed file, a deprecated
    /// variable that was still set).
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayerStatus {
    pub path: PathBuf,
    pub loaded: bool,
}

impl LoadReport {
    pub fn is_clean(&self) -> bool {
        self.warnings.is_empty()
    }
}

// -- loading -----------------------------------------------------------------

/// The environment variable that overrides the project-layer path.
pub const ENV_CONFIG: &str = "UKMA_CONFIG";
/// The environment variable that overrides the user-layer path.
pub const ENV_USER_CONFIG: &str = "UKMA_USER_CONFIG";

/// The project-layer path: `UKMA_CONFIG` else `<cwd>/.ukma/ukma.json`.
pub fn project_config_path() -> PathBuf {
    if let Some(path) = env_nonempty(ENV_CONFIG) {
        return PathBuf::from(path);
    }
    std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join(".ukma")
        .join("ukma.json")
}

/// The user-layer path: `UKMA_USER_CONFIG` else `~/.ukma/ukma.json`.
pub fn user_config_path() -> PathBuf {
    if let Some(path) = env_nonempty(ENV_USER_CONFIG) {
        return PathBuf::from(path);
    }
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".ukma").join("ukma.json")
}

fn env_nonempty(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .filter(|value| !value.trim().is_empty())
}

/// Parse one layer. A missing file is `None` (a state); a malformed file
/// is `Err` naming the file and the reason (never a silent skip).
fn parse_layer(path: &Path) -> Option<Result<UkmaConfigFile, String>> {
    if !path.exists() {
        return None;
    }
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) => return Some(Err(format!("{}: cannot read: {error}", path.display()))),
    };
    if text.trim().is_empty() {
        return Some(Ok(UkmaConfigFile::default()));
    }
    match serde_json::from_str::<UkmaConfigFile>(&text) {
        Ok(file) => Some(Ok(file)),
        Err(error) => {
            // A plaintext credential field trips `deny_unknown_fields`;
            // name that case specifically so the operator knows the fix.
            let reason = if text.contains("\"api_key\"")
                || text.contains("\"credential\":")
                || text.contains("\"root_api_key\"")
            {
                format!(
                    "{}: a plaintext credential field is refused (credentials are \
                     environment variable names, e.g. `api_key_env`); the layer is skipped",
                    path.display()
                )
            } else {
                format!(
                    "{}: malformed ({error}); the layer is skipped",
                    path.display()
                )
            };
            Some(Err(reason))
        }
    }
}

/// Load the full configuration: environment > project file > user file >
/// defaults. Never fails: a malformed layer is reported (named, with the
/// reason) and skipped.
pub fn load() -> UkmaConfig {
    let project = project_config_path();
    let user = user_config_path();
    load_with(Some(&project), Some(&user))
}

/// Load with explicit layer paths (tests, the CLI which knows its project
/// root). A `None` layer is absent.
pub fn load_with(project: Option<&Path>, user: Option<&Path>) -> UkmaConfig {
    let mut warnings: Vec<String> = Vec::new();

    // Deprecated surfaces still set in the environment: report, do not use.
    for (variable, note) in [
        (
            "UKMA_LLM_CONFIG",
            "`~/.ukma/llm.json` is deprecated; its fields live in the `llm` section of .ukma/ukma.json (run `ukma config migrate`)",
        ),
        (
            "UKMA_DB_CONFIG",
            "`~/.ukma/db.json` is deprecated; its fields live in the `db` section of .ukma/ukma.json (run `ukma config migrate`)",
        ),
    ] {
        if env_nonempty(variable).is_some() {
            warnings.push(format!("{variable} is set but ignored: {note}"));
        }
    }

    let mut read_layer = |path: Option<&Path>| -> (Option<LayerStatus>, Option<UkmaConfigFile>) {
        let Some(path) = path else {
            return (None, None);
        };
        match parse_layer(path) {
            None => (
                Some(LayerStatus {
                    path: path.to_path_buf(),
                    loaded: false,
                }),
                None,
            ),
            Some(Ok(file)) => (
                Some(LayerStatus {
                    path: path.to_path_buf(),
                    loaded: true,
                }),
                Some(file),
            ),
            Some(Err(reason)) => {
                warnings.push(reason);
                (
                    Some(LayerStatus {
                        path: path.to_path_buf(),
                        loaded: false,
                    }),
                    None,
                )
            }
        }
    };

    let (user_status, user_file) = read_layer(user);
    let (project_status, project_file) = read_layer(project);

    let merged = merge_files(user_file, project_file);
    let mut config = resolve(&merged);
    config.report = LoadReport {
        project: project_status,
        user: user_status,
        warnings,
    };
    config
}

/// The fully resolved configuration (env > project > user > default).
#[derive(Debug, Clone)]
pub struct UkmaConfig {
    pub profile: ProfileSettings,
    pub encryption: EncryptionSettings,
    pub llm: LlmSettings,
    pub vlm: VlmSettings,
    pub embedding: EmbeddingSettings,
    pub rerank: RerankSettings,
    pub db: DbSettings,
    pub gateway: GatewaySettings,
    pub hooks: HooksSettings,
    pub daemon: DaemonSettings,
    pub extraction: ExtractionSettings,
    pub media: MediaSettings,
    pub language: LanguageSettings,
    /// The variable the root API key lives in (file layer only).
    pub root_api_key_env: Resolved<Option<String>>,
    /// The variable the VLM API key lives in (file layer only).
    pub vlm_api_key_env: Resolved<Option<String>>,
    /// The variable the embedding API key lives in (file layer only).
    pub embedding_api_key_env: Resolved<Option<String>>,
    /// The variable the media API key lives in (file layer only).
    pub media_api_key_env: Resolved<Option<String>>,
    pub report: LoadReport,
}

impl UkmaConfig {
    /// The root API key value, read at use time: the `UKMA_ROOT_API_KEY`
    /// environment variable first, then the variable named by the file.
    pub fn resolve_root_api_key(&self) -> Option<String> {
        if let Some(value) = env_nonempty("UKMA_ROOT_API_KEY") {
            return Some(value);
        }
        self.root_api_key_env
            .value
            .as_deref()
            .and_then(env_nonempty)
    }
    /// The VLM API key value, read at use time.
    pub fn resolve_vlm_api_key(&self) -> Option<String> {
        if let Some(value) = env_nonempty("UKMA_VLM_API_KEY") {
            return Some(value);
        }
        self.vlm_api_key_env.value.as_deref().and_then(env_nonempty)
    }
    /// The embedding API key value, read at use time.
    pub fn resolve_embedding_api_key(&self) -> Option<String> {
        if let Some(value) = env_nonempty("UKMA_EMBED_API_KEY") {
            return Some(value);
        }
        self.embedding_api_key_env
            .value
            .as_deref()
            .and_then(env_nonempty)
    }
    /// The media API key value, read at use time.
    pub fn resolve_media_api_key(&self) -> Option<String> {
        if let Some(value) = env_nonempty("UKMA_MEDIA_API_KEY") {
            return Some(value);
        }
        self.media_api_key_env
            .value
            .as_deref()
            .and_then(env_nonempty)
    }
    /// A human-readable one-line summary (for `ukma config show`); never
    /// renders a credential value.
    pub fn summary(&self) -> String {
        let layer = |status: &Option<LayerStatus>| match status {
            Some(status) if status.loaded => format!("{} (loaded)", status.path.display()),
            Some(status) => format!("{} (absent)", status.path.display()),
            None => "n/a".to_string(),
        };
        let mut parts = vec![
            format!("project: {}", layer(&self.report.project)),
            format!("user: {}", layer(&self.report.user)),
            format!("profile: {}", self.profile.kind.value),
        ];
        if !self.report.is_clean() {
            parts.push(format!("warnings: {}", self.report.warnings.len()));
        }
        parts.join("; ")
    }
}

fn merge_files(user: Option<UkmaConfigFile>, project: Option<UkmaConfigFile>) -> UkmaConfigFile {
    let mut out = user.unwrap_or_default();
    let Some(project) = project else {
        return out;
    };
    // Section-level merge: a section present in the project layer wins
    // wholesale (the operator who edits the project file owns it); the
    // field-level precedence (env) is applied in `resolve`.
    macro_rules! merge_opt {
        ($field:ident) => {
            if project.$field.is_some() {
                out.$field = project.$field;
            }
        };
    }
    merge_opt!(profile);
    merge_opt!(encryption);
    merge_opt!(llm);
    merge_opt!(vlm);
    merge_opt!(embedding);
    merge_opt!(rerank);
    merge_opt!(db);
    merge_opt!(gateway);
    merge_opt!(hooks);
    merge_opt!(daemon);
    merge_opt!(extraction);
    merge_opt!(media);
    merge_opt!(security);
    merge_opt!(language);
    out
}

fn resolve_string(env: &str, file: Option<&str>, default: Option<&str>) -> Resolved<String> {
    if let Some(value) = env_nonempty(env) {
        return Resolved::new(value, Source::Env);
    }
    if let Some(value) = file {
        if !value.trim().is_empty() {
            return Resolved::new(value.to_string(), Source::File);
        }
    }
    if let Some(value) = default {
        return Resolved::new(value.to_string(), Source::Default);
    }
    Resolved::new(String::new(), Source::Default)
}

fn resolve_option_string(
    env: &str,
    file: Option<&str>,
    default: Option<&str>,
) -> Resolved<Option<String>> {
    if let Some(value) = env_nonempty(env) {
        return Resolved::new(Some(value), Source::Env);
    }
    if let Some(value) = file {
        if !value.trim().is_empty() {
            return Resolved::new(Some(value.to_string()), Source::File);
        }
    }
    if let Some(value) = default {
        return Resolved::new(Some(value.to_string()), Source::Default);
    }
    Resolved::new(None, Source::Default)
}

fn resolve_u64(env: &str, file: Option<u64>, default: u64) -> Resolved<u64> {
    if let Some(value) = env_nonempty(env)
        .and_then(|value| value.trim().parse::<u64>().ok())
        .filter(|value| *value >= 1)
    {
        return Resolved::new(value, Source::Env);
    }
    if let Some(value) = file {
        if value >= 1 {
            return Resolved::new(value, Source::File);
        }
    }
    Resolved::new(default, Source::Default)
}

fn resolve_u16(env: &str, file: Option<u16>, default: Option<u16>) -> Resolved<u16> {
    if let Some(value) = env_nonempty(env).and_then(|value| value.trim().parse::<u16>().ok()) {
        return Resolved::new(value, Source::Env);
    }
    if let Some(value) = file {
        return Resolved::new(value, Source::File);
    }
    if let Some(value) = default {
        return Resolved::new(value, Source::Default);
    }
    Resolved::new(0, Source::Default)
}

fn resolve_option_u16(env: &str, file: Option<u16>) -> Resolved<Option<u16>> {
    if let Some(value) = env_nonempty(env).and_then(|value| value.trim().parse::<u16>().ok()) {
        return Resolved::new(Some(value), Source::Env);
    }
    if let Some(value) = file {
        return Resolved::new(Some(value), Source::File);
    }
    Resolved::new(None, Source::Default)
}

fn resolve_bool(env: &str, file: Option<bool>, default: bool) -> Resolved<bool> {
    if let Some(value) = env_nonempty(env) {
        let parsed = matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        );
        return Resolved::new(parsed, Source::Env);
    }
    if let Some(value) = file {
        return Resolved::new(value, Source::File);
    }
    Resolved::new(default, Source::Default)
}

fn resolve_option_u32(env: &str, file: Option<u32>) -> Resolved<Option<u32>> {
    if let Some(value) = env_nonempty(env)
        .and_then(|value| value.trim().parse::<u32>().ok())
        .filter(|value| *value >= 1)
    {
        return Resolved::new(Some(value), Source::Env);
    }
    if let Some(value) = file {
        if value >= 1 {
            return Resolved::new(Some(value), Source::File);
        }
    }
    Resolved::new(None, Source::Default)
}

fn resolve(merged: &UkmaConfigFile) -> UkmaConfig {
    let profile = merged.profile.as_ref();
    let llm = merged.llm.as_ref();
    let vlm = merged.vlm.as_ref();
    let embedding = merged.embedding.as_ref();
    let rerank = merged.rerank.as_ref();
    let db = merged.db.as_ref();
    let gateway = merged.gateway.as_ref();
    let hooks = merged.hooks.as_ref();
    let daemon = merged.daemon.as_ref();
    let extraction = merged.extraction.as_ref();
    let media = merged.media.as_ref();
    let security = merged.security.as_ref();
    let encryption = merged.encryption.as_ref();
    let language = merged.language.as_ref();

    // A profile kind that is set but unrecognised is a refusal, not a
    // default: a typo in the deployment must not silently switch backends.
    // (Reported later via the report's warnings by the caller is too late;
    // fold the check into the value instead: an unknown kind is kept as-is
    // ??the factory's validation step refuses it with the same message.)
    let _ = profile.and_then(|profile| profile.kind.as_deref());

    let env_name = |file_value: Option<&str>| -> (Option<String>, Source) {
        if let Some(value) = file_value {
            if !value.trim().is_empty() {
                return (Some(value.to_string()), Source::File);
            }
        }
        (None, Source::Default)
    };

    UkmaConfig {
        profile: ProfileSettings {
            kind: resolve_string(
                "UKMA_PROFILE",
                profile.and_then(|profile| profile.kind.as_deref()),
                None,
            ),
            db_path: resolve_string(
                "UKMA_DB_PATH",
                profile.and_then(|profile| profile.db_path.as_deref()),
                None,
            ),
            tenant_id: resolve_string(
                "UKMA_TENANT_ID",
                profile.and_then(|profile| profile.tenant_id.as_deref()),
                Some("default"),
            ),
            project_id: resolve_string(
                "UKMA_PROJECT_ID",
                profile.and_then(|profile| profile.project_id.as_deref()),
                Some("default"),
            ),
            postgres_url: resolve_string(
                "UKMA_PG_URL",
                profile.and_then(|profile| profile.postgres_url.as_deref()),
                None,
            ),
            qdrant_url: resolve_string(
                "UKMA_QDRANT_URL",
                profile.and_then(|profile| profile.qdrant_url.as_deref()),
                None,
            ),
            mysql_url: resolve_string(
                "UKMA_MYSQL_URL",
                profile.and_then(|profile| profile.mysql_url.as_deref()),
                None,
            ),
            neo4j_url: resolve_string(
                "UKMA_NEO4J_URL",
                profile.and_then(|profile| profile.neo4j_url.as_deref()),
                None,
            ),
        },
        encryption: EncryptionSettings {
            key_env: Resolved::new(
                encryption
                    .and_then(|encryption| encryption.key_env.clone())
                    .filter(|value| !value.trim().is_empty())
                    .unwrap_or_else(|| "UKMA_ENCRYPTION_KEY".to_string()),
                if encryption
                    .and_then(|encryption| encryption.key_env.as_deref())
                    .is_some_and(|value| !value.trim().is_empty())
                {
                    Source::File
                } else {
                    Source::Default
                },
            ),
            key_id: resolve_option_string(
                "UKMA_ENCRYPTION_KEY_ID",
                encryption.and_then(|encryption| encryption.key_id.as_deref()),
                None,
            ),
            required: resolve_bool(
                "UKMA_ENCRYPTION_REQUIRED",
                encryption.and_then(|encryption| encryption.required),
                false,
            ),
        },
        llm: LlmSettings {
            base_url: resolve_option_string(
                "UKMA_LLM_BASE_URL",
                llm.and_then(|llm| llm.base_url.as_deref()),
                None,
            ),
            model: resolve_option_string(
                "UKMA_LLM_MODEL",
                llm.and_then(|llm| llm.model.as_deref()),
                None,
            ),
            timeout_secs: resolve_u64(
                "UKMA_LLM_TIMEOUT_SECS",
                llm.and_then(|llm| llm.timeout_secs),
                120,
            ),
            via_gateway: resolve_option_string(
                "UKMA_LLM_VIA_GATEWAY",
                llm.and_then(|llm| llm.via_gateway.as_deref()),
                None,
            ),
            gateway_port: resolve_u16(
                "UKMA_GATEWAY_PORT",
                llm.and_then(|llm| llm.gateway_port),
                Some(8787),
            ),
            api_key_env: env_name(llm.and_then(|llm| llm.api_key_env.as_deref())).into(),
            gateway_key_env: env_name(llm.and_then(|llm| llm.gateway_key_env.as_deref())).into(),
        },
        vlm: VlmSettings {
            base_url: resolve_option_string(
                "UKMA_VLM_BASE_URL",
                vlm.and_then(|vlm| vlm.base_url.as_deref()),
                None,
            ),
            model: resolve_option_string(
                "UKMA_VLM_MODEL",
                vlm.and_then(|vlm| vlm.model.as_deref()),
                Some("gpt-4o-mini"),
            ),
        },
        embedding: EmbeddingSettings {
            base_url: resolve_option_string(
                "UKMA_EMBED_BASE_URL",
                embedding.and_then(|embedding| embedding.base_url.as_deref()),
                None,
            ),
            model: resolve_option_string(
                "UKMA_EMBED_MODEL",
                embedding.and_then(|embedding| embedding.model.as_deref()),
                None,
            ),
            dimension: resolve_option_u32(
                "UKMA_EMBED_DIMENSION",
                embedding.and_then(|embedding| embedding.dimension),
            ),
            onnx_model_path: resolve_option_string(
                "UKMA_ONNX_MODEL_PATH",
                embedding.and_then(|embedding| embedding.onnx_model_path.as_deref()),
                None,
            ),
            onnx_tokenizer_path: resolve_option_string(
                "UKMA_ONNX_TOKENIZER_PATH",
                embedding.and_then(|embedding| embedding.onnx_tokenizer_path.as_deref()),
                None,
            ),
            onnx_models_dir: resolve_option_string(
                "UKMA_ONNX_MODELS_DIR",
                embedding.and_then(|embedding| embedding.onnx_models_dir.as_deref()),
                None,
            ),
        },
        rerank: RerankSettings {
            model_dir: resolve_option_string(
                "UKMA_RERANKER_MODEL_DIR",
                rerank.and_then(|rerank| rerank.model_dir.as_deref()),
                None,
            ),
            model: resolve_option_string(
                "UKMA_RERANKER_MODEL",
                rerank.and_then(|rerank| rerank.model.as_deref()),
                None,
            ),
        },
        db: DbSettings {
            tenant_id: resolve_string(
                "UKMA_DB_TENANT_ID",
                db.and_then(|db| db.tenant_id.as_deref()),
                Some("tenant-dev"),
            ),
            project_id: resolve_string(
                "UKMA_DB_PROJECT_ID",
                db.and_then(|db| db.project_id.as_deref()),
                Some("project-dev"),
            ),
            connections: Resolved::new(
                db.and_then(|db| db.connections.as_deref())
                    .map(|connections| {
                        connections
                            .iter()
                            .map(|connection| DbConnectionSettings {
                                connection_id: connection.connection_id.clone(),
                                engine: connection.engine.clone(),
                                endpoint: connection.endpoint.clone(),
                                database: connection.database.clone(),
                                credential_env: connection.credential_env.clone(),
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
                if db.and_then(|db| db.connections.as_deref()).is_some() {
                    Source::File
                } else {
                    Source::Default
                },
            ),
        },
        gateway: GatewaySettings {
            url: resolve_option_string(
                "UKMA_GATEWAY_URL",
                gateway.and_then(|gateway| gateway.url.as_deref()),
                Some("http://127.0.0.1:8080"),
            ),
            port: resolve_option_u16(
                "UKMA_GATEWAY_PROXY_PORT",
                gateway.and_then(|gateway| gateway.port),
            ),
            key_env: env_name(gateway.and_then(|gateway| gateway.key_env.as_deref())).into(),
        },
        hooks: HooksSettings {
            scopes: resolve_option_string(
                "UKMA_HOOK_SCOPES",
                hooks.and_then(|hooks| hooks.scopes.as_deref()),
                None,
            ),
            tenant_id: resolve_string(
                "UKMA_TENANT_ID",
                hooks.and_then(|hooks| hooks.tenant_id.as_deref()),
                Some("default"),
            ),
            project_id: resolve_string(
                "UKMA_PROJECT_ID",
                hooks.and_then(|hooks| hooks.project_id.as_deref()),
                Some("default"),
            ),
            agent_id: resolve_option_string(
                "UKMA_AGENT_ID",
                hooks.and_then(|hooks| hooks.agent_id.as_deref()),
                None,
            ),
            session_id: resolve_option_string(
                "UKMA_SESSION_ID",
                hooks.and_then(|hooks| hooks.session_id.as_deref()),
                None,
            ),
        },
        daemon: DaemonSettings {
            poll_secs: resolve_u64(
                "UKMA_DAEMON_POLL_SECS",
                daemon.and_then(|daemon| daemon.poll_secs),
                30,
            ),
            idle_secs: resolve_u64(
                "UKMA_DAEMON_IDLE_SECS",
                daemon.and_then(|daemon| daemon.idle_secs),
                3600,
            ),
        },
        extraction: ExtractionSettings {
            compile_model: resolve_option_string(
                "UKMA_COMPILE_MODEL",
                extraction.and_then(|extraction| extraction.compile_model.as_deref()),
                None,
            ),
        },
        media: MediaSettings {
            tesseract_bin: resolve_string(
                "UKMA_TESSERACT_BIN",
                media.and_then(|media| media.tesseract_bin.as_deref()),
                Some("tesseract"),
            ),
            base_url: resolve_option_string(
                "UKMA_MEDIA_BASE_URL",
                media.and_then(|media| media.base_url.as_deref()),
                None,
            ),
            model: resolve_option_string(
                "UKMA_MEDIA_MODEL",
                media.and_then(|media| media.model.as_deref()),
                None,
            ),
        },
        // ML-E1 (docs/UKMA_L0-L5_Multilingual_Plan.md): the `[language]`
        // section. `analyzer` defaults to `jieba` (ML-B1 — the dictionary
        // analyser is the shipped default; `char` / `none` keep the
        // historical single-character granularity). An unrecognised value is
        // validated by the attach step, which refuses it by name (ML-E1 —
        // never silently downgraded). `folding` is wired (ML-B7: conservative
        // diacritic fold, default off); cross-lingual expansion and detection
        // stay reserved (off / on, unwired).
        language: LanguageSettings {
            analyzer: resolve_option_string(
                "UKMA_CJK_ANALYZER",
                language.and_then(|language| language.analyzer.as_deref()),
                Some("jieba"),
            ),
            folding: resolve_bool(
                "UKMA_LANGUAGE_FOLDING",
                language.and_then(|language| language.folding),
                false,
            ),
            cross_lingual_expansion: resolve_bool(
                "UKMA_LANGUAGE_CROSS_LINGUAL_EXPANSION",
                language.and_then(|language| language.cross_lingual_expansion),
                false,
            ),
            detection: resolve_bool(
                "UKMA_LANGUAGE_DETECTION",
                language.and_then(|language| language.detection),
                true,
            ),
        },
        root_api_key_env: env_name(
            security.and_then(|security| security.root_api_key_env.as_deref()),
        )
        .into(),
        vlm_api_key_env: env_name(vlm.and_then(|vlm| vlm.api_key_env.as_deref())).into(),
        embedding_api_key_env: env_name(
            embedding.and_then(|embedding| embedding.api_key_env.as_deref()),
        )
        .into(),
        media_api_key_env: env_name(media.and_then(|media| media.api_key_env.as_deref())).into(),
        report: LoadReport::default(),
    }
}

impl From<(Option<String>, Source)> for Resolved<Option<String>> {
    fn from((value, source): (Option<String>, Source)) -> Self {
        Resolved::new(value, source)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The env-var guard: several tests set process-global `UKMA_*` variables (or UKMA_DB_CONFIG) and other tests assert on the load report; one lock keeps a setter from landing inside an assert.
    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn write(path: &Path, text: &str) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, text).unwrap();
    }

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ukma-config-{}-{}", std::process::id(), tag));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("ukma.json")
    }

    #[test]
    fn defaults_apply_when_nothing_is_configured() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let config = load_with(None, None);
        assert_eq!(config.profile.tenant_id.value, "default");
        assert_eq!(config.profile.tenant_id.source, Source::Default);
        assert_eq!(config.llm.timeout_secs.value, 120);
        assert_eq!(config.daemon.poll_secs.value, 30);
        assert_eq!(config.media.tesseract_bin.value, "tesseract");
        assert_eq!(
            config.gateway.url.value.as_deref(),
            Some("http://127.0.0.1:8080")
        );
        assert!(config.report.is_clean());
    }

    #[test]
    fn the_user_layer_fills_a_setting() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let user = temp("user-fill");
        write(
            &user,
            r#"{"llm": {"base_url": "https://user.example", "model": "user-model"}}"#,
        );
        let config = load_with(None, Some(&user));
        assert_eq!(
            config.llm.base_url.value.as_deref(),
            Some("https://user.example")
        );
        assert_eq!(config.llm.base_url.source, Source::File);
        std::fs::remove_file(&user).unwrap();
    }

    #[test]
    fn the_project_layer_wins_over_the_user_layer() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let user = temp("user-lose");
        let project = temp("project-win");
        write(&user, r#"{"profile": {"tenant_id": "user-tenant"}}"#);
        write(&project, r#"{"profile": {"tenant_id": "project-tenant"}}"#);
        let config = load_with(Some(&project), Some(&user));
        assert_eq!(config.profile.tenant_id.value, "project-tenant");
        std::fs::remove_file(&user).unwrap();
        std::fs::remove_file(&project).unwrap();
    }

    #[test]
    fn the_mysql_profile_url_resolves_from_file_and_env() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // The default is empty (no DSN stated).
        let config = load_with(None, None);
        assert_eq!(config.profile.mysql_url.value, "");
        assert_eq!(config.profile.mysql_url.source, Source::Default);
        // The file layer fills kind and DSN together.
        let project = temp("mysql-profile");
        write(
            &project,
            r#"{"profile": {"kind": "mysql", "mysql_url": "mysql://root@127.0.0.1:3306/ukma_test"}}"#,
        );
        let config = load_with(Some(&project), None);
        assert_eq!(config.profile.kind.value, "mysql");
        assert_eq!(
            config.profile.mysql_url.value,
            "mysql://root@127.0.0.1:3306/ukma_test"
        );
        assert_eq!(config.profile.mysql_url.source, Source::File);
        // The environment wins over the file.
        std::env::set_var("UKMA_MYSQL_URL", "mysql://root@127.0.0.1:33306/other");
        let config = load_with(Some(&project), None);
        assert_eq!(
            config.profile.mysql_url.value,
            "mysql://root@127.0.0.1:33306/other"
        );
        assert_eq!(config.profile.mysql_url.source, Source::Env);
        std::env::remove_var("UKMA_MYSQL_URL");
        std::fs::remove_file(&project).unwrap();
    }

    #[test]
    fn the_neo4j_profile_url_resolves_from_file_and_env() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // The default is empty (no graph add-on stated).
        std::env::remove_var("UKMA_NEO4J_URL");
        let config = load_with(None, None);
        assert_eq!(config.profile.neo4j_url.value, "");
        assert_eq!(config.profile.neo4j_url.source, Source::Default);
        // The file layer fills the add-on URL.
        let project = temp("neo4j-profile");
        write(
            &project,
            r#"{"profile": {"kind": "postgres", "neo4j_url": "http://127.0.0.1:7474"}}"#,
        );
        let config = load_with(Some(&project), None);
        assert_eq!(config.profile.neo4j_url.value, "http://127.0.0.1:7474");
        assert_eq!(config.profile.neo4j_url.source, Source::File);
        // The environment wins over the file.
        std::env::set_var("UKMA_NEO4J_URL", "http://127.0.0.1:17474");
        let config = load_with(Some(&project), None);
        assert_eq!(config.profile.neo4j_url.value, "http://127.0.0.1:17474");
        assert_eq!(config.profile.neo4j_url.source, Source::Env);
        std::env::remove_var("UKMA_NEO4J_URL");
        std::fs::remove_file(&project).unwrap();
    }

    #[test]
    fn the_environment_wins_over_every_layer() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let user = temp("env-win");
        write(&user, r#"{"profile": {"tenant_id": "file-tenant"}}"#);
        std::env::set_var("UKMA_TENANT_ID", "env-tenant");
        let config = load_with(None, Some(&user));
        assert_eq!(config.profile.tenant_id.value, "env-tenant");
        assert_eq!(config.profile.tenant_id.source, Source::Env);
        std::env::remove_var("UKMA_TENANT_ID");
        std::fs::remove_file(&user).unwrap();
    }

    #[test]
    fn a_plaintext_credential_field_is_refused_not_silently_accepted() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let project = temp("credential-refused");
        write(&project, r#"{"llm": {"api_key": "sk-never-stored"}}"#);
        let config = load_with(Some(&project), None);
        // The file is refused and reported; the setting falls back to the
        // default (absent), never to the file.
        assert!(config.llm.base_url.value.is_none());
        assert_eq!(config.report.warnings.len(), 1);
        assert!(config.report.warnings[0].contains("credential"));
        assert!(config.report.warnings[0].contains("refused"));
        std::fs::remove_file(&project).unwrap();
    }

    #[test]
    fn a_malformed_file_is_reported_and_the_layer_is_skipped() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let project = temp("malformed");
        write(&project, "{not json");
        let config = load_with(Some(&project), None);
        assert_eq!(config.report.warnings.len(), 1);
        assert!(config.report.warnings[0].contains("malformed"));
        // The user layer still applies.
        let user = temp("malformed-user");
        write(&user, r#"{"profile": {"tenant_id": "user-tenant"}}"#);
        let config = load_with(Some(&project), Some(&user));
        assert_eq!(config.profile.tenant_id.value, "user-tenant");
        std::fs::remove_file(&project).unwrap();
        std::fs::remove_file(&user).unwrap();
    }

    #[test]
    fn credential_env_reads_the_variable_at_use_time() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let user = temp("credential-env");
        write(
            &user,
            r#"{"llm": {"base_url": "https://x", "model": "m", "api_key_env": "UKMA_TEST_LLM_KEY"}}"#,
        );
        // An unset named variable is an honest "no key", not an error.
        assert_eq!(load_with(None, Some(&user)).llm.resolve_api_key(), None);
        std::env::set_var("UKMA_TEST_LLM_KEY", "value-from-env");
        let config = load_with(None, Some(&user));
        assert_eq!(
            config.llm.resolve_api_key().as_deref(),
            Some("value-from-env")
        );
        std::env::remove_var("UKMA_TEST_LLM_KEY");
        std::fs::remove_file(&user).unwrap();
    }

    #[test]
    fn the_llm_endpoint_resolves_only_when_every_field_is_present() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let user = temp("llm-endpoint");
        write(
            &user,
            r#"{"llm": {"base_url": "https://x", "model": "m", "api_key_env": "UKMA_TEST_LLME_KEY"}}"#,
        );
        // Missing the key: no endpoint (fail-closed "unwired").
        assert_eq!(load_with(None, Some(&user)).llm.resolve_endpoint(), None);
        std::env::set_var("UKMA_TEST_LLME_KEY", "k");
        let endpoint = load_with(None, Some(&user))
            .llm
            .resolve_endpoint()
            .expect("all fields present");
        assert_eq!(
            endpoint,
            (
                "https://x".to_string(),
                "k".to_string(),
                "m".to_string(),
                120
            )
        );
        std::env::remove_var("UKMA_TEST_LLME_KEY");
        std::fs::remove_file(&user).unwrap();
    }

    #[test]
    fn the_encryption_key_resolves_from_the_named_variable() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let user = temp("encryption-key");
        write(
            &user,
            r#"{"encryption": {"key_env": "UKMA_TEST_ENC_KEY", "key_id": "kid-1", "required": true}}"#,
        );
        let config = load_with(None, Some(&user));
        assert!(config.encryption.required.value);
        assert_eq!(config.encryption.required.source, Source::File);
        assert_eq!(config.encryption.key_id.value.as_deref(), Some("kid-1"));
        // Named but unset: an honest error naming the variable, not its value.
        let error = config
            .encryption
            .resolve_key()
            .expect_err("named but unset");
        assert!(error.contains("UKMA_TEST_ENC_KEY"));
        std::env::set_var("UKMA_TEST_ENC_KEY", "the-key");
        let config = load_with(None, Some(&user));
        assert_eq!(
            config.encryption.resolve_key().unwrap().as_deref(),
            Some("the-key")
        );
        std::env::remove_var("UKMA_TEST_ENC_KEY");
        std::fs::remove_file(&user).unwrap();
    }

    #[test]
    fn a_missing_file_is_a_state_not_an_error() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let config = load_with(Some(Path::new("/nonexistent/ukma.json")), None);
        assert!(config
            .report
            .project
            .as_ref()
            .is_some_and(|status| !status.loaded));
        assert!(config.report.is_clean());
    }

    /// Serialize + deserialize round-trip of the file shape.
    #[test]
    fn the_file_shape_round_trips() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let file = UkmaConfigFile {
            llm: Some(LlmFile {
                base_url: Some("https://x".to_string()),
                api_key_env: Some("UKMA_TEST_RT_KEY".to_string()),
                model: Some("m".to_string()),
                timeout_secs: Some(45),
                via_gateway: None,
                gateway_key_env: None,
                gateway_port: None,
            }),
            db: Some(DbFile {
                tenant_id: Some("t".to_string()),
                project_id: None,
                connections: Some(vec![DbConnectionFile {
                    connection_id: None,
                    engine: "sqlite".to_string(),
                    endpoint: "x.db".to_string(),
                    database: String::new(),
                    credential_env: Some("UKMA_TEST_RT_CRED".to_string()),
                }]),
            }),
            ..UkmaConfigFile::default()
        };
        let text = serde_json::to_string_pretty(&file).unwrap();
        let back: UkmaConfigFile = serde_json::from_str(&text).unwrap();
        assert_eq!(
            back.llm.as_ref().and_then(|llm| llm.api_key_env.as_deref()),
            Some("UKMA_TEST_RT_KEY")
        );
        assert_eq!(
            back.db
                .as_ref()
                .and_then(|db| db.connections.as_ref())
                .and_then(|connections| connections.first())
                .and_then(|connection| connection.credential_env.as_deref()),
            Some("UKMA_TEST_RT_CRED")
        );
    }

    #[test]
    fn db_connections_resolve_credentials_the_same_way() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let user = temp("db-cred");
        write(
            &user,
            r#"{"db": {"connections": [{"engine": "postgres", "endpoint": "h:5432", "credential_env": "UKMA_TEST_DB_CRED"}]}}"#,
        );
        let config = load_with(None, Some(&user));
        let connection = &config.db.connections.value[0];
        // A named-but-unset credential is a fail-closed error (naming the
        // variable, never its value), not a silent "no credential".
        let error = connection
            .resolve_credential()
            .expect_err("named but unset");
        assert!(error.contains("UKMA_TEST_DB_CRED"));
        std::env::set_var("UKMA_TEST_DB_CRED", "db-password");
        let config = load_with(None, Some(&user));
        assert_eq!(
            config.db.connections.value[0]
                .resolve_credential()
                .unwrap()
                .as_deref(),
            Some("db-password")
        );
        std::env::remove_var("UKMA_TEST_DB_CRED");
        std::fs::remove_file(&user).unwrap();
    }

    #[test]
    fn a_deprecated_variable_is_reported_when_set() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        std::env::set_var("UKMA_DB_CONFIG", "C:\\nonexistent\\db.json");
        let config = load_with(None, None);
        assert!(config
            .report
            .warnings
            .iter()
            .any(|warning| warning.contains("UKMA_DB_CONFIG")));
        std::env::remove_var("UKMA_DB_CONFIG");
    }

    /// Clear the `[language]` environment overrides (the tests set them).
    fn clear_language_env() {
        for name in [
            "UKMA_CJK_ANALYZER",
            "UKMA_LANGUAGE_FOLDING",
            "UKMA_LANGUAGE_CROSS_LINGUAL_EXPANSION",
            "UKMA_LANGUAGE_DETECTION",
        ] {
            std::env::remove_var(name);
        }
    }

    /// ML-E1: a missing `[language]` section resolves to the documented
    /// defaults — `analyzer = jieba` (ML-B1's shipped default), folding off,
    /// cross-lingual expansion off, detection on — all from `Source::Default`.
    #[test]
    fn the_language_section_defaults_apply_when_unset() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        clear_language_env();
        let config = load_with(None, None);
        assert_eq!(config.language.analyzer.value.as_deref(), Some("jieba"));
        assert_eq!(config.language.analyzer.source, Source::Default);
        assert!(!config.language.folding.value);
        assert_eq!(config.language.folding.source, Source::Default);
        assert!(!config.language.cross_lingual_expansion.value);
        assert!(config.language.detection.value);
    }

    /// ML-E1: the file states the section; the environment overrides it
    /// (the same env>file precedence as every other section). A `[language]`
    /// section without `analyzer` still takes the default `jieba`.
    #[test]
    fn the_language_section_reads_the_file_and_the_env_wins() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        clear_language_env();
        let project = temp("language-file");
        write(
            &project,
            r#"{"language": {"analyzer": "char", "folding": true}}"#,
        );
        let config = load_with(Some(&project), None);
        assert_eq!(config.language.analyzer.value.as_deref(), Some("char"));
        assert_eq!(config.language.analyzer.source, Source::File);
        assert!(config.language.folding.value);
        assert_eq!(config.language.folding.source, Source::File);

        // The environment wins over the file.
        std::env::set_var("UKMA_CJK_ANALYZER", "jieba");
        let config = load_with(Some(&project), None);
        assert_eq!(config.language.analyzer.value.as_deref(), Some("jieba"));
        assert_eq!(config.language.analyzer.source, Source::Env);
        std::env::remove_var("UKMA_CJK_ANALYZER");

        // A section present without the field takes the default jieba.
        write(&project, r#"{"language": {"folding": true}}"#);
        let config = load_with(Some(&project), None);
        assert_eq!(config.language.analyzer.value.as_deref(), Some("jieba"));
        assert_eq!(config.language.analyzer.source, Source::Default);
        std::fs::remove_file(&project).unwrap();
    }

    /// ML-E1: an unrecognised `analyzer` value is **kept** by the config layer
    /// (never coerced to a default); the composition root's attach step
    /// refuses it by name (covered in `ukma-composition`).
    #[test]
    fn an_unrecognised_language_analyzer_value_is_kept_not_coerced() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        clear_language_env();
        let project = temp("language-invalid");
        write(&project, r#"{"language": {"analyzer": "klingon"}}"#);
        let config = load_with(Some(&project), None);
        assert_eq!(config.language.analyzer.value.as_deref(), Some("klingon"));
        assert_eq!(config.language.analyzer.source, Source::File);
        std::fs::remove_file(&project).unwrap();
    }

    /// ML-E1: the `[language]` section round-trips through serialization with
    /// every field preserved (the file format is the contract).
    #[test]
    fn the_language_section_round_trips_through_serialization() {
        let file = UkmaConfigFile {
            language: Some(LanguageFile {
                analyzer: Some("char".into()),
                folding: Some(true),
                cross_lingual_expansion: Some(false),
                detection: Some(true),
            }),
            ..UkmaConfigFile::default()
        };
        let text = serde_json::to_string_pretty(&file).unwrap();
        let back: UkmaConfigFile = serde_json::from_str(&text).unwrap();
        let language = back.language.expect("the section survives");
        assert_eq!(language.analyzer.as_deref(), Some("char"));
        assert_eq!(language.folding, Some(true));
        assert_eq!(language.cross_lingual_expansion, Some(false));
        assert_eq!(language.detection, Some(true));
    }
}
