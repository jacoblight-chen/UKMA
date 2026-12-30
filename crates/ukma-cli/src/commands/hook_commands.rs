//! Hook command handlers (event hooks over the memory service).

use crate::{CliError, Parsed};

/// `ukma hook --event <kind>` — run one lifecycle hook from stdin.
///
/// The plugin contract (M9-S13): one JSON event in, one JSON outcome out, and a
/// non-zero exit only for a usage error. A hook that fails its memory work still
/// exits 0 with `"ok": false`, because the agent calling it must continue.
pub(crate) fn hook(parsed: &Parsed) -> Result<String, CliError> {
    let pinned_session = parsed.options.session_id.clone();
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
    // Two input modes: with `--platform`, the native payload is on stdin and the
    // bridge translates it; without, the canonical `HookEvent` is on stdin (or
    // absent, in which case the kind alone is a valid event).
    let mut event = if let Some(platform) = &parsed.hook_platform {
        if raw.trim().is_empty() {
            // An empty payload in platform mode is a named refusal: the platform
            // is supposed to pipe its native payload.
            return Ok(serde_json::to_string(&ukma_hooks::HookOutcome::degraded(
                kind,
                "NO_PAYLOAD",
                format!("--platform {platform} needs the native payload on stdin"),
            ))
            .unwrap_or_else(|_| "{}".into()));
        }
        // The state bridge (WP2): a turn_end reads the user message the prompt
        // event parked, so the turn appends both sides.
        let prior = if kind == ukma_hooks::HookEventKind::TurnEnd {
            hook_state_read(&raw)
        } else {
            None
        };
        match ukma_hooks::bridge::translate(platform, kind, &raw, prior.as_deref()) {
            Ok(event) => {
                // The state bridge: park the prompt so a later turn_end reads it.
                if kind == ukma_hooks::HookEventKind::Prompt {
                    hook_state_write(&event);
                }
                event
            }
            // A malformed payload is the bridge's degraded outcome, not a crash:
            // the agent must survive a bad payload. The error is a boxed
            // degraded outcome; the fields are read through `Deref`.
            Err(outcome) => {
                return Ok(serde_json::to_string(&*outcome).unwrap_or_else(|_| "{}".into()));
            }
        }
    } else if raw.trim().is_empty() {
        // An empty stdin is a valid event: the plugin passes the kind on the
        // command line and the details in the body, and a start hook can carry
        // no query.
        ukma_hooks::HookEvent {
            event: kind,
            session_id: ukma_config::load()
                .hooks
                .session_id
                .value
                .clone()
                .or_else(|| pinned_session.clone())
                .unwrap_or_else(|| "cli-session".into()),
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
                // The decode error is a boxed degraded outcome; the fields
                // are read through `Deref`.
                return Ok(serde_json::to_string(&*outcome).unwrap_or_else(|_| "{}".into()));
            }
        }
    };
    if event.event != kind {
        event.event = kind;
    }

    let service = std::sync::Arc::new(hook_memory_service()?);
    let outcome = run_hook(&service, kind, &event);
    serde_json::to_string(&outcome)
        .map_err(|error| CliError::Usage(format!("cannot encode the outcome: {error}")))
}

/// Run one event, persisting it when the profile is persistent.
///
/// The hook is a one-shot process. A long-lived process (the gateway) instead
/// flushes on post-commit, but the hook must do it itself: without this, a
/// hook on a persistent profile would `restore()` (load) but never `flush()`
/// (save), and its own appends would be lost on exit — the next hook would
/// read the stale snapshot. A flush failure is a degraded outcome, not a
/// crash: the agent must still continue.
pub(crate) fn run_hook(
    service: &std::sync::Arc<memory_domain::service::MemoryService>,
    kind: ukma_hooks::HookEventKind,
    event: &ukma_hooks::HookEvent,
) -> ukma_hooks::HookOutcome {
    let runner = ukma_hooks::HookRunner::new(std::sync::Arc::clone(service));
    let outcome = runner.run(&hook_context(), event);

    // The offline queue (M9-S13 extension): an event that could not complete
    // its work is not lost — it is queued, and a later hook run replays the
    // backlog once the service can take it again. The queue is best-effort: a
    // queue that cannot be written never blocks the agent (the hook contract
    // is "never blocks the agent").
    let mut queue = ukma_hooks::OfflineQueue::from_env();
    // The documented trigger: the gateway/transport was unreachable. TIMEOUT
    // is deliberately excluded — the configuration states that timed-out work
    // is abandoned, not retried.
    if outcome.code.as_deref() == Some(ukma_hooks::codes::TRANSPORT) && !outcome.ok {
        let reason = outcome
            .reason
            .clone()
            .unwrap_or_else(|| "the gateway was unreachable".to_string());
        if queue
            .push(event, ukma_hooks::codes::TRANSPORT, &reason)
            .is_err()
        {
            eprintln!("ukma: the hook queue is unavailable; the event is not queued");
        }
    }

    // Recovery drain: this event completed, so the service can take work —
    // replay the backlog oldest-first and drop the ones that took. The replay
    // runs before the flush below, so a persistent profile persists it too.
    if outcome.ok && queue.pending() > 0 {
        let ctx = hook_context();
        match queue.drain(|queued| runner.run(&ctx, queued).ok) {
            Ok((replayed, kept)) if replayed > 0 => {
                eprintln!("ukma: hook queue catch-up replayed {replayed} event(s) ({kept} kept)");
            }
            _ => {}
        }
    }

    if !service.is_persistent() {
        return outcome;
    }
    match service.flush() {
        Ok(_) => outcome,
        Err(error) => {
            // The work did not persist: queue it so the next hook run can catch
            // up (best-effort — a queue failure must not mask the flush error).
            let code = error.code();
            let reason = format!("flush after hook: {error}");
            let _ = queue.push(event, code, &reason);
            ukma_hooks::HookOutcome::degraded(kind, code, reason)
        }
    }
}

/// `ukma hook install --hook-target <runtime>` — write the hook and MCP config.
pub(crate) fn hook_install(parsed: &Parsed) -> Result<String, CliError> {
    let token = parsed
        .hook_target
        .clone()
        .or_else(|| parsed.targets.first().cloned())
        .ok_or_else(|| {
            CliError::Usage(
                "hook install needs --hook-target <claude-code|copilot|codex|cursor|trae|antigravity|zcode|kimicode|codebuddy|qoder>"
                    .into(),
            )
        })?;
    let target = ukma_hooks::HookTarget::parse(&token).ok_or_else(|| {
        CliError::Usage(format!(
            "unknown hook target `{token}`; expected one of {}",
            ukma_hooks::HookTarget::ALL
                .iter()
                .map(|target| target.as_str())
                .collect::<Vec<_>>()
                .join(", ")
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
pub(crate) fn hook_memory_service() -> Result<memory_domain::service::MemoryService, CliError> {
    match ukma_composition::profile_from_env() {
        Ok(Some(config)) => ukma_composition::memory_service(&config).map_err(CliError::Setup),
        Ok(None) => Ok(memory_domain::service::MemoryService::new()),
        Err(error) => Err(CliError::Setup(error)),
    }
}

/// The request context a hook acts under.
///
/// Scopes come from the unified configuration's `hooks.scopes` (ADR-105;
/// `UKMA_HOOK_SCOPES` wins; comma separated) and default to read and
/// write: a hook's whole purpose is to append a turn and read context back.
pub(crate) fn hook_context() -> ukma_contracts::RequestContext {
    let hooks = &ukma_config::load().hooks;
    let scopes = hooks
        .scopes
        .value
        .as_deref()
        .map(|value| {
            value
                .split(',')
                .map(str::trim)
                .filter(|scope| !scope.is_empty())
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .unwrap_or_else(|| vec!["memory:read".to_string(), "memory:write".to_string()]);
    ukma_contracts::RequestContext {
        request_id: format!("hook-req-{}", std::process::id()),
        trace_id: format!("hook-trace-{}", std::process::id()),
        scope: ukma_contracts::ScopeRef {
            tenant_id: hooks.tenant_id.value.clone(),
            project_id: hooks.project_id.value.clone(),
            repo_id: None,
            workspace_id: None,
            agent_id: hooks.agent_id.value.clone(),
            session_id: hooks.session_id.value.clone(),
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

/// The state directory for the turn bridge (WP2): where a `prompt` event parks
/// its user message so a later `turn_end` can read it back. Overridable by
/// `UKMA_HOOK_STATE_DIR` so tests point it at a temp directory.
fn hook_state_dir() -> std::path::PathBuf {
    if let Some(dir) = std::env::var_os("UKMA_HOOK_STATE_DIR") {
        return std::path::PathBuf::from(dir);
    }
    let home = std::env::var_os("UKMA_HOME")
        .or_else(|| std::env::var_os("HOME"))
        .or_else(|| std::env::var_os("USERPROFILE"));
    match home {
        Some(home) => std::path::PathBuf::from(home)
            .join(".ukma")
            .join("hook-state"),
        None => std::path::PathBuf::from(".ukma").join("hook-state"),
    }
}

/// A session id may carry characters that are not safe in a file name; map
/// them to a safe key. The mapping is deterministic, so a `prompt` and its
/// `turn_end` resolve to the same file.
fn sanitize_session(session: &str) -> String {
    session
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Read the user message a `prompt` event parked for the session named in
/// `raw` (the turn bridge). A missing or empty file is `None`, which the
/// bridge turns into a user-only turn — not a failure.
fn hook_state_read(raw: &str) -> Option<String> {
    hook_state_read_in(&hook_state_dir(), raw)
}

/// The state-bridge read against an explicit directory (the testable core).
fn hook_state_read_in(dir: &std::path::Path, raw: &str) -> Option<String> {
    let session = ukma_hooks::bridge::peek_session_id(raw)?;
    let path = dir.join(sanitize_session(&session));
    let text = std::fs::read_to_string(path).ok()?;
    if text.trim().is_empty() {
        None
    } else {
        Some(text)
    }
}

/// Park the user message from `event` so a later `turn_end` can read it (the
/// turn bridge). A best-effort write: a failure here means the turn will simply
/// be user-side-less, not a crash.
fn hook_state_write(event: &ukma_hooks::HookEvent) {
    hook_state_write_in(&hook_state_dir(), event);
}

/// The state-bridge write against an explicit directory (the testable core).
fn hook_state_write_in(dir: &std::path::Path, event: &ukma_hooks::HookEvent) {
    let Some(text) = &event.user_message else {
        return;
    };
    let path = dir.join(sanitize_session(&event.session_id));
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, text);
}

#[cfg(test)]
mod tests {
    use super::*;
    use memory_domain::domain::GetSession;

    fn temp_db() -> String {
        let dir = std::env::temp_dir().join(format!("ukma-hook-flush-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("hook-flush.sqlite");
        let _ = std::fs::remove_file(&path);
        path.to_string_lossy().into_owned()
    }

    /// M9-S13: a hook on a persistent profile is the writer of record and the
    /// process is one-shot, so `run_hook` must `flush()` what it appended
    /// before exiting. Without it, a hook would `restore()` (load) but never
    /// `flush()` (save), and the appended turn would be lost: the next hook
    /// would read the stale snapshot.
    #[test]
    fn a_persistent_hook_flushes_its_appends() {
        let path = temp_db();
        let config = ukma_composition::AdapterProfileConfig {
            kind: ukma_composition::AdapterProfileKind::Sqlite { path: path.clone() },
            tenant_id: "default".into(),
            project_id: "default".into(),
        };
        let service = std::sync::Arc::new(
            ukma_composition::memory_service(&config).expect("persistent service"),
        );
        let event = ukma_hooks::HookEvent {
            event: ukma_hooks::HookEventKind::TurnEnd,
            session_id: "s1".into(),
            agent_id: None,
            user_message: Some("hello from the hook".into()),
            assistant_message: None,
            error: None,
        };
        let outcome = run_hook(&service, ukma_hooks::HookEventKind::TurnEnd, &event);
        assert!(
            outcome.ok,
            "the append itself must succeed: {:?}",
            outcome.reason
        );
        // Simulate the one-shot process exiting: drop the service.
        drop(service);
        // The next hook is a fresh process: reopen over the same file (restore).
        let reopened = ukma_composition::memory_service(&config).expect("reopened service");
        let view = reopened
            .session_get(
                &hook_context(),
                &GetSession {
                    session_id: "s1".into(),
                    include_turns: true,
                },
            )
            .expect("the session must be visible after restore");
        assert_eq!(
            view.turn_count, 1,
            "the appended turn must survive the process exit (the flush happened)"
        );
    }

    /// A non-persistent (in-memory) profile has no backend, so `run_hook` must
    /// not attempt a flush (which would be a capability error) — it returns
    /// the work outcome as-is.
    #[test]
    fn a_non_persistent_hook_does_not_flush() {
        let service = std::sync::Arc::new(memory_domain::service::MemoryService::new());
        assert!(!service.is_persistent());
        let event = ukma_hooks::HookEvent {
            event: ukma_hooks::HookEventKind::TurnEnd,
            session_id: "s1".into(),
            agent_id: None,
            user_message: Some("hello".into()),
            assistant_message: None,
            error: None,
        };
        let outcome = run_hook(&service, ukma_hooks::HookEventKind::TurnEnd, &event);
        assert!(
            outcome.ok,
            "an in-memory append must succeed without a flush: {:?}",
            outcome.reason
        );
    }

    /// The turn bridge (WP2): a `prompt` event parks its user message so a
    /// later `turn_end` (whose platform payload carries only the assistant
    /// side) can read it back. The write and the read must resolve to the
    /// same file for the same session id.
    #[test]
    fn the_state_bridge_round_trips_a_prompt_into_a_turn_end() {
        let dir = temp_state_dir("roundtrip");
        // A prompt event parks its user message under the session id.
        let prompt = ukma_hooks::HookEvent {
            event: ukma_hooks::HookEventKind::Prompt,
            session_id: "s-bridge".into(),
            agent_id: None,
            user_message: Some("rotate the deploy key".into()),
            assistant_message: None,
            error: None,
        };
        hook_state_write_in(&dir, &prompt);

        // A later turn_end payload names the same session; the read returns
        // the parked message.
        let turn_end_raw = r#"{"sessionId":"s-bridge","message":"done"}"#;
        let prior = hook_state_read_in(&dir, turn_end_raw);
        assert_eq!(
            prior.as_deref(),
            Some("rotate the deploy key"),
            "the turn bridge must hand the prompt's user message to the turn_end"
        );

        // Negative: a session that never had a prompt event has no parked
        // message, so the read is None (a user-only turn, not a failure).
        assert_eq!(
            hook_state_read_in(&dir, r#"{"sessionId":"s-absent","message":"done"}"#),
            None,
            "an absent state file must be None, not an error"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A session id with characters that are not safe in a file name must
    /// sanitize to the same key on write and on read, so the round trip still
    /// resolves.
    #[test]
    fn the_state_bridge_sanitizes_unsafe_session_ids_consistently() {
        let dir = temp_state_dir("sanitize");
        let prompt = ukma_hooks::HookEvent {
            event: ukma_hooks::HookEventKind::Prompt,
            session_id: "s/bridge:weird".into(),
            agent_id: None,
            user_message: Some("a message".into()),
            assistant_message: None,
            error: None,
        };
        hook_state_write_in(&dir, &prompt);
        // The read peeks the session id from the payload and sanitizes it the
        // same way the write did, so it resolves to the same file.
        let prior = hook_state_read_in(&dir, r#"{"session_id":"s/bridge:weird"}"#);
        assert_eq!(prior.as_deref(), Some("a message"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    fn temp_state_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "ukma-hook-state-{}-{}-{}",
            std::process::id(),
            tag,
            std::thread::current()
                .name()
                .unwrap_or("test")
                .replace(':', "_")
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("state dir");
        dir
    }
}
