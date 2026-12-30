//! Setup command handlers (init/sync/status/daemon/uninit/install/uninstall/upgrade).

use std::fmt::Write as _;

use super::worker_commands::spawn_worker_thread;
use crate::setup;
use crate::{CliError, Parsed};

/// The setup context implied by `--home` / `--cwd` / `--binary`.
pub(crate) fn setup_context(parsed: &Parsed) -> Result<setup::SetupContext, CliError> {
    setup::SetupContext::resolve(
        parsed.home.as_deref(),
        parsed.cwd.as_deref(),
        parsed.binary.as_deref(),
    )
    .map_err(|error| CliError::Setup(error.to_string()))
}

pub(crate) fn setup_error(error: setup::SetupError) -> CliError {
    CliError::Setup(error.to_string())
}

/// The project directory a setup command acts on (the first positional after
/// the command, defaulting to the working directory).
pub(crate) fn setup_root(parsed: &Parsed) -> String {
    parsed
        .positional
        .get(1)
        .cloned()
        .unwrap_or_else(|| ".".to_string())
}

pub(crate) fn setup_init(parsed: &Parsed) -> Result<String, CliError> {
    let root = setup_root(parsed);
    let report = setup::project::init_with_documents(
        std::path::Path::new(&root),
        &parsed.workspaces,
        &parsed.index_options(),
        !parsed.no_documents,
        parsed.derive_tenant,
    )
    .map_err(setup_error)?;
    let git = setup::git_state::capture(&report.root);
    setup::git_state::persist(&report.root, &git).map_err(setup_error)?;
    // The document stage's honest line: what it parsed, or why it could not.
    let documents = match &report.documents {
        None => "documents  skipped (--no-documents)".to_string(),
        Some(Ok(stage)) => format!(
            "documents  {} ({} parsed, {} unchanged, {} failed, {} removed @ rev {})\nanalysis   {}",
            setup::documents::documents_db_path(&report.root).display(),
            stage.parsed,
            stage.unchanged,
            stage.failed.len(),
            stage.removed,
            stage.revision,
            stage.analysis,
        ),
        Some(Err(error)) => format!(
            "documents  FAILED: {error} — the code snapshot above is unaffected"
        ),
    };
    // The config seed's honest line: what was written, or that an existing
    // file was left untouched.
    let config = match (&report.config_seeded, &report.tenant_seeded) {
        (Some(pid), Some(tid)) => format!(
            "seeded profile.project_id={pid}, profile.tenant_id={tid} (derived; edit .ukma/ukma.json to change)"
        ),
        (Some(pid), None) => format!(
            "seeded profile.project_id={pid} (derived from the directory name; edit .ukma/ukma.json to change)"
        ),
        (None, _) => ".ukma/ukma.json already present (not overwritten)".to_string(),
    };
    Ok(format!(
        "project   {}\nmanifest  {}\nconfig    {}\nsnapshot  {}\nrevision  {} ({} files, {} read)\n{documents}\nstate     {}\ngit       {}\nnext: run `ukma install` to wire your agents; a bare `ukma --mcp` in the project picks the manifest up.",
        report.root.display(),
        report
            .project_dir
            .join(setup::project::MANIFEST_FILE)
            .display(),
        config,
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
pub(crate) fn setup_sync(parsed: &Parsed) -> Result<String, CliError> {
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
pub(crate) fn setup_status(parsed: &Parsed) -> Result<String, CliError> {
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

/// The shared per-project daemon (`ukma daemon start|stop|status`, plus the
/// internal `serve` the starter spawns).
pub(crate) fn setup_daemon(parsed: &Parsed) -> Result<String, CliError> {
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

pub(crate) fn setup_uninit(parsed: &Parsed) -> Result<String, CliError> {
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

pub(crate) fn setup_install(parsed: &Parsed) -> Result<String, CliError> {
    let ctx = setup_context(parsed)?;
    // CodeGraph `install` parity: a bare run walks the menu (pick agents,
    // confirm the rules, confirm the apply) unless `--yes` runs every
    // default at once — CodeGraph's `--target` / `--location` both default
    // to prompt regardless of the terminal. A script that cannot answer
    // (CI, a pipe, `npx ukma-cli`) gets the cancelled prompt's named
    // refusal; `--yes` is the unattended path.
    let index_root = parsed.index_cwd.clone().unwrap_or_else(|| ".".to_string());
    let menu = setup::interactive::menu_gate(parsed.yes);
    let request = if menu {
        match setup::interactive::install_menu(
            &ctx,
            &parsed.targets,
            parsed.rules,
            parsed.dry_run,
            index_root.clone(),
        )
        .map_err(setup_error)?
        {
            Some(request) => request,
            None => return Ok("no agent targets selected — nothing to do.".to_string()),
        }
    } else {
        setup::install::InstallRequest {
            targets: parsed.targets.clone(),
            dry_run: parsed.dry_run,
            rules: parsed.rules.unwrap_or(true),
            index_root,
        }
    };
    let report = setup::install::install(&ctx, &request).map_err(setup_error)?;
    let mut text = report.text();
    if menu {
        // The report's trailing `next:` line already points at `ukma init`;
        // the closing line mirrors CodeGraph's outro.
        if report.dry_run {
            text.push_str("\ndone: nothing was written (preview); re-run `ukma install` to apply.");
        } else {
            text.push_str("\ndone: restart your agents so they reload their MCP servers.");
        }
    }
    Ok(text)
}

pub(crate) fn setup_uninstall(parsed: &Parsed) -> Result<String, CliError> {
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

pub(crate) fn setup_upgrade(parsed: &Parsed) -> Result<String, CliError> {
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

/// `ukma model [install <name> | list | status <name>]` — provision a model
/// from the manifest (see `setup::model`). The subcommand is the second
/// positional; `install` / `status` take the model name as the third.
pub(crate) fn setup_model(parsed: &Parsed) -> Result<String, CliError> {
    let ctx = setup_context(parsed)?;
    let request = setup::model::ModelRequest {
        name: None,
        from: parsed.from.clone().map(std::path::PathBuf::from),
        sha256: parsed.sha256.clone(),
        manifest: parsed.manifest.clone(),
        install_dir: parsed.install_dir.clone().map(std::path::PathBuf::from),
        dry_run: parsed.dry_run,
    };
    let subcommand = parsed
        .positional
        .get(1)
        .map(String::as_str)
        .unwrap_or("list");
    match subcommand {
        "install" | "status" => {
            let name = parsed.positional.get(2).cloned().ok_or_else(|| {
                CliError::Usage(format!("`ukma model {subcommand}` needs a model name"))
            })?;
            let mut request = request;
            request.name = Some(name);
            if subcommand == "install" {
                setup::model::install(&ctx, &request).map_err(setup_error)
            } else {
                setup::model::status(&ctx, &request).map_err(setup_error)
            }
        }
        "list" => setup::model::list(&ctx, &request).map_err(setup_error),
        other => Err(CliError::Usage(format!(
            "unknown `ukma model` subcommand `{other}` (expected install, list or status)"
        ))),
    }
}
