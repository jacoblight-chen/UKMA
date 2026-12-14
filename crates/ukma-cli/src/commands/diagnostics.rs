//! `ukma statusline` and `ukma doctor`.
//!
//! Two views of the same self-check, for two audiences. `doctor` is a table a
//! human reads to find out what is not wired; `statusline` is the same check
//! collapsed to one line for a terminal status bar or a script. Both run
//! without a live gateway — a doctor that needs the gateway it is trying to
//! diagnose is not a doctor — so the embedded engine is reported from the
//! in-process health, and a remote gateway is only *reported* as configured,
//! not probed, unless `--probe` is passed.
//!
//! The checks are:
//! - **engine** — the embedded gateway is alive (in-process health);
//! - **gateway** — whether a remote gateway is configured (env), and on
//!   `--probe`, whether it answers;
//! - **llm** — whether a model endpoint is configured (env or config file);
//! - **hooks** — which of the ten agent runtimes have an installed hook/MCP;
//! - **embedding** — whether an ONNX embedding model has been provisioned.

use std::fmt::Write as _;
use std::path::Path;

use serde_json::Value;

use super::llm_setup::{llm_config_path, read_llm_config};
use crate::setup::SetupContext;
use crate::Parsed;
use ukma_hooks::HookTarget;

/// The status of one check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Status {
    /// The subsystem is present and configured.
    Ok,
    /// The subsystem is absent or unconfigured (not an error).
    Absent,
    /// The subsystem failed a probe.
    Failed,
}

impl Status {
    fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Absent => "absent",
            Self::Failed => "failed",
        }
    }
}

/// One row of the self-check.
pub(super) struct Check {
    /// The short name, for the statusline.
    pub name: &'static str,
    /// The status.
    pub status: Status,
    /// A one-line detail, for the doctor table.
    pub detail: String,
}

/// Whether a remote gateway is named in the environment.
fn gateway_configured() -> Option<String> {
    std::env::var("UKMA_GATEWAY")
        .ok()
        .filter(|value| !value.trim().is_empty())
}

/// Run the self-check. `probe` gates the only network call (the gateway
/// probe); everything else is a local read.
pub(super) fn run_checks(probe: bool) -> Vec<Check> {
    let mut checks = Vec::new();
    checks.push(engine());
    checks.push(gateway(probe));
    checks.push(llm());
    checks.push(hooks());
    checks.push(embedding());
    checks
}

/// The embedded engine is always present in-process; the health JSON carries
/// its status and the operation count it serves.
fn engine() -> Check {
    let health =
        serde_json::from_str::<Value>(&ukma_mcp::rest::health_json()).unwrap_or(Value::Null);
    let status = health
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("unknown");
    let operations = health
        .get("operations")
        .and_then(Value::as_u64)
        .map(|value| value.to_string())
        .unwrap_or_else(|| "?".to_string());
    Check {
        name: "engine",
        status: if status == "ok" {
            Status::Ok
        } else {
            Status::Failed
        },
        detail: format!("status={status}, operations={operations}"),
    }
}

/// The remote gateway: configured by `UKMA_GATEWAY`. On `probe`, a GET to its
/// `/health` decides ok/failed; otherwise the config presence is all that is
/// reported, because probing is the only network call and it is opt-in.
fn gateway(probe: bool) -> Check {
    let Some(url) = gateway_configured() else {
        return Check {
            name: "gateway",
            status: Status::Absent,
            detail: "no remote gateway configured (embedded engine only)".to_string(),
        };
    };
    if !probe {
        return Check {
            name: "gateway",
            status: Status::Ok,
            detail: format!("configured: {url} (not probed; use --probe)"),
        };
    }
    match probe_gateway(&url) {
        true => Check {
            name: "gateway",
            status: Status::Ok,
            detail: format!("up: {url}"),
        },
        false => Check {
            name: "gateway",
            status: Status::Failed,
            detail: format!("down: {url}"),
        },
    }
}

/// A single GET to the gateway's health endpoint. Any 2xx means up; everything
/// else, including a transport failure, means down.
fn probe_gateway(url: &str) -> bool {
    let base = url.trim_end_matches('/');
    let endpoint = format!("{base}/health");
    match ureq::get(&endpoint).call() {
        Ok(response) => (200..300).contains(&response.status()),
        Err(_) => false,
    }
}

/// The model endpoint: configured by the environment or the config file. The
/// detail names the model but never the key (log hygiene, INV-18 / S11-S01).
fn llm() -> Check {
    let env_set = [
        std::env::var("UKMA_LLM_BASE_URL").is_ok(),
        std::env::var("UKMA_LLM_API_KEY").is_ok(),
        std::env::var("UKMA_LLM_MODEL").is_ok(),
    ]
    .iter()
    .all(|value| *value);
    if env_set {
        let model = std::env::var("UKMA_LLM_MODEL").unwrap_or_default();
        return Check {
            name: "llm",
            status: Status::Ok,
            detail: format!("configured (env): model={model}"),
        };
    }
    let path = llm_config_path();
    match read_llm_config(&path) {
        Some(config) => Check {
            name: "llm",
            status: Status::Ok,
            detail: format!("configured (file): model={}", config.model),
        },
        None => Check {
            name: "llm",
            status: Status::Absent,
            detail: "no model endpoint configured (run `ukma llm-setup`)".to_string(),
        },
    }
}

/// The hooks: which of the ten runtimes have at least one installer-owned file
/// in the current workspace. A runtime counts as installed when any of its
/// files exists, because the installer writes the MCP file even when there is
/// no hook file.
fn hooks() -> Check {
    let mut installed = Vec::new();
    for target in HookTarget::ALL {
        if target.files().iter().any(|path| Path::new(path).exists()) {
            installed.push(target.as_str());
        }
    }
    let count = installed.len();
    Check {
        name: "hooks",
        status: if count > 0 {
            Status::Ok
        } else {
            Status::Absent
        },
        detail: if installed.is_empty() {
            "none installed".to_string()
        } else {
            format!("{}/10: {}", count, installed.join(", "))
        },
    }
}

/// The embedding model: an ONNX model is provisioned when the canonical
/// `onnx_models` directory holds at least one model directory. The directory is
/// `UKMA_ONNX_MODELS_DIR` else `~/.codegraph/onnx_models`.
fn embedding() -> Check {
    let root = std::env::var_os("UKMA_ONNX_MODELS_DIR")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("USERPROFILE")
                .or_else(|| std::env::var_os("HOME"))
                .map(|home| {
                    std::path::PathBuf::from(home)
                        .join(".codegraph")
                        .join("onnx_models")
                })
        });
    let Some(root) = root else {
        return Check {
            name: "embedding",
            status: Status::Absent,
            detail: "no home directory; cannot resolve the model root".to_string(),
        };
    };
    match std::fs::read_dir(&root) {
        Ok(reader) => {
            let count = reader
                .filter_map(|entry| entry.ok())
                .filter(|entry| entry.path().is_dir())
                .count();
            if count == 0 {
                Check {
                    name: "embedding",
                    status: Status::Absent,
                    detail: "no ONNX model provisioned (run `ukma model install <name>`)"
                        .to_string(),
                }
            } else {
                Check {
                    name: "embedding",
                    status: Status::Ok,
                    detail: format!("{count} provisioned model(s)"),
                }
            }
        }
        Err(_) => Check {
            name: "embedding",
            status: Status::Absent,
            detail: "no ONNX model provisioned (run `ukma model install <name>`)".to_string(),
        },
    }
}

/// `ukma doctor` — the self-check as a table.
pub fn doctor(parsed: &Parsed) -> Result<String, crate::CliError> {
    let probe = parsed.probe;
    let checks = run_checks(probe);
    let mut out = String::new();
    let _ = writeln!(&mut out, "{:<12} {:<8} {}", "SUBSYSTEM", "STATUS", "DETAIL");
    for check in &checks {
        let _ = writeln!(
            &mut out,
            "{:<12} {:<8} {}",
            check.name,
            check.status.as_str(),
            check.detail
        );
    }
    let failed = checks
        .iter()
        .filter(|check| check.status == Status::Failed)
        .count();
    let absent = checks
        .iter()
        .filter(|check| check.status == Status::Absent)
        .count();
    let home = SetupContext::resolve(None, None, None)
        .map(|context| context.home.display().to_string())
        .unwrap_or_else(|error| format!("unresolvable ({error})"));
    let _ = writeln!(
        &mut out,
        "\n{failed} failed, {absent} absent. (home: {home})"
    );
    Ok(out)
}

/// `ukma statusline` — the self-check collapsed to one line.
pub fn statusline(parsed: &Parsed) -> Result<String, crate::CliError> {
    let checks = run_checks(parsed.probe);
    let engine = checks
        .iter()
        .find(|check| check.name == "engine")
        .map(|check| check.status.as_str())
        .unwrap_or("unknown");
    let llm = match checks.iter().find(|check| check.name == "llm") {
        Some(check) => check.status.as_str(),
        None => "unknown",
    };
    let hooks = checks
        .iter()
        .find(|check| check.name == "hooks")
        .and_then(|check| check.detail.split_whitespace().next().map(str::to_string))
        .unwrap_or_default();
    let embedding = checks
        .iter()
        .find(|check| check.name == "embedding")
        .map(|check| check.status.as_str())
        .unwrap_or("unknown");
    Ok(format!(
        "ukma v{} | engine:{} | llm:{} | hooks:{} | onnx:{}",
        env!("CARGO_PKG_VERSION"),
        engine,
        llm,
        hooks,
        embedding
    ))
}
