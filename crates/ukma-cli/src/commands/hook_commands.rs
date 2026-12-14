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
    // An empty stdin is a valid event: the plugin passes the kind on the command
    // line and the details in the body, and a start hook can carry no query.
    let mut event = if raw.trim().is_empty() {
        ukma_hooks::HookEvent {
            event: kind,
            session_id: std::env::var("UKMA_SESSION_ID")
                .ok()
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
    if !service.is_persistent() {
        return outcome;
    }
    match service.flush() {
        Ok(_) => outcome,
        Err(error) => ukma_hooks::HookOutcome::degraded(
            kind,
            error.code(),
            format!("flush after hook: {error}"),
        ),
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
/// Scopes come from `UKMA_HOOK_SCOPES` (comma separated) and default to read and
/// write: a hook's whole purpose is to append a turn and read context back.
pub(crate) fn hook_context() -> ukma_contracts::RequestContext {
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
}
