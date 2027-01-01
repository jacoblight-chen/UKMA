//! CLI contract tests (§13, §39.2, P8-WP4).
//!
//! Every command is run against the real in-memory gateway, so a broken registry
//! projection or a missing handler is caught here rather than by a user.

use ukma_cli::{exit_code, run, CliError, Parsed};
use ukma_contracts::generated::OPERATIONS;
use ukma_mcp::{default_gateway, ToolProfile};

fn args(line: &str) -> Vec<String> {
    line.split_whitespace().map(str::to_string).collect()
}

fn parse(line: &str) -> Parsed {
    ukma_cli::parse(&args(line)).expect("the command line parses")
}

fn output(line: &str) -> String {
    let gateway = default_gateway();
    run(&gateway, &parse(line), None).expect("command succeeds")
}

#[test]
fn health_and_capabilities_are_reported() {
    let health = output("health");
    assert!(health.contains("\"spec_version\":\"0.2.1\""));
    assert!(health.contains(&format!("\"operations\":{}", OPERATIONS.len())));

    let capabilities = output("capabilities");
    let domain_operations = OPERATIONS
        .iter()
        .filter(|spec| !spec.operation_id.starts_with("system."))
        .count();
    assert!(
        capabilities.contains(&format!("\"domain_operations\": {domain_operations}")),
        "{capabilities}"
    );
    let system_operations = OPERATIONS
        .iter()
        .filter(|spec| spec.operation_id.starts_with("system."))
        .count();
    assert!(
        capabilities.contains(&format!("\"system_operations\": {system_operations}")),
        "{capabilities}"
    );
}

#[test]
fn tools_list_every_tool_and_can_be_filtered() {
    let all = output("tools");
    let total_line = all.lines().last().expect("total line");
    let count = |domain: &str| {
        OPERATIONS
            .iter()
            .filter(|spec| spec.operation_id.split('.').next() == Some(domain))
            .count()
    };
    assert!(
        total_line.starts_with(&format!("total={}", OPERATIONS.len())),
        "{total_line}"
    );
    for domain in [
        "code",
        "document",
        "memory",
        "pro",
        "traceability",
        "system",
    ] {
        assert!(
            total_line.contains(&format!("{domain}={}", count(domain))),
            "{total_line}"
        );
    }
    for spec in OPERATIONS {
        assert!(all.contains(spec.mcp_tool), "{} missing", spec.mcp_tool);
    }

    let memory = output("tools --domain memory");
    // One line per tool, plus the trailing `total=` summary.
    assert_eq!(
        memory.lines().count(),
        count("memory") + 1,
        "the domain filter returns exactly the memory tools"
    );
    assert!(memory.contains("ukma_memory_search_v1"));
    assert!(!memory.contains("ukma_code_get_symbol_v1"));
}

/// The worker needs a real profile: the `memory` profile has no durable queue,
/// so this test runs against a throwaway SQLite file.
///
/// The directory is unique per *invocation* (process id plus nanoseconds),
/// not per process id: Windows reuses process ids, and a stale
/// `queue.sqlite-wal` from an earlier run resurfaces its committed jobs —
/// deleting the main database file without the WAL/-shm sidecars is not a
/// clean slate. The test removes the whole directory when it finishes.
fn worker_db(label: &str) -> String {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("the clock is after the epoch")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "ukma-cli-worker-{}-{label}-{unique}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir.join("queue.sqlite").to_string_lossy().into_owned()
}

fn worker_db_dir(db: &str) -> std::path::PathBuf {
    std::path::Path::new(db)
        .parent()
        .expect("the db path has a directory")
        .to_path_buf()
}

#[test]
fn the_worker_runs_one_pass_and_reports_the_gaps() {
    let db = worker_db("pass");
    let parsed = parse(&format!("worker --once --db {db}"));
    let output = run(&default_gateway(), &parsed, None).expect("pass runs");
    let report: serde_json::Value = serde_json::from_str(&output).expect("report is JSON");
    assert_eq!(report["profile"], "sqlite");
    assert_eq!(report["retried"], 0);
    // The worker runs exactly the kinds its service can execute and names the
    // rest. The report's availability is a fact about the ports this build
    // wired, so the assertion checks the build-independent structure of that
    // set rather than a fixed count:
    // - `translation_cache_warm` is always runnable: the composition root
    //   (`memory_service_on`) wires the in-process translation cache, so the
    //   kind never lands in the unavailable set (ML-A6).
    // - `watch_refresh` is always unavailable: a loud refusal in the domain
    //   (ADR-084 — it runs in the document service, which this service cannot
    //   reach).
    // - `consolidation` is the only build-dependent kind: available iff the
    //   LLM runtime is wired (the `openai` feature plus a configured model;
    //   `--workspace` feature-unification can turn that on via
    //   `tools/memory-eval`).
    let completed = report["completed"].as_u64().expect("completed is a number");
    let unavailable: Vec<String> = report["unavailable_kinds"]
        .as_array()
        .expect("unavailable list")
        .iter()
        .map(|value| value.as_str().expect("a kind name").to_string())
        .collect();
    // `JobKind::ALL` has 10 kinds; every one is either run or reported.
    assert_eq!(
        completed + unavailable.len() as u64,
        10,
        "every kind is either run or reported: {report}"
    );
    let mut build_independent = unavailable.clone();
    build_independent.retain(|kind| kind != "consolidation");
    build_independent.sort();
    // `translation_cache_warm` is runnable (the composition root wires the
    // in-process cache), so the only build-independent unavailable kind left is
    // `watch_refresh`. If the cache wiring is ever removed, `translation_cache_warm`
    // reappears here and this assertion fails — pinning the ML-A6 behaviour.
    assert_eq!(
        build_independent,
        vec!["watch_refresh".to_string()],
        "only `consolidation` may be build-dependent: {report}"
    );

    // A second pass in the same time bucket must not re-run the same jobs.
    let again = run(
        &default_gateway(),
        &parse(&format!("worker --once --db {db}")),
        None,
    )
    .expect("second pass");
    let second: serde_json::Value = serde_json::from_str(&again).expect("report is JSON");
    assert_eq!(
        second["recovered"], completed,
        "the queue is durable: {second}"
    );
    assert_eq!(second["completed"], 0, "same bucket, nothing new: {second}");

    // Remove the database directory (main file, WAL and -shm sidecars) so a
    // later run with a reused process id starts from nothing.
    let _ = std::fs::remove_dir_all(worker_db_dir(&db));
}

#[test]
fn the_worker_needs_exactly_one_mode_and_a_durable_profile() {
    let gateway = default_gateway();
    let neither = run(&gateway, &parse("worker"), None).expect_err("no mode");
    assert!(
        matches!(neither, ukma_cli::CliError::Usage(_)),
        "{neither:?}"
    );

    let both = run(&gateway, &parse("worker --once --loop"), None).expect_err("two modes");
    assert!(matches!(both, ukma_cli::CliError::Usage(_)), "{both:?}");

    // The in-memory profile has no durable queue, so it is refused rather than
    // silently doing nothing. The factory default is now `sqlite`
    // (<cwd>/.ukma/ukma.sqlite), so the opt-out must be explicit.
    std::env::set_var("UKMA_PROFILE", "memory");
    let memory = run(&gateway, &parse("worker --once"), None).expect_err("memory profile");
    assert!(matches!(memory, ukma_cli::CliError::Setup(_)), "{memory:?}");
    std::env::remove_var("UKMA_PROFILE");
}

#[test]
fn routes_include_the_two_get_routes() {
    let routes = output("routes");
    assert!(routes.contains("GET /api/v1/health"));
    assert!(routes.contains("GET /api/v1/jobs/{job_id}"));
    for spec in OPERATIONS {
        assert!(
            routes.contains(spec.server_method),
            "{} missing",
            spec.server_method
        );
    }
}

#[test]
fn describe_reads_one_operation_from_the_registry() {
    let described = output("describe memory.store_episode");
    assert!(described.contains("ukma_memory_store_episode_v1"));
    assert!(described.contains("memory:write"));

    let gateway = default_gateway();
    let error = run(&gateway, &parse("describe nope.nope"), None).unwrap_err();
    assert_eq!(error, CliError::UnknownOperation("nope.nope".into()));
    assert_eq!(exit_code(&error), 2);
}

#[test]
fn call_dispatches_and_reports_api_errors() {
    let created = output("call memory.store_episode {\"input\":{\"session_id\":\"s1\",\"agent_id\":\"a1\",\"agent_depth\":0,\"episode_type\":\"conversation_turn\",\"summary\":\"hello\",\"key_facts\":[],\"outcome\":\"success\",\"source_refs\":[],\"importance_score\":0.4,\"language\":\"en\",\"evidence\":[]}}");
    assert!(created.contains("\"status\": \"ok\""));
    assert!(created.contains("mem:tenant-dev:project-dev:"));

    let gateway = default_gateway();
    let error = run(&gateway, &parse("call memory.retrieve {\"memory\":{\"id\":\"nope\",\"kind\":\"episodic\",\"revision\":\"r\"},\"detail\":\"full\",\"max_tokens\":8}"), None)
        .unwrap_err();
    match error {
        CliError::Api { code, .. } => assert_eq!(code, "NOT_FOUND"),
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn a_malformed_body_is_a_usage_error() {
    let gateway = default_gateway();
    let error = run(&gateway, &parse("call memory.search not-json"), None).unwrap_err();
    assert!(matches!(error, CliError::BadJson(_)));
    assert_eq!(exit_code(&error), 2);
}

/// The full registry: `ukma call <op>` resolves every operation in the
/// registry back to its own id through the CLI's own resolution path.
/// The parity assertion covers the Phase 12 subset (the 48); this pins
/// the whole surface, so a registry addition that slips out of
/// `resolve_tool` is caught before a user meets it as
/// `UnknownOperation`.
#[test]
fn every_registered_operation_resolves_through_the_cli() {
    for spec in OPERATIONS {
        let resolved = ukma_cli::resolve_tool(spec.operation_id)
            .unwrap_or_else(|| panic!("CLI: `ukma call {}` does not resolve", spec.operation_id));
        assert_eq!(
            resolved, spec.operation_id,
            "CLI: {} resolved to the wrong op id {resolved}",
            spec.operation_id
        );
    }
}

#[test]
fn unknown_commands_and_missing_arguments_are_usage_errors() {
    let gateway = default_gateway();
    assert!(matches!(
        run(&gateway, &parse("nope"), None).unwrap_err(),
        CliError::Usage(_)
    ));
    assert!(matches!(
        run(&gateway, &parse("call"), None).unwrap_err(),
        CliError::Usage(_)
    ));
    // A flag without a value is a parse-time usage error.
    let missing_value = ukma_cli::parse(&args("tools --domain")).unwrap_err();
    assert!(matches!(missing_value, CliError::Usage(_)));
    assert_eq!(exit_code(&missing_value), 2);
    assert!(matches!(
        run(&gateway, &parse("call nope.nope {}"), None).unwrap_err(),
        CliError::UnknownOperation(_)
    ));
}

#[test]
fn the_manifest_command_is_the_gateway_manifest() {
    let manifest: serde_json::Value = serde_json::from_str(&output("manifest")).expect("json");
    assert_eq!(
        manifest["tools"].as_array().unwrap().len(),
        OPERATIONS.len()
    );
    assert_eq!(manifest["api_major"], 1);
}

#[test]
fn the_context_can_be_overridden() {
    let text = output(
        "call system.capabilities --tenant tenant-z --project project-y --scope system:read",
    );
    assert!(text.contains("\"status\": \"ok\""));
    assert_eq!(
        ukma_cli::Options::default()
            .context("memory.retrieve")
            .scopes,
        vec!["memory:read".to_string()]
    );
}

#[test]
fn help_lists_every_command() {
    let help = output("--help");
    for command in [
        "health",
        "capabilities",
        "tools",
        "routes",
        "describe",
        "manifest",
        "call",
        "init",
        "sync",
        "status",
        "uninit",
        "install",
        "uninstall",
        "upgrade",
    ] {
        assert!(help.contains(command), "{command} missing from help");
    }
}

#[test]
fn the_version_flag_reports_the_crate_version() {
    let gateway = default_gateway();
    let text = run(&gateway, &parse("--version"), None).expect("version prints");
    assert_eq!(text, format!("ukma {}", env!("CARGO_PKG_VERSION")));
}

#[test]
fn the_setup_flags_parse() {
    let parsed = parse(
        "install --target claude-code --target codex --dry-run --no-rules \
         --home H --cwd C --binary B --index-cwd src",
    );
    assert_eq!(
        parsed.targets,
        vec!["claude-code".to_string(), "codex".to_string()]
    );
    assert!(parsed.dry_run);
    assert_eq!(parsed.rules, Some(false));
    assert_eq!(parsed.home.as_deref(), Some("H"));
    assert_eq!(parsed.cwd.as_deref(), Some("C"));
    assert_eq!(parsed.binary.as_deref(), Some("B"));
    assert_eq!(parsed.index_cwd.as_deref(), Some("src"));

    let upgrade = parse("upgrade --check --from pkg --sha256 abc --dry-run");
    assert!(upgrade.check);
    assert_eq!(upgrade.from.as_deref(), Some("pkg"));
    assert_eq!(upgrade.sha256.as_deref(), Some("abc"));
    assert!(upgrade.dry_run);

    let uninstall = parse("uninstall --yes --remove-cli");
    assert!(uninstall.yes);
    assert!(uninstall.remove_cli);
    assert!(!uninstall.keep_cli);
}

#[test]
fn the_cache_flags_parse() {
    let parsed = parse("status --no-cache --exclude docs/**");
    assert!(parsed.no_cache);
    assert_eq!(parsed.excludes, vec!["docs/**".to_string()]);

    let parsed = parse("sync --force --max-files 5");
    assert!(parsed.force);
    assert_eq!(parsed.max_files, Some(5));
}

#[test]
fn a_setup_failure_has_its_own_exit_code() {
    let gateway = default_gateway();
    // `uninit` is destructive and needs `--yes`.
    let error = run(&gateway, &parse("uninit ."), None).expect_err("unconfirmed uninit");
    assert!(matches!(error, CliError::Setup(_)));
    assert_eq!(exit_code(&error), 4);
}

#[test]
fn install_and_uninstall_run_end_to_end_against_a_scratch_home() {
    let base = std::env::temp_dir().join(format!("ukma-cli-setup-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let home = base.join("home");
    let project = base.join("project");
    let binary = base.join("bin").join("ukma.exe");
    std::fs::create_dir_all(home.join(".claude")).expect("home");
    std::fs::create_dir_all(&project).expect("project");

    let gateway = default_gateway();
    let install_line = [
        "install".to_string(),
        "--target".into(),
        "claude-code".into(),
        "--home".into(),
        home.display().to_string(),
        "--cwd".into(),
        project.display().to_string(),
        "--binary".into(),
        binary.display().to_string(),
        // `--yes` keeps this test on the documented non-interactive path
        // in every environment: the in-process call inherits the test
        // harness's stdin, and a console-attached-but-piped stdin makes
        // the TTY gate detect an interactive terminal that dialoguer then
        // cannot actually prompt on (a named refusal, not a hang).
        "--yes".into(),
    ];
    let report = run(
        &gateway,
        &ukma_cli::parse(&install_line).expect("parses"),
        None,
    )
    .expect("install prints a report");
    assert!(report.contains("claude-code"), "{report}");
    assert!(report.contains("configured"), "{report}");
    let config = std::fs::read_to_string(home.join(".claude.json")).expect("config");
    assert!(
        config.contains("ukma"),
        "the MCP entry is written: {config}"
    );

    let uninstall_line = [
        "uninstall".to_string(),
        "--target".into(),
        "claude-code".into(),
        "--home".into(),
        home.display().to_string(),
        "--cwd".into(),
        project.display().to_string(),
        "--binary".into(),
        binary.display().to_string(),
        "--yes".into(),
    ];
    let report = run(
        &gateway,
        &ukma_cli::parse(&uninstall_line).expect("parses"),
        None,
    )
    .expect("uninstall prints a report");
    assert!(report.contains("removed"), "{report}");
    let config = home.join(".claude.json");
    assert!(
        !config.exists()
            || !std::fs::read_to_string(&config)
                .expect("config")
                .contains("ukma"),
        "the MCP entry is gone (an emptied installer file is removed)"
    );

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn uninstall_removes_the_cli_by_default_and_keeps_it_with_keep_cli() {
    let base = std::env::temp_dir().join(format!("ukma-cli-uninstall-cli-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let home = base.join("home");
    let project = base.join("project");
    let binary = base.join("bin").join("ukma.exe");
    std::fs::create_dir_all(home.join(".claude")).expect("home");
    std::fs::create_dir_all(project.clone()).expect("project");
    std::fs::create_dir_all(binary.parent().expect("bin")).expect("bin");
    std::fs::write(&binary, b"fake-binary").expect("seed the binary");

    let gateway = default_gateway();
    let base_args = |verb: &str| {
        vec![
            verb.to_string(),
            "--target".into(),
            "claude-code".into(),
            "--home".into(),
            home.display().to_string(),
            "--cwd".into(),
            project.display().to_string(),
            "--binary".into(),
            binary.display().to_string(),
        ]
    };
    // `--yes`: same deterministic non-interactive path as the other
    // install test (the in-process TTY gate would otherwise depend on
    // the test harness's stdin).
    let mut install_line = base_args("install");
    install_line.push("--yes".into());
    run(
        &gateway,
        &ukma_cli::parse(&install_line).expect("parses"),
        None,
    )
    .expect("install");

    // CodeGraph parity: a bare `uninstall --yes` takes the CLI with it.
    let mut line = base_args("uninstall");
    line.push("--yes".into());
    let report = run(&gateway, &ukma_cli::parse(&line).expect("parses"), None)
        .expect("uninstall prints a report");
    assert!(report.contains("cli"), "{report}");
    assert!(
        !binary.exists(),
        "the default uninstall removes the binary: {report}"
    );

    // `--keep-cli` keeps it, which is the opt-out CodeGraph documents.
    std::fs::write(&binary, b"fake-binary").expect("re-seed");
    let mut line = base_args("uninstall");
    line.push("--yes".into());
    line.push("--keep-cli".into());
    run(&gateway, &ukma_cli::parse(&line).expect("parses"), None).expect("uninstall");
    assert!(binary.is_file(), "--keep-cli keeps the binary");

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn init_and_uninit_run_end_to_end_against_a_scratch_project() {
    let base = std::env::temp_dir().join(format!("ukma-cli-init-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("project");
    std::fs::write(base.join("main.rs"), "fn main() {}\n").expect("seed");

    let gateway = default_gateway();
    let line = ["init".to_string(), base.display().to_string()];
    let report = run(&gateway, &ukma_cli::parse(&line).expect("parses"), None).expect("init");
    assert!(report.contains("revision"), "{report}");
    assert!(report.contains("created"), "{report}");
    assert!(base.join(".ukma/project.json").is_file());
    assert!(base.join(".ukma/index.db").is_file());

    let line = [
        "uninit".to_string(),
        base.display().to_string(),
        "--yes".into(),
    ];
    let report = run(&gateway, &ukma_cli::parse(&line).expect("parses"), None).expect("uninit");
    assert!(report.contains("removed"), "{report}");
    assert!(!base.join(".ukma").exists());

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn sync_and_status_run_end_to_end_against_a_scratch_project() {
    let base = std::env::temp_dir().join(format!("ukma-cli-cache-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("project");
    std::fs::write(base.join("main.rs"), "fn main() {}\n").expect("seed");
    let root = base.display().to_string();
    let gateway = default_gateway();

    let output = run(
        &gateway,
        &ukma_cli::parse(&["init".to_string(), root.clone()]).expect("parse"),
        None,
    )
    .expect("init");
    assert!(output.contains("snapshot "), "{output}");
    assert!(output.contains("index.db"), "{output}");
    assert!(base.join(".ukma/index.db").is_file());

    let status = run(
        &gateway,
        &ukma_cli::parse(&["status".to_string(), root.clone()]).expect("parse"),
        None,
    )
    .expect("status");
    assert!(status.contains("up to date"), "{status}");

    std::fs::write(base.join("main.rs"), "fn main() { main(); }\n").expect("edit");
    let status = run(
        &gateway,
        &ukma_cli::parse(&["status".to_string(), root.clone()]).expect("parse"),
        None,
    )
    .expect("status");
    assert!(status.contains("### Pending sync:"), "{status}");
    assert!(status.contains("modified  main.rs"), "{status}");

    let synced = run(
        &gateway,
        &ukma_cli::parse(&["sync".to_string(), root.clone()]).expect("parse"),
        None,
    )
    .expect("sync");
    assert!(synced.contains("1 modified"), "{synced}");
    assert!(synced.contains("1 of 1 files"), "{synced}");

    let again = run(
        &gateway,
        &ukma_cli::parse(&["sync".to_string(), root.clone()]).expect("parse"),
        None,
    )
    .expect("sync");
    assert!(again.contains("nothing to read"), "{again}");

    let forced = run(
        &gateway,
        &ukma_cli::parse(&["sync".to_string(), root.clone(), "--force".into()]).expect("parse"),
        None,
    )
    .expect("forced sync");
    assert!(forced.contains("full rescan"), "{forced}");

    // `--verify` hashes every file, so the report says so.
    let verified = run(
        &gateway,
        &ukma_cli::parse(&["status".to_string(), root.clone(), "--verify".into()]).expect("parse"),
        None,
    )
    .expect("verified status");
    assert!(verified.contains("file(s) hashed by content"), "{verified}");

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn daemon_status_reports_a_stopped_daemon_and_rejects_unknown_commands() {
    let base = std::env::temp_dir().join(format!("ukma-cli-daemon-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("project");
    std::fs::write(base.join("main.rs"), "fn main() {}\n").expect("seed");
    let root = base.display().to_string();
    let gateway = default_gateway();

    run(
        &gateway,
        &ukma_cli::parse(&["init".to_string(), root.clone()]).expect("parse"),
        None,
    )
    .expect("init");

    let status = run(
        &gateway,
        &ukma_cli::parse(&["daemon".to_string(), "status".into(), root.clone()]).expect("parse"),
        None,
    )
    .expect("status");
    assert!(status.contains("daemon    not running"), "{status}");
    assert!(status.contains("ukma daemon start"), "{status}");

    let stopped = run(
        &gateway,
        &ukma_cli::parse(&["daemon".to_string(), "stop".into(), root.clone()]).expect("parse"),
        None,
    )
    .expect("stop");
    assert!(stopped.contains("not running"), "{stopped}");

    let error = run(
        &gateway,
        &ukma_cli::parse(&["daemon".to_string(), "nope".into(), root.clone()]).expect("parse"),
        None,
    )
    .expect_err("an unknown daemon command is a usage error");
    assert!(
        error.to_string().contains("unknown daemon command"),
        "{error}"
    );

    // `ukma status` names the daemon too, so a stale warm index is visible.
    let report = run(
        &gateway,
        &ukma_cli::parse(&["status".to_string(), root.clone()]).expect("parse"),
        None,
    )
    .expect("status");
    assert!(report.contains("daemon    not running"), "{report}");

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn status_without_a_project_reports_no_snapshot() {
    let base = std::env::temp_dir().join(format!("ukma-cli-nostatus-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("dir");
    let gateway = default_gateway();
    let status = run(
        &gateway,
        &ukma_cli::parse(&["status".to_string(), base.display().to_string()]).expect("parse"),
        None,
    )
    .expect("status");
    assert!(status.contains("snapshot  none"), "{status}");
    assert!(status.contains("run `ukma init`"), "{status}");
    let _ = std::fs::remove_dir_all(&base);
}

/// The `ukma import` e2e (S11-S10): import a chat-log file, search the
/// imported content back, and verify a re-import is an idempotent no-op.
fn import_file(label: &str, content: &str) -> String {
    let dir = std::env::temp_dir().join(format!("ukma-cli-import-{label}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let file = dir.join("history.json");
    std::fs::write(&file, content).expect("file");
    file.to_string_lossy().into_owned()
}

#[test]
fn import_a_chat_log_then_search_the_imported_content_and_replay_is_a_noop() {
    let content = r#"[{"role": "user", "content": "imported-needle-42", "sessionId": "log-s1"}]"#;
    let file = import_file("e2e", content);
    let parsed = format!("import {file}");
    let gateway = default_gateway();
    let first = run(&gateway, &parse(&parsed), None).expect("import runs");
    let receipt: serde_json::Value = serde_json::from_str(&first).expect("receipt JSON");
    assert_eq!(receipt["data"]["changed"], true, "{first}");
    assert_eq!(receipt["data"]["idempotent_replay"], false, "{first}");
    assert_eq!(receipt["data"]["format"], "claude_code", "{first}");

    // The imported turn is searchable through `memory.search` (the JSON body
    // must be one CLI token, hence the space-free marker).
    let search = run(
        &gateway,
        &parse(r#"call memory.search {"query":{"query":"imported-needle-42","kinds":[],"max_results":20,"detail":"full","max_tokens":400}}"#),
        None,
    )
    .expect("search runs");
    assert!(search.contains("imported-needle-42"), "{search}");

    // Re-importing the same file is an idempotent no-op (the default key is
    // derived from the content hash).
    let replay = run(&gateway, &parse(&parsed), None).expect("re-import runs");
    let replay: serde_json::Value = serde_json::from_str(&replay).expect("receipt JSON");
    assert_eq!(replay["data"]["changed"], false, "{replay}");
    assert_eq!(replay["data"]["idempotent_replay"], true, "{replay}");
    assert_eq!(
        replay["data"]["provenance"]["import_key"], replay["data"]["import_key"],
        "a replay returns the original provenance"
    );
    let _ = std::fs::remove_dir_all(
        std::env::temp_dir().join(format!("ukma-cli-import-e2e-{}", std::process::id())),
    );
}

#[test]
fn import_a_malformed_file_is_an_api_failure() {
    let file = import_file("malformed", "this is not a chat log at all");
    let gateway = default_gateway();
    let error = run(&gateway, &parse(&format!("import {file}")), None)
        .expect_err("a malformed log must not import");
    match error {
        CliError::Api { code, .. } => assert_eq!(code, "INVALID_SCHEMA", "{code}"),
        other => panic!("expected an API error, got {other:?}"),
    }
}

#[test]
fn import_preview_writes_nothing_and_an_explicit_key_conflicts_on_a_different_content() {
    let gateway = default_gateway();
    let first_file = import_file("preview", r#"[{"role": "user", "content": "one"}]"#);
    let preview = run(
        &gateway,
        &parse(&format!(
            "import {first_file} --import-key k1 --import-preview"
        )),
        None,
    )
    .expect("preview runs");
    let preview: serde_json::Value = serde_json::from_str(&preview).expect("receipt JSON");
    assert_eq!(preview["data"]["changed"], false, "{preview}");
    assert_eq!(
        preview["data"]["provenance"],
        serde_json::Value::Null,
        "{preview}"
    );
    let real = run(
        &gateway,
        &parse(&format!("import {first_file} --import-key k1")),
        None,
    )
    .expect("the real import after a preview");
    let real: serde_json::Value = serde_json::from_str(&real).expect("receipt JSON");
    assert_eq!(real["data"]["changed"], true, "{real}");

    // A different content under the same consumed key is a conflict.
    let other_file = import_file("conflict", r#"[{"role": "user", "content": "two"}]"#);
    let conflict = run(
        &gateway,
        &parse(&format!("import {other_file} --import-key k1")),
        None,
    )
    .expect_err("same key, different content must conflict");
    match conflict {
        CliError::Api { code, .. } => assert_eq!(code, "IDEMPOTENCY_CONFLICT", "{code}"),
        other => panic!("expected an API error, got {other:?}"),
    }
    let _ = std::fs::remove_dir_all(
        std::env::temp_dir().join(format!("ukma-cli-import-preview-{}", std::process::id())),
    );
    let _ = std::fs::remove_dir_all(
        std::env::temp_dir().join(format!("ukma-cli-import-conflict-{}", std::process::id())),
    );
}

// ---------------------------------------------------------------------------
// Authorization / version dimensions (the 5-dimension acceptance set)
// ---------------------------------------------------------------------------

/// Authorization: a scope the operation does not require is a refusal before
/// any handler runs (the dev gateway denies when a required scope is not
/// granted, the same shared path the other surfaces use).
#[test]
fn a_call_with_a_scope_the_operation_does_not_require_is_refused() {
    let gateway = default_gateway();
    let error = run(
        &gateway,
        &parse("call memory.store_episode {} --scope wrong:scope"),
        None,
    )
    .expect_err("a foreign scope is refused before the handler");
    match error {
        CliError::Api { code, .. } => assert_eq!(code, "FORBIDDEN", "{code}"),
        other => panic!("expected an API refusal, got {other:?}"),
    }
}

/// Version: the CLI pins `1.2.3` on every envelope (no flag changes it), so
/// the in-band assertion is the version guarantee. The negative path (a wrong
/// major is refused) is the shared `gateway.dispatch` check covered by the
/// stdio surface's `the_version_check_rejects_a_wrong_api_major`.
#[test]
fn the_cli_envelope_carries_the_pinned_api_version() {
    let output = output("call system.capabilities {}");
    let compact = output.replace(char::is_whitespace, "");
    assert!(
        compact.contains("\"api_version\":\"1.2.3\""),
        "the envelope version is reported: {output}"
    );
}

/// `--profile`: a name outside the closed set is a usage refusal; a valid
/// name selects the surface profile (default: `all`).
#[test]
fn the_profile_flag_validates_the_name_and_selects_the_surface() {
    let error = ukma_cli::parse(&args("--mcp --profile bogus"))
        .expect_err("an unknown profile is a usage error");
    assert_eq!(exit_code(&error), 2);
    assert_eq!(parse("--mcp").tool_profile(), ToolProfile::All);
    assert_eq!(
        parse("--mcp --profile core").tool_profile(),
        ToolProfile::Core
    );
}
