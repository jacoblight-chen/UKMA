//! Model provisioning: `ukma model install|list|status`.
//!
//! Installs models described by the provisioning manifest (embedded by
//! default, overridable with `--manifest <path-or-url>`) into the canonical
//! CodeGraph-compatible locations:
//!
//! * `static` models -> `<root>/static_models/jina-code-static-256`
//!   (`config.json` + `tokenizer.json` + `model.safetensors`)
//! * `onnx`   models -> `<root>/onnx_models/<name>`
//!   (`model.onnx` + `tokenizer.json` + `LICENSE` + a `model.json` ledger)
//!
//! where `<root>` is `--install-dir`, else `~/.codegraph`.
//!
//! Integrity: every file is verified against a pinned `sha256`. A network
//! install **fails closed** when the primary artifact has no pinned digest
//! (refusing to download bytes nobody has certified). The fully supported
//! offline path is `ukma model install <name> --from <dir>`, where the
//! operator stages the files (and optionally pins a digest with `--sha256`).
//! The `LICENSE` file is always written from the embedded license text
//! (Apache-2.0 or MIT) so the license that ships is the exact license,
//! independent of the source.
//!
//! This is CLI-side orchestration only: it never declares an operation, a
//! scope or an error code, and does not touch the wire-level API (ADR-021).
//! The 65-operation registry and its schemas are unchanged.

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{now_rfc3339, SetupContext, SetupError};

/// The embedded Apache-2.0 license text, written verbatim for any model whose
/// license is Apache-2.0 (so the shipped license is exact, not a copy of the
/// upstream file).
const APACHE_2_0: &str = include_str!("../../../../models/licenses/APACHE-2.0.txt");

/// The embedded MIT license text, written verbatim for any model whose
/// license is MIT (several BAAI models declare `license: mit` on the model
/// card but ship no LICENSE file upstream; the embedded text is exact).
const MIT_LICENSE: &str = include_str!("../../../../models/licenses/MIT.txt");

/// The embedded default provisioning manifest (the repo `models/manifest.json`).
const DEFAULT_MANIFEST: &str = include_str!("../../../../models/manifest.json");

/// The canonical static-model directory name (must match
/// `embedding_engine::static_model::DEFAULT_STATIC_MODEL_NAME`).
const DEFAULT_STATIC_MODEL_NAME: &str = "jina-code-static-256";

/// The model kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelKind {
    /// An ONNX Runtime model (`model.onnx`).
    Onnx,
    /// A static lookup-table model (`model.safetensors`).
    Static,
    /// A small ONNX scoring model (FC-C1: the 22-d folding MLP,
    /// `model.onnx`, no tokenizer — it consumes a fixed-order feature vector,
    /// not text).
    Scorer,
}

impl ModelKind {
    fn as_str(self) -> &'static str {
        match self {
            ModelKind::Onnx => "onnx",
            ModelKind::Static => "static",
            ModelKind::Scorer => "scorer",
        }
    }
    fn parse(value: &str) -> Option<Self> {
        match value {
            "onnx" => Some(ModelKind::Onnx),
            "static" => Some(ModelKind::Static),
            "scorer" => Some(ModelKind::Scorer),
            _ => None,
        }
    }
}

/// A file a model install provisions.
#[derive(Deserialize)]
pub struct ModelFile {
    /// The file name inside the model directory (e.g. `model.onnx`).
    pub name: String,
    /// The source URL (network path); empty for files that must be staged.
    #[serde(default)]
    pub url: String,
    /// The pinned `sha256` (lowercase hex); empty = not pinned (fail closed).
    #[serde(default)]
    pub sha256: String,
}

/// The license a model ships under.
#[derive(Deserialize)]
pub struct ModelLicense {
    /// The SPDX identifier (e.g. `Apache-2.0`).
    pub name: String,
    /// The license file name (e.g. `LICENSE`).
    pub file: String,
}

/// One installable model.
#[derive(Deserialize)]
pub struct ModelEntry {
    /// The `ukma model install <name>` key (e.g. `bge-m3-int8`).
    pub name: String,
    /// A human description.
    #[serde(default)]
    pub display: Option<String>,
    /// The model kind.
    kind: String,
    /// The registry / embedder profile id.
    pub profile_id: String,
    /// The vector dimension.
    pub dimension: usize,
    /// The pooling mode (ONNX only, e.g. `mean`).
    #[serde(default)]
    pub pooling: Option<String>,
    /// The context window (ONNX only).
    #[serde(default)]
    pub max_len: Option<usize>,
    /// The upstream source (e.g. the Hugging Face repo).
    #[serde(default)]
    pub source: Option<String>,
    /// The license.
    #[serde(default)]
    pub license: Option<ModelLicense>,
    /// A free-form note (e.g. why the weights are not natively ONNX).
    #[serde(default)]
    pub note: Option<String>,
    /// The files to provision.
    pub files: Vec<ModelFile>,
}

impl ModelEntry {
    fn kind(&self) -> Option<ModelKind> {
        ModelKind::parse(&self.kind)
    }
}

/// The provisioning manifest.
#[derive(Deserialize)]
pub struct ModelManifest {
    /// The manifest format version.
    pub version: String,
    /// A human description.
    #[serde(default)]
    pub description: Option<String>,
    /// The installable models.
    pub models: Vec<ModelEntry>,
}

/// The on-disk ledger a `model install` writes next to the model files.
#[derive(Serialize, Deserialize)]
struct ModelLedger {
    name: String,
    kind: String,
    profile_id: String,
    dimension: usize,
    pooling: Option<String>,
    max_len: Option<usize>,
    source: Option<String>,
    license: Option<String>,
    installed_at: String,
    files: Vec<LedgerFile>,
}

#[derive(Serialize, Deserialize)]
struct LedgerFile {
    name: String,
    bytes: u64,
    /// The actual `sha256` of the installed file (lowercase hex).
    sha256: String,
    /// Whether the digest matched a pinned expectation.
    verified: bool,
}

/// The parameters a `model` command acts on.
#[derive(Default)]
pub struct ModelRequest {
    /// The model name (`install` / `status`).
    pub name: Option<String>,
    /// `--from <dir>`: install from a locally staged directory.
    pub from: Option<PathBuf>,
    /// `--sha256 <hex>`: pin the primary artifact's digest.
    pub sha256: Option<String>,
    /// `--manifest <path-or-url>`: override the embedded manifest.
    pub manifest: Option<String>,
    /// `--install-dir <dir>`: the model root (else `~/.codegraph`).
    pub install_dir: Option<PathBuf>,
    /// `--dry-run`: report what would be written without writing.
    pub dry_run: bool,
}

/// `ukma model install <name> [--from <dir>] [--sha256 <hex>]`.
pub fn install(ctx: &SetupContext, req: &ModelRequest) -> Result<String, SetupError> {
    let name = req.name.as_deref().ok_or_else(|| {
        SetupError::Missing("`ukma model install` needs a model name (e.g. `bge-m3-int8`)".into())
    })?;
    let manifest = load_manifest(req.manifest.as_deref())?;
    let entry = manifest
        .models
        .iter()
        .find(|entry| entry.name == name)
        .ok_or_else(|| SetupError::Missing(format!("`{name}` is not in the model manifest")))?;
    let kind = entry.kind().ok_or_else(|| SetupError::Config {
        path: PathBuf::from("manifest"),
        detail: format!("`{name}` has an unknown kind `{}`", entry.kind),
    })?;
    let root = models_root(ctx, req);
    let dir = target_dir(&root, kind, &entry.name);
    let primary = primary_file(&entry.files);

    let mut results: Vec<(String, u64, String, bool)> = Vec::new();
    for file in &entry.files {
        let is_primary = file.name == primary;
        let expected = if is_primary {
            req.sha256.clone().unwrap_or_else(|| file.sha256.clone())
        } else {
            file.sha256.clone()
        };
        // The license always ships from the embedded, exact text (Apache-2.0
        // or MIT) on every path, so the license that ships never depends on
        // a upstream file that may not exist.
        if is_license_file(file, &entry.license) {
            if let Some(text) = embedded_license(&entry.license) {
                let bytes = text.as_bytes().to_vec();
                if !req.dry_run {
                    std::fs::create_dir_all(&dir)
                        .map_err(|e| super::io_error("create", &dir, &e))?;
                    std::fs::write(dir.join(&file.name), &bytes)
                        .map_err(|e| super::io_error("write", &dir, &e))?;
                }
                results.push((
                    file.name.clone(),
                    bytes.len() as u64,
                    sha256_hex(&bytes),
                    false,
                ));
                continue;
            }
        }
        let (bytes, verified) = if let Some(from) = &req.from {
            let src = from.join(&file.name);
            if !src.exists() {
                return Err(SetupError::Missing(format!(
                    "`{}` is not in the staged directory {}",
                    file.name,
                    from.display()
                )));
            } else {
                let bytes = std::fs::read(&src).map_err(|e| super::io_error("read", &src, &e))?;
                if expected.trim().is_empty() {
                    // Staged without a pinned digest: copied, unverified.
                    (bytes, false)
                } else {
                    verify(&bytes, &expected, &file.name)?;
                    (bytes, true)
                }
            }
        } else {
            if file.url.trim().is_empty() {
                return Err(SetupError::Missing(format!(
                    "`{}` has no source URL; stage the file and use `--from <dir>`",
                    file.name
                )));
            }
            if expected.trim().is_empty() {
                // Fail closed: no download without a pinned digest.
                return Err(SetupError::Integrity(format!(
                    "refusing to download `{}` without a pinned sha256; pin it in the manifest or pass `--sha256`",
                    file.name
                )));
            }
            let bytes = fetch_bytes(&file.url)?;
            verify(&bytes, &expected, &file.name)?;
            (bytes, true)
        };
        if !req.dry_run {
            std::fs::create_dir_all(&dir).map_err(|e| super::io_error("create", &dir, &e))?;
            let dest = dir.join(&file.name);
            std::fs::write(&dest, &bytes).map_err(|e| super::io_error("write", &dest, &e))?;
        }
        results.push((
            file.name.clone(),
            bytes.len() as u64,
            sha256_hex(&bytes),
            verified,
        ));
    }

    if !req.dry_run {
        write_ledger(&dir, entry, &results)?;
    }
    Ok(render_install(entry, kind, &dir, &results, req.dry_run))
}

/// `ukma model list` — which manifest models are installed under the root.
pub fn list(ctx: &SetupContext, req: &ModelRequest) -> Result<String, SetupError> {
    let manifest = load_manifest(req.manifest.as_deref())?;
    let root = models_root(ctx, req);
    let mut out = String::from("model                        kind    status\n");
    for entry in &manifest.models {
        let kind = entry.kind();
        let dir = match kind {
            Some(kind) => target_dir(&root, kind, &entry.name),
            None => continue,
        };
        let installed = dir.join("model.json").exists();
        out.push_str(&format!(
            "{:<28} {:<7} {}\n",
            entry.name,
            kind.map(|k| k.as_str()).unwrap_or("?"),
            if installed {
                "installed"
            } else {
                "not installed"
            }
        ));
    }
    out.push_str(&format!("\nmodel root: {}", root.display()));
    Ok(out)
}

/// `ukma model status <name>` — the ledger for an installed model.
pub fn status(ctx: &SetupContext, req: &ModelRequest) -> Result<String, SetupError> {
    let name = req
        .name
        .as_deref()
        .ok_or_else(|| SetupError::Missing("`ukma model status` needs a model name".into()))?;
    let manifest = load_manifest(req.manifest.as_deref())?;
    let entry = manifest
        .models
        .iter()
        .find(|entry| entry.name == name)
        .ok_or_else(|| SetupError::Missing(format!("`{name}` is not in the model manifest")))?;
    let kind = entry.kind().ok_or_else(|| SetupError::Config {
        path: PathBuf::from("manifest"),
        detail: format!("`{name}` has an unknown kind `{}`", entry.kind),
    })?;
    let root = models_root(ctx, req);
    let dir = target_dir(&root, kind, &entry.name);
    let ledger_path = dir.join("model.json");
    if !ledger_path.exists() {
        return Ok(format!(
            "`{name}`: not installed (canonical directory {})",
            dir.display()
        ));
    }
    let raw = std::fs::read_to_string(&ledger_path)
        .map_err(|e| super::io_error("read", &ledger_path, &e))?;
    let ledger: ModelLedger = serde_json::from_str(&raw).map_err(|e| SetupError::Config {
        path: ledger_path.clone(),
        detail: e.to_string(),
    })?;
    let mut out = String::new();
    out.push_str(&format!("model     {}\n", ledger.name));
    out.push_str(&format!("kind      {}\n", ledger.kind));
    out.push_str(&format!("profile   {}\n", ledger.profile_id));
    out.push_str(&format!("dimension {}\n", ledger.dimension));
    if let Some(pooling) = &ledger.pooling {
        out.push_str(&format!("pooling   {pooling}\n"));
    }
    if let Some(max_len) = ledger.max_len {
        out.push_str(&format!("max_len   {max_len}\n"));
    }
    if let Some(source) = &ledger.source {
        out.push_str(&format!("source    {source}\n"));
    }
    if let Some(license) = &ledger.license {
        out.push_str(&format!("license   {license}\n"));
    }
    out.push_str(&format!("installed {}\n", ledger.installed_at));
    for file in &ledger.files {
        out.push_str(&format!(
            "  {:<16} {:>10} bytes  sha256 {}  {}\n",
            file.name,
            file.bytes,
            file.sha256,
            if file.verified {
                "verified"
            } else {
                "unverified"
            }
        ));
    }
    out.push_str(&format!("\ndirectory {}", dir.display()));
    Ok(out)
}

// ---- helpers --------------------------------------------------------------

/// The model root: `--install-dir`, else `~/.codegraph`.
fn models_root(ctx: &SetupContext, req: &ModelRequest) -> PathBuf {
    req.install_dir
        .clone()
        .unwrap_or_else(|| ctx.home.join(".codegraph"))
}

/// The canonical install directory for a model.
fn target_dir(root: &Path, kind: ModelKind, name: &str) -> PathBuf {
    match kind {
        ModelKind::Static => root.join("static_models").join(DEFAULT_STATIC_MODEL_NAME),
        ModelKind::Onnx => root.join("onnx_models").join(name),
        // FC-C1: scorer models get their own root — the runtime auto-resolve
        // for embedding sessions (`resolve_onnx_model_dir`) must never pick a
        // scorer graph up as an embedder.
        ModelKind::Scorer => root.join("scorer_models").join(name),
    }
}

/// The primary (weight) file of a model.
fn primary_file(files: &[ModelFile]) -> String {
    files
        .iter()
        .find(|file| file.name.ends_with(".onnx") || file.name.ends_with(".safetensors"))
        .map(|file| file.name.clone())
        .unwrap_or_else(|| {
            files
                .first()
                .map(|file| file.name.clone())
                .unwrap_or_default()
        })
}

/// Whether a file is the model's license file.
fn is_license_file(file: &ModelFile, license: &Option<ModelLicense>) -> bool {
    matches!(license, Some(license) if license.file == file.name)
}

/// The embedded license text for a model license, when this build embeds it.
///
/// Returns `None` for licenses this build does not embed: those models must
/// stage their LICENSE file themselves (`--from <dir>`).
fn embedded_license(license: &Option<ModelLicense>) -> Option<&'static str> {
    let name = license.as_ref()?.name.as_str();
    if name.eq_ignore_ascii_case("Apache-2.0") {
        Some(APACHE_2_0)
    } else if name.eq_ignore_ascii_case("MIT") {
        Some(MIT_LICENSE)
    } else {
        None
    }
}

/// Load the manifest (embedded, a local file, or a URL).
fn load_manifest(source: Option<&str>) -> Result<ModelManifest, SetupError> {
    let raw = match source {
        Some(value) if value.starts_with("http://") || value.starts_with("https://") => {
            String::from_utf8(fetch_bytes(value)?).map_err(|e| SetupError::Config {
                path: PathBuf::from(value),
                detail: e.to_string(),
            })?
        }
        Some(value) => {
            let path = PathBuf::from(value);
            std::fs::read_to_string(&path).map_err(|e| super::io_error("read", &path, &e))?
        }
        None => DEFAULT_MANIFEST.to_string(),
    };
    serde_json::from_str(&raw).map_err(|e| SetupError::Config {
        path: PathBuf::from(source.unwrap_or("embedded manifest")),
        detail: e.to_string(),
    })
}

/// Verify `bytes` against a pinned digest (no-op for an empty digest).
fn verify(bytes: &[u8], expected: &str, label: &str) -> Result<(), SetupError> {
    let expected = expected.trim().to_ascii_lowercase();
    if expected.is_empty() {
        return Ok(());
    }
    let actual = sha256_hex(bytes);
    if actual != expected {
        return Err(SetupError::Integrity(format!(
            "{label}: sha256 mismatch (expected {expected}, got {actual})"
        )));
    }
    Ok(())
}

/// The lowercase-hex `sha256` of a buffer.
fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// Fetch a URL with the shared `ureq` agent (mirrors `setup::upgrade::fetch`).
fn fetch_bytes(url: &str) -> Result<Vec<u8>, SetupError> {
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout(Duration::from_secs(300))
        .user_agent(&format!("ukma-cli/{}", env!("CARGO_PKG_VERSION")))
        .build();
    match agent.get(url).call() {
        Ok(response) => {
            let mut bytes = Vec::new();
            response
                .into_reader()
                .read_to_end(&mut bytes)
                .map_err(|e| SetupError::Network(format!("reading {url} failed: {e}")))?;
            Ok(bytes)
        }
        Err(ureq::Error::Status(status, _)) => Err(SetupError::Network(format!(
            "downloading {url} failed: HTTP {status}"
        ))),
        Err(ureq::Error::Transport(transport)) => Err(SetupError::Network(format!(
            "downloading {url} failed: {transport}"
        ))),
    }
}

/// Write the `model.json` ledger next to the installed files.
fn write_ledger(
    dir: &Path,
    entry: &ModelEntry,
    results: &[(String, u64, String, bool)],
) -> Result<(), SetupError> {
    let ledger = ModelLedger {
        name: entry.name.clone(),
        kind: entry
            .kind()
            .map(|k| k.as_str().to_string())
            .unwrap_or_default(),
        profile_id: entry.profile_id.clone(),
        dimension: entry.dimension,
        pooling: entry.pooling.clone(),
        max_len: entry.max_len,
        source: entry.source.clone(),
        license: entry.license.as_ref().map(|license| license.name.clone()),
        installed_at: now_rfc3339(),
        files: results
            .iter()
            .map(|(name, bytes, sha256, verified)| LedgerFile {
                name: name.clone(),
                bytes: *bytes,
                sha256: sha256.clone(),
                verified: *verified,
            })
            .collect(),
    };
    let path = dir.join("model.json");
    std::fs::write(
        &path,
        serde_json::to_string_pretty(&ledger).unwrap_or_default(),
    )
    .map_err(|e| super::io_error("write", &path, &e))?;
    Ok(())
}

/// Render the `install` report.
fn render_install(
    entry: &ModelEntry,
    kind: ModelKind,
    dir: &Path,
    results: &[(String, u64, String, bool)],
    dry_run: bool,
) -> String {
    let mut out = String::new();
    out.push_str(&format!("{} ({}):\n", entry.name, kind.as_str()));
    for (name, bytes, sha256, verified) in results {
        out.push_str(&format!(
            "  {:<16} {:>10} bytes  sha256 {}  {}\n",
            name,
            bytes,
            sha256,
            if *verified { "verified" } else { "unverified" }
        ));
    }
    if let Some(license) = &entry.license {
        out.push_str(&format!("license   {}\n", license.name));
    }
    if let Some(source) = &entry.source {
        out.push_str(&format!("source    {source}\n"));
    }
    if dry_run {
        out.push_str(&format!(
            "\ndry-run: nothing written (target {})",
            dir.display()
        ));
    } else {
        out.push_str(&format!("\ninstalled {}", dir.display()));
        if kind == ModelKind::Onnx {
            out.push_str("\nnext: run with `--embedding-model bge-m3-int8` (or set UKMA_ONNX_MODEL_PATH); the runtime auto-resolves this directory.");
        } else {
            out.push_str(
                "\nnext: run with `--embedding-model static` (or set CODEGRAPH_STATIC_MODEL).",
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(root: &Path) -> SetupContext {
        SetupContext {
            home: root.to_path_buf(),
            cwd: root.to_path_buf(),
            binary: root.join("ukma"),
        }
    }

    const TEST_MANIFEST: &str = r#"{
        "version": "1",
        "models": [
            {
                "name": "onnx-test",
                "display": "test onnx",
                "kind": "onnx",
                "profile_id": "onnx-test-1024",
                "dimension": 1024,
                "pooling": "mean",
                "max_len": 8192,
                "source": "https://example.com",
                "license": { "name": "Apache-2.0", "file": "LICENSE" },
                "files": [
                    { "name": "model.onnx", "url": "", "sha256": "" },
                    { "name": "tokenizer.json", "url": "", "sha256": "" }
                ]
            },
            {
                "name": "unpinned",
                "kind": "onnx",
                "profile_id": "unpinned",
                "dimension": 1,
                "files": [
                    { "name": "model.onnx", "url": "https://example.com/model.onnx", "sha256": "" }
                ]
            }
        ]
    }"#;

    /// A pinned manifest (primary `model.onnx` digest = sha256 of the staged
    /// bytes) for the offline `--from` path.
    fn pinned_manifest(dir: &Path) -> String {
        let onnx = std::fs::read(dir.join("model.onnx")).unwrap();
        let onnx_hex = sha256_hex(&onnx);
        format!(
            r#"{{
            "version": "1",
            "models": [
                {{
                    "name": "onnx-test",
                    "kind": "onnx",
                    "profile_id": "onnx-test-1024",
                    "dimension": 1024,
                    "pooling": "mean",
                    "max_len": 8192,
                    "license": {{ "name": "Apache-2.0", "file": "LICENSE" }},
                    "files": [
                        {{ "name": "model.onnx", "url": "", "sha256": "{onnx_hex}" }},
                        {{ "name": "tokenizer.json", "url": "", "sha256": "" }},
                        {{ "name": "LICENSE", "url": "", "sha256": "" }}
                    ]
                }}
            ]
        }}"#
        )
    }

    fn stage_model(dir: &Path) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("model.onnx"), b"onnx-bytes").unwrap();
        std::fs::write(dir.join("tokenizer.json"), b"{}").unwrap();
    }

    #[test]
    fn offline_install_from_dir_verifies_and_writes_ledger() {
        let tmp = tempdir();
        let stage = tmp.join("stage");
        stage_model(&stage);
        let manifest = tmp.join("manifest.json");
        std::fs::write(&manifest, pinned_manifest(&stage)).unwrap();

        let ctx = ctx(&tmp);
        let req = ModelRequest {
            name: Some("onnx-test".to_string()),
            from: Some(stage.clone()),
            sha256: None,
            manifest: Some(manifest.display().to_string()),
            install_dir: Some(tmp.join("root")),
            dry_run: false,
        };
        let out = install(&ctx, &req).unwrap();
        assert!(out.contains("verified"), "{out}");
        let dest = tmp.join("root").join("onnx_models").join("onnx-test");
        assert!(dest.join("model.onnx").exists());
        assert!(dest.join("tokenizer.json").exists());
        assert!(dest.join("model.json").exists());
        // The license is written from the embedded Apache-2.0 text.
        assert!(dest.join("LICENSE").exists());
        let license = std::fs::read_to_string(dest.join("LICENSE")).unwrap();
        assert!(license.contains("Apache License"));
    }

    #[test]
    fn offline_install_mismatched_digest_is_integrity_error() {
        let tmp = tempdir();
        let stage = tmp.join("stage");
        stage_model(&stage);
        let manifest = tmp.join("manifest.json");
        // Pin a wrong digest for the primary file.
        std::fs::write(
            &manifest,
            r#"{ "version": "1", "models": [ { "name": "onnx-test", "kind": "onnx", "profile_id": "p", "dimension": 1, "files": [ { "name": "model.onnx", "url": "", "sha256": "deadbeef" }, { "name": "tokenizer.json", "url": "", "sha256": "" } ] } ] }"#,
        )
        .unwrap();

        let ctx = ctx(&tmp);
        let req = ModelRequest {
            name: Some("onnx-test".to_string()),
            from: Some(stage.clone()),
            sha256: None,
            manifest: Some(manifest.display().to_string()),
            install_dir: Some(tmp.join("root")),
            dry_run: false,
        };
        let err = install(&ctx, &req).unwrap_err();
        assert!(
            matches!(err, SetupError::Integrity(_)),
            "expected Integrity, got {err:?}"
        );
    }

    #[test]
    fn the_embedded_manifest_pins_the_bge_m3_conversion_and_lists_the_reranker() {
        let manifest: ModelManifest =
            serde_json::from_str(DEFAULT_MANIFEST).expect("the embedded manifest parses");
        let bge = manifest
            .models
            .iter()
            .find(|m| m.name == "bge-m3-int8")
            .expect("bge-m3-int8 entry");
        let model = bge
            .files
            .iter()
            .find(|f| f.name == "model.onnx")
            .expect("model.onnx");
        // The network path must be live: a pinned digest with a source URL is
        // exactly what un-fail-closes it. The digest was verified against the
        // artifact's actual bytes on 2026-12-27.
        assert_eq!(
            model.sha256.len(),
            64,
            "the primary artifact must be pinned"
        );
        assert!(
            !model.url.is_empty(),
            "the pinned artifact needs a source URL"
        );
        assert_eq!(
            bge.license.as_ref().expect("license").name,
            "MIT",
            "BAAI/bge-m3 is MIT-licensed; the manifest must not overstate it"
        );

        let reranker = manifest
            .models
            .iter()
            .find(|m| m.name == "bge-reranker-v2-m3")
            .expect("reranker entry");
        // The ledger key must match
        // `embedding_engine::reranker::RerankerModel::BGE_RERANKER_V2_M3`
        // (that constant is pinned by the reranker registry test). The weights
        // digest certifies the operator's OWN FP16 monolith conversion from the
        // upstream PyTorch weights (2026-12-27); there is no upstream or
        // third-party URL for those bytes, so the URL stays empty and the
        // network path remains fail-closed — installation is `--from` only.
        assert_eq!(reranker.profile_id, "bge-reranker-v2-m3");
        let weights = reranker
            .files
            .iter()
            .find(|f| f.name == "model.onnx")
            .expect("weights file");
        assert_eq!(
            weights.sha256.len(),
            64,
            "the self-converted weights must be pinned"
        );
        assert!(
            weights.url.is_empty(),
            "self-converted bytes have no canonical URL; keep the network path fail-closed"
        );
        let tokenizer = reranker
            .files
            .iter()
            .find(|f| f.name == "tokenizer.json")
            .expect("tokenizer file");
        assert_eq!(
            tokenizer.sha256.len(),
            64,
            "the upstream tokenizer.json is pinned"
        );
    }

    #[test]
    fn the_folding_mlp_entry_pins_the_operator_training_bytes_and_stays_offline() {
        // FC-C1: the manifest pins the digest of the operator's OWN training
        // run (the reproducible pipeline's 2026-12-27 artifact; the manifest
        // note declares the provenance — self-converted bytes, not
        // third-party certified). The URL stays empty: there is no upstream
        // or third-party source for these bytes, so the network path fails
        // closed and installation remains an explicit offline `--from <dir>`
        // verified against the pinned digest.
        let manifest: ModelManifest =
            serde_json::from_str(DEFAULT_MANIFEST).expect("the embedded manifest parses");
        let mlp = manifest
            .models
            .iter()
            .find(|m| m.name == "folding-mlp")
            .expect("folding-mlp entry");
        assert_eq!(
            mlp.kind, "scorer",
            "the scorer kind distinguishes it from embedders"
        );
        assert_eq!(mlp.dimension, 22, "the §22.2 fixed feature count");
        let weights = mlp
            .files
            .iter()
            .find(|f| f.name == "model.onnx")
            .expect("weights file");
        assert!(
            weights.url.is_empty(),
            "no upstream bytes exist for this graph"
        );
        assert_eq!(
            weights.sha256.len(),
            64,
            "the operator training artifact must be pinned by digest"
        );
        // The kind parses and routes to its own root, never into the embedder
        // auto-resolve directory.
        assert_eq!(mlp.kind(), Some(ModelKind::Scorer));
        let dir = target_dir(Path::new("root"), ModelKind::Scorer, "folding-mlp");
        assert_eq!(
            dir,
            Path::new("root").join("scorer_models").join("folding-mlp")
        );
    }

    #[test]
    fn the_mit_license_ships_from_the_embedded_text_when_upstream_has_no_file() {
        // BAAI models declare MIT on the model card but ship no LICENSE file;
        // the installer must still write the exact embedded MIT text.
        let tmp = tempdir();
        let stage = tmp.join("stage");
        stage_model(&stage);
        let manifest = tmp.join("manifest.json");
        std::fs::write(
            &manifest,
            r#"{ "version": "1", "models": [ { "name": "mit-test", "kind": "onnx", "profile_id": "p", "dimension": 1, "license": { "name": "MIT", "file": "LICENSE" }, "files": [ { "name": "model.onnx", "url": "", "sha256": "" }, { "name": "LICENSE", "url": "", "sha256": "" } ] } ] }"#,
        )
        .unwrap();
        let ctx = ctx(&tmp);
        let req = ModelRequest {
            name: Some("mit-test".to_string()),
            from: Some(stage),
            sha256: None,
            manifest: Some(manifest.display().to_string()),
            install_dir: Some(tmp.join("root")),
            dry_run: false,
        };
        install(&ctx, &req).unwrap();
        let license = std::fs::read_to_string(
            tmp.join("root")
                .join("onnx_models")
                .join("mit-test")
                .join("LICENSE"),
        )
        .unwrap();
        assert!(license.contains("MIT License"), "{license}");
    }

    #[test]
    fn network_install_without_pinned_digest_fails_closed() {
        let tmp = tempdir();
        let manifest = tmp.join("manifest.json");
        std::fs::write(&manifest, TEST_MANIFEST).unwrap();

        let ctx = ctx(&tmp);
        let req = ModelRequest {
            name: Some("unpinned".to_string()),
            from: None,
            sha256: None,
            manifest: Some(manifest.display().to_string()),
            install_dir: Some(tmp.join("root")),
            dry_run: false,
        };
        let err = install(&ctx, &req).unwrap_err();
        assert!(
            matches!(err, SetupError::Integrity(_)),
            "expected a fail-closed Integrity, got {err:?}"
        );
    }

    #[test]
    fn unknown_model_name_is_honest_error() {
        let tmp = tempdir();
        let manifest = tmp.join("manifest.json");
        std::fs::write(&manifest, TEST_MANIFEST).unwrap();

        let ctx = ctx(&tmp);
        let req = ModelRequest {
            name: Some("nope".to_string()),
            from: None,
            sha256: None,
            manifest: Some(manifest.display().to_string()),
            install_dir: Some(tmp.join("root")),
            dry_run: false,
        };
        let err = install(&ctx, &req).unwrap_err();
        assert!(matches!(err, SetupError::Missing(_)), "got {err:?}");
    }

    #[test]
    fn list_reports_not_installed_honestly() {
        let tmp = tempdir();
        let manifest = tmp.join("manifest.json");
        std::fs::write(&manifest, TEST_MANIFEST).unwrap();

        let ctx = ctx(&tmp);
        let req = ModelRequest {
            name: None,
            from: None,
            sha256: None,
            manifest: Some(manifest.display().to_string()),
            install_dir: Some(tmp.join("root")),
            dry_run: false,
        };
        let out = list(&ctx, &req).unwrap();
        assert!(out.contains("not installed"), "{out}");
        assert!(!out.contains("installed\nonnx"), "{out}");
    }

    #[test]
    fn status_is_not_installed_before_install() {
        let tmp = tempdir();
        let manifest = tmp.join("manifest.json");
        std::fs::write(&manifest, TEST_MANIFEST).unwrap();

        let ctx = ctx(&tmp);
        let req = ModelRequest {
            name: Some("onnx-test".to_string()),
            from: None,
            sha256: None,
            manifest: Some(manifest.display().to_string()),
            install_dir: Some(tmp.join("root")),
            dry_run: false,
        };
        let out = status(&ctx, &req).unwrap();
        assert!(out.contains("not installed"), "{out}");
    }

    fn tempdir() -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("ukma-model-{}-{}", std::process::id(), uuid()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn uuid() -> String {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        format!("{nanos:x}")
    }
}
