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

    let service = hook_memory_service()?;
    let runner = ukma_hooks::HookRunner::new(std::sync::Arc::new(service));
    let outcome = runner.run(&hook_context(), &event);
    serde_json::to_string(&outcome)
        .map_err(|error| CliError::Usage(format!("cannot encode the outcome: {error}")))
}

/// `ukma hook install --hook-target <runtime>` — write the hook and MCP config.
pub(crate) fn hook_install(parsed: &Parsed) -> Result<String, CliError> {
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
