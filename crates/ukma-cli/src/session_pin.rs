//! Session pinning for the CLI (M9-S13-T8).
//!
//! A conversation that spans several CLI invocations needs one session id. It
//! is stored in `~/.ukma/profile.json` and merged, never replaced, so a profile
//! can carry other settings.

use crate::CliError;

/// Read the pinned session id from `~/.ukma/profile.json`.
///
/// Returns `None` when the file does not exist or has no `session_id`.
pub(crate) fn profile_session_id() -> Option<String> {
    let home = std::env::var("HOME")
        .ok()
        .or_else(|| std::env::var("USERPROFILE").ok())?;
    let path = std::path::Path::new(&home)
        .join(".ukma")
        .join("profile.json");
    let contents = std::fs::read_to_string(&path).ok()?;
    let value: serde_json::Value = serde_json::from_str(&contents).ok()?;
    value.get("session_id")?.as_str().map(String::from)
}

/// Pin a session id in `~/.ukma/profile.json` so every later CLI invocation
/// (and the hook runner) belongs to the same conversation.
pub fn pin_session(session_id: &str) -> Result<String, CliError> {
    if session_id.trim().is_empty() {
        return Err(CliError::Usage(
            "a session id must be non-empty".to_string(),
        ));
    }
    let home = std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .map_err(|_| CliError::Usage("HOME/USERPROFILE is not set".to_string()))?;
    let directory = std::path::Path::new(&home).join(".ukma");
    std::fs::create_dir_all(&directory).map_err(|error| {
        CliError::Setup(format!("cannot create {}: {error}", directory.display()))
    })?;
    let path = directory.join("profile.json");
    let mut document = std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .filter(serde_json::Value::is_object)
        .unwrap_or_else(|| serde_json::json!({}));
    document["session_id"] = serde_json::Value::String(session_id.to_string());
    let rendered = serde_json::to_string_pretty(&document)
        .map_err(|error| CliError::Setup(format!("cannot serialize the profile: {error}")))?;
    std::fs::write(&path, rendered)
        .map_err(|error| CliError::Setup(format!("cannot write {}: {error}", path.display())))?;
    Ok(format!(
        "session `{session_id}` pinned in {}",
        path.display()
    ))
}
