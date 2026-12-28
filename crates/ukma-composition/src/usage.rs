//! LLM usage audit (S11-S01, ADR-090 follow-on).
//!
//! A best-effort, append-only JSONL audit of model calls. Each entry records
//! the operation, provider, model, token counts, and wall-time latency. The
//! log is the source of truth for "how many tokens were spent and on what";
//! a thin exporter can expose it to Prometheus (the retired `docs/grafana`
//! example visualized exactly these counters; git history).
//!
//! Log hygiene (INV-18): the record carries no credential field — the API key
//! is structurally absent, so it can never leak into the log.
//!
//! The audit never fails the calling model path: a write that cannot be
//! performed is reported (`record` returns `false`) and is otherwise ignored.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The flag that disables the audit (any of `0` / `off` / `false` / `no`).
pub const ENV_USAGE_AUDIT: &str = "UKMA_USAGE_AUDIT";
/// The variable naming the JSONL log file.
pub const ENV_USAGE_LOG: &str = "UKMA_USAGE_LOG";
/// The default file name under `~/.ukma/`.
pub const DEFAULT_USAGE_FILE: &str = "usage.jsonl";

/// A single model-call record.
#[derive(Clone)]
pub struct UsageEntry {
    /// Milliseconds since the Unix epoch.
    pub ts_ms: u128,
    /// What the call was for (e.g. `extraction`, `chat_stream`, `planning`).
    pub operation: String,
    /// The provider id, when known.
    pub provider: Option<String>,
    /// The model name, when known.
    pub model: Option<String>,
    /// Prompt tokens reported by the provider.
    pub prompt_tokens: Option<u64>,
    /// Completion tokens reported by the provider.
    pub completion_tokens: Option<u64>,
    /// Wall time of the call in milliseconds.
    pub latency_ms: u128,
}

impl UsageEntry {
    /// A record with only the operation and latency set.
    pub fn new(operation: impl Into<String>, latency_ms: u128) -> Self {
        Self {
            ts_ms: now_ms(),
            operation: operation.into(),
            provider: None,
            model: None,
            prompt_tokens: None,
            completion_tokens: None,
            latency_ms,
        }
    }

    /// Attach the provider id.
    pub fn with_provider(mut self, provider: impl Into<String>) -> Self {
        self.provider = Some(provider.into());
        self
    }

    /// Attach the model name.
    pub fn with_model(mut self, model: impl Into<String>) -> Self {
        self.model = Some(model.into());
        self
    }

    /// Attach the token counts (either or both may be absent).
    pub fn with_tokens(mut self, prompt: Option<u64>, completion: Option<u64>) -> Self {
        self.prompt_tokens = prompt;
        self.completion_tokens = completion;
        self
    }

    /// Prompt + completion, or `None` when either side is absent.
    pub fn total_tokens(&self) -> Option<u64> {
        match (self.prompt_tokens, self.completion_tokens) {
            (Some(prompt), Some(completion)) => Some(prompt.saturating_add(completion)),
            _ => None,
        }
    }

    /// The JSONL line for this record. Structurally free of any credential.
    pub fn to_json_line(&self) -> String {
        serde_json::json!({
            "ts_ms": self.ts_ms,
            "operation": self.operation,
            "provider": self.provider,
            "model": self.model,
            "prompt_tokens": self.prompt_tokens,
            "completion_tokens": self.completion_tokens,
            "total_tokens": self.total_tokens(),
            "latency_ms": self.latency_ms,
        })
        .to_string()
    }
}

/// An append-only JSONL writer, thread-safe. Best-effort: a failed write is
/// reported (`false`) and never fails the calling model path.
pub struct UsageRecorder {
    path: PathBuf,
    lock: Mutex<()>,
}

impl UsageRecorder {
    /// A recorder that appends to the given file (created, with its parent
    /// directory, on first write).
    pub fn for_path(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            lock: Mutex::new(()),
        }
    }

    /// Resolve a recorder from the environment, or `None` when the audit is
    /// disabled or no path can be resolved. Never fails.
    pub fn from_env() -> Option<Self> {
        if disabled() {
            return None;
        }
        let path = std::env::var(ENV_USAGE_LOG)
            .ok()
            .filter(|value| !value.trim().is_empty())
            .map(PathBuf::from)
            .or_else(default_path)?;
        Some(Self::for_path(path))
    }

    /// Append one record. Returns `true` on a successful write, `false` on a
    /// best-effort failure (a caller may ignore the result).
    pub fn record(&self, entry: &UsageEntry) -> bool {
        // Best-effort: the default `~/.ukma` may not exist yet. A failure here
        // simply means the write below will fail and be reported.
        if let Some(parent) = self.path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        // Serialize concurrent appends so two records never interleave.
        let _guard = self
            .lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut line = entry.to_json_line();
        line.push('\n');
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .and_then(|mut file| file.write_all(line.as_bytes()))
            .is_ok()
    }

    /// The file this recorder appends to.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

fn default_path() -> Option<PathBuf> {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
    Some(PathBuf::from(home).join(".ukma").join(DEFAULT_USAGE_FILE))
}

fn disabled() -> bool {
    matches!(
        std::env::var(ENV_USAGE_AUDIT)
            .ok()
            .map(|value| value.trim().to_ascii_lowercase())
            .as_deref(),
        Some("0") | Some("off") | Some("false") | Some("no")
    )
}

fn now_ms() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    // Both `from_env` tests write `UKMA_USAGE_AUDIT`; the process environment
    // is shared across parallel test threads (and modules), so one test's
    // write can flip another's `from_env()` outcome. Serialize them on the
    // crate-wide lock (see `crate::TEST_ENV_LOCK`).

    /// A temp path unique per test + process, removed up front so a stale file
    /// from an earlier run never influences the assertion.
    fn temp_path(tag: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("ukma-usage-{}-{}.jsonl", tag, std::process::id()));
        let _ = std::fs::remove_file(&path);
        path
    }

    #[test]
    fn a_record_is_written_as_a_parseable_jsonl_line() {
        let path = temp_path("record");
        let recorder = UsageRecorder::for_path(&path);
        let entry = UsageEntry::new("extraction", 250)
            .with_provider("openai")
            .with_model("gpt-4o-mini")
            .with_tokens(Some(120), Some(340));
        assert!(recorder.record(&entry), "write to a temp path must succeed");

        let content = std::fs::read_to_string(&path).expect("file exists");
        let lines: Vec<&str> = content.lines().collect();
        assert_eq!(lines.len(), 1, "one record = one line: {content}");
        let value: serde_json::Value = serde_json::from_str(lines[0]).expect("line is JSON");
        assert_eq!(value["operation"], "extraction");
        assert_eq!(value["provider"], "openai");
        assert_eq!(value["model"], "gpt-4o-mini");
        assert_eq!(value["prompt_tokens"], 120);
        assert_eq!(value["completion_tokens"], 340);
        assert_eq!(value["total_tokens"], 460, "total is the sum of both sides");
        assert_eq!(value["latency_ms"], 250);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn total_tokens_is_absent_when_a_side_is_missing() {
        let entry = UsageEntry::new("chat_stream", 10).with_tokens(Some(5), None);
        assert_eq!(entry.total_tokens(), None);
        assert_eq!(
            serde_json::json!(entry.to_json_line())["total_tokens"],
            serde_json::Value::Null
        );
    }

    #[test]
    fn repeated_records_append_to_the_same_file() {
        let path = temp_path("append");
        let recorder = UsageRecorder::for_path(&path);
        for index in 0..3u128 {
            assert!(recorder.record(&UsageEntry::new("op", index)));
        }
        let content = std::fs::read_to_string(&path).expect("file exists");
        assert_eq!(content.lines().count(), 3, "three records = three lines");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_record_carries_no_credential_field() {
        let line = UsageEntry::new("extraction", 1)
            .with_provider("openai")
            .to_json_line();
        assert!(
            !line.contains("api_key"),
            "the key must never be a field: {line}"
        );
        assert!(!line.contains("key\""), "no credential key at all: {line}");
    }

    #[test]
    fn the_env_flag_disables_the_recorder() {
        let _env_guard = crate::TEST_ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let name = "UKMA_USAGE_AUDIT";
        let saved = std::env::var(name).ok();
        std::env::set_var(name, "off");
        assert!(UsageRecorder::from_env().is_none(), "disabled -> None");
        match saved {
            Some(value) => std::env::set_var(name, value),
            None => std::env::remove_var(name),
        }
    }

    #[test]
    fn from_env_honours_an_explicit_log_path() {
        let _env_guard = crate::TEST_ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let path = temp_path("envpath");
        let log_var = "UKMA_USAGE_LOG";
        let audit_var = "UKMA_USAGE_AUDIT";
        let saved_log = std::env::var(log_var).ok();
        let saved_audit = std::env::var(audit_var).ok();
        std::env::set_var(log_var, &path);
        std::env::set_var(audit_var, "1");
        let recorder = UsageRecorder::from_env().expect("an explicit path resolves");
        assert!(recorder.record(&UsageEntry::new("env", 1)));
        assert_eq!(recorder.path(), path.as_path());
        assert!(path.exists());
        match saved_log {
            Some(value) => std::env::set_var(log_var, value),
            None => std::env::remove_var(log_var),
        }
        match saved_audit {
            Some(value) => std::env::set_var(audit_var, value),
            None => std::env::remove_var(audit_var),
        }
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_shared_recorder_is_safe_under_concurrent_writes() {
        let path = temp_path("concurrent");
        let recorder = Arc::new(UsageRecorder::for_path(&path));
        let handles: Vec<_> = (0..8)
            .map(|thread| {
                let recorder = Arc::clone(&recorder);
                std::thread::spawn(move || {
                    for index in 0..25 {
                        let entry = UsageEntry::new(format!("t{thread}"), index);
                        assert!(recorder.record(&entry));
                    }
                })
            })
            .collect();
        for handle in handles {
            handle.join().expect("worker panics not expected");
        }
        let content = std::fs::read_to_string(&path).expect("file exists");
        // 8 threads x 25 records = 200 lines, none interleaved/corrupted.
        assert_eq!(
            content.lines().count(),
            200,
            "every record landed exactly once"
        );
        for line in content.lines() {
            serde_json::from_str::<serde_json::Value>(line)
                .expect("no line is a corrupted/interleaved record");
        }
        let _ = std::fs::remove_file(&path);
    }
}
