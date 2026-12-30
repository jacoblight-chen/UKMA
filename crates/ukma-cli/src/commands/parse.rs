//! Argument parsing for the `ukma` command line (parse, take).

use crate::{CliError, Options, Parsed};

/// Parse the command line.
pub fn parse(args: &[String]) -> Result<Parsed, CliError> {
    let mut parsed = Parsed {
        positional: Vec::new(),
        options: Options::default(),
        run_tool: None,
        tool_args: None,
        mcp: false,
        worker_once: false,
        worker_loop: false,
        worker_interval: None,
        worker_db: None,
        worker_owner: None,
        worker_kinds: Vec::new(),
        worker_backup_interval: None,
        worker_backup_retention: None,
        hook_event: None,
        hook_target: None,
        hook_platform: None,
        lsp: false,
        index_cwd: None,
        workspaces: Vec::new(),
        excludes: Vec::new(),
        max_files: None,
        profile: None,
        watch: false,
        no_cache: false,
        no_documents: false,
        derive_tenant: false,
        online: false,
        split_identifiers: None,
        full_body: None,
        graph_only: false,
        embedding_model: None,
        domain: None,
        help: false,
        version: false,
        targets: Vec::new(),
        dry_run: false,
        yes: false,
        keep_cli: false,
        remove_cli: false,
        check: false,
        verify: false,
        from: None,
        manifest: None,
        sha256: None,
        install_dir: None,
        rules: None,
        force: false,
        binary: None,
        home: None,
        cwd: None,
        import_key: None,
        import_preview: false,
        probe: false,
        llm_list_presets: false,
        llm_show: false,
        llm_check: false,
        llm_config: None,
        llm_base_url: None,
        llm_api_key: None,
        llm_model: None,
        llm_timeout_secs: None,
        db_show: false,
        db_list_engines: false,
        db_connection_id: None,
        db_engine: None,
        db_endpoint: None,
        db_database: None,
        db_credential_env: None,
        db_remove: None,
        chat_code: None,
        chat_revision: None,
        chat_symbols: Vec::new(),
        chat_intent: None,
        chat_evolve: false,
        chat_review: None,
    };
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--tenant" => {
                parsed.options.tenant_id = take(args, &mut index, "--tenant")?;
            }
            "--project" => {
                parsed.options.project_id = take(args, &mut index, "--project")?;
            }
            "--principal" => {
                parsed.options.principal_id = take(args, &mut index, "--principal")?;
            }
            "--session-id" => {
                parsed.options.session_id = Some(take(args, &mut index, "--session-id")?);
            }
            "--scope" => {
                parsed
                    .options
                    .scopes
                    .push(take(args, &mut index, "--scope")?);
            }
            "--run-tool" => {
                let tool = take(args, &mut index, "--run-tool")?;
                if parsed.run_tool.is_some() {
                    return Err(CliError::Usage("only one --run-tool is allowed".into()));
                }
                parsed.run_tool = Some(tool);
            }
            "--tool-args" => {
                let tool_args = take(args, &mut index, "--tool-args")?;
                if parsed.tool_args.is_some() {
                    return Err(CliError::Usage("only one --tool-args is allowed".into()));
                }
                parsed.tool_args = Some(tool_args);
            }
            "--mcp" => {
                if parsed.lsp {
                    return Err(CliError::Usage(
                        "--mcp cannot be combined with --lsp".into(),
                    ));
                }
                parsed.mcp = true;
            }
            "--lsp" => {
                if parsed.mcp {
                    return Err(CliError::Usage(
                        "--lsp cannot be combined with --mcp".into(),
                    ));
                }
                parsed.lsp = true;
            }
            "--index-cwd" => {
                let path = take(args, &mut index, "--index-cwd")?;
                if parsed.index_cwd.is_some() {
                    return Err(CliError::Usage("only one --index-cwd is allowed".into()));
                }
                parsed.index_cwd = Some(path);
            }
            "--domain" => {
                let domain = take(args, &mut index, "--domain")?;
                if parsed.domain.is_some() {
                    return Err(CliError::Usage("only one --domain is allowed".into()));
                }
                parsed.domain = Some(domain);
            }
            "--workspace" => {
                parsed
                    .workspaces
                    .push(take(args, &mut index, "--workspace")?);
            }
            "--exclude" => {
                parsed.excludes.push(take(args, &mut index, "--exclude")?);
            }
            "--max-files" => {
                let raw = take(args, &mut index, "--max-files")?;
                let max_files = raw.parse::<usize>().map_err(|_| {
                    CliError::Usage("--max-files must be a non-negative integer".into())
                })?;
                if parsed.max_files.is_some() {
                    return Err(CliError::Usage("only one --max-files is allowed".into()));
                }
                parsed.max_files = Some(max_files);
            }
            "--profile" => {
                let profile = take(args, &mut index, "--profile")?;
                if !ukma_mcp::ToolProfile::NAMES.contains(&profile.as_str()) {
                    return Err(CliError::Usage(
                        "--profile must be one of all, core, graph, memory, security".into(),
                    ));
                }
                if parsed.profile.is_some() {
                    return Err(CliError::Usage("only one --profile is allowed".into()));
                }
                parsed.profile = Some(profile);
            }
            "--watch" => {
                parsed.watch = true;
            }
            "--once" => {
                parsed.worker_once = true;
            }
            "--loop" => {
                parsed.worker_loop = true;
            }
            "--interval" => {
                let value = take(args, &mut index, "--interval")?;
                let seconds: u64 = value.parse().map_err(|_| {
                    CliError::Usage("--interval must be a whole number of seconds".into())
                })?;
                if seconds == 0 {
                    return Err(CliError::Usage("--interval must be at least 1".into()));
                }
                parsed.worker_interval = Some(seconds);
            }
            "--db" => {
                parsed.worker_db = Some(take(args, &mut index, "--db")?);
            }
            "--owner" => {
                parsed.worker_owner = Some(take(args, &mut index, "--owner")?);
            }
            "--kind" => {
                parsed.worker_kinds.push(take(args, &mut index, "--kind")?);
            }
            "--event" => {
                parsed.hook_event = Some(take(args, &mut index, "--event")?);
            }
            "--hook-target" => {
                parsed.hook_target = Some(take(args, &mut index, "--hook-target")?);
            }
            "--platform" => {
                parsed.hook_platform = Some(take(args, &mut index, "--platform")?);
            }
            "--backup-interval" => {
                let raw = take(args, &mut index, "--backup-interval")?;
                let seconds: u64 = raw.parse().map_err(|_| {
                    CliError::Usage(format!("--backup-interval expects seconds, got `{raw}`"))
                })?;
                if seconds == 0 {
                    return Err(CliError::Usage(
                        "--backup-interval must be at least 1".into(),
                    ));
                }
                parsed.worker_backup_interval = Some(seconds);
            }
            "--backup-retention" => {
                let raw = take(args, &mut index, "--backup-retention")?;
                let count: usize = raw.parse().map_err(|_| {
                    CliError::Usage(format!("--backup-retention expects a count, got `{raw}`"))
                })?;
                if count == 0 {
                    return Err(CliError::Usage(
                        "--backup-retention must be at least 1".into(),
                    ));
                }
                parsed.worker_backup_retention = Some(count);
            }
            "--no-cache" => {
                parsed.no_cache = true;
            }
            "--no-documents" => {
                parsed.no_documents = true;
            }
            "--derive-tenant" => {
                parsed.derive_tenant = true;
            }
            "--verify" => {
                parsed.verify = true;
            }
            "--online" => {
                parsed.online = true;
            }
            "--split-identifiers" => {
                parsed.split_identifiers = Some(true);
            }
            "--no-split-identifiers" => {
                parsed.split_identifiers = Some(false);
            }
            "--full-body-embedding" => {
                parsed.full_body = Some(true);
            }
            "--no-full-body-embedding" => {
                parsed.full_body = Some(false);
            }
            "--graph-only" => {
                parsed.graph_only = true;
            }
            "--embedding-model" => {
                let model = take(args, &mut index, "--embedding-model")?;
                if ukma_mcp::EmbeddingModel::from_name(&model).is_none() {
                    return Err(CliError::Usage(
                        "--embedding-model must be one of bge-small, jina-code-v2, granite-97m, qwen3-embedding-0.6b-int8, bge-m3-int8, static (aliases: static-code, model2vec)"
                            .into(),
                    ));
                }
                if parsed.embedding_model.is_some() {
                    return Err(CliError::Usage(
                        "only one --embedding-model is allowed".into(),
                    ));
                }
                parsed.embedding_model = Some(model);
            }
            "--help" | "-h" => {
                parsed.help = true;
            }
            "--version" | "-V" => {
                parsed.version = true;
            }
            "--target" => parsed.targets.push(take(args, &mut index, "--target")?),
            "--dry-run" => {
                parsed.dry_run = true;
            }
            "--yes" | "-y" => {
                parsed.yes = true;
            }
            "--keep-cli" => {
                parsed.keep_cli = true;
            }
            "--remove-cli" => {
                parsed.remove_cli = true;
            }
            "--check" => {
                parsed.check = true;
            }
            "--from" => {
                let from = take(args, &mut index, "--from")?;
                if parsed.from.is_some() {
                    return Err(CliError::Usage("only one --from is allowed".into()));
                }
                parsed.from = Some(from);
            }
            "--manifest" => {
                let manifest = take(args, &mut index, "--manifest")?;
                if parsed.manifest.is_some() {
                    return Err(CliError::Usage("only one --manifest is allowed".into()));
                }
                parsed.manifest = Some(manifest);
            }
            "--sha256" => {
                let sha256 = take(args, &mut index, "--sha256")?;
                if parsed.sha256.is_some() {
                    return Err(CliError::Usage("only one --sha256 is allowed".into()));
                }
                parsed.sha256 = Some(sha256);
            }
            "--install-dir" => {
                let dir = take(args, &mut index, "--install-dir")?;
                if parsed.install_dir.is_some() {
                    return Err(CliError::Usage("only one --install-dir is allowed".into()));
                }
                parsed.install_dir = Some(dir);
            }
            "--rules" => {
                parsed.rules = Some(true);
            }
            "--no-rules" => {
                parsed.rules = Some(false);
            }
            "--force" => {
                parsed.force = true;
            }
            "--binary" => {
                let binary = take(args, &mut index, "--binary")?;
                if parsed.binary.is_some() {
                    return Err(CliError::Usage("only one --binary is allowed".into()));
                }
                parsed.binary = Some(binary);
            }
            "--home" => {
                let home = take(args, &mut index, "--home")?;
                if parsed.home.is_some() {
                    return Err(CliError::Usage("only one --home is allowed".into()));
                }
                parsed.home = Some(home);
            }
            "--cwd" => {
                let cwd = take(args, &mut index, "--cwd")?;
                if parsed.cwd.is_some() {
                    return Err(CliError::Usage("only one --cwd is allowed".into()));
                }
                parsed.cwd = Some(cwd);
            }
            "--import-key" => {
                let key = take(args, &mut index, "--import-key")?;
                if parsed.import_key.is_some() {
                    return Err(CliError::Usage("only one --import-key is allowed".into()));
                }
                parsed.import_key = Some(key);
            }
            "--import-preview" => {
                parsed.import_preview = true;
            }
            "--probe" => {
                parsed.probe = true;
            }
            "--list-presets" => {
                parsed.llm_list_presets = true;
            }
            "--show" => {
                // Command-scoped: `llm-setup` reads llm_show, `db-setup` reads
                // db_show. Parsing is global, so both mirror the flag.
                parsed.llm_show = true;
                parsed.db_show = true;
            }
            "--llm-check" => {
                parsed.llm_check = true;
            }
            "--config" => {
                let config = take(args, &mut index, "--config")?;
                if parsed.llm_config.is_some() {
                    return Err(CliError::Usage("only one --config is allowed".into()));
                }
                parsed.llm_config = Some(config);
            }
            "--base-url" => {
                let base_url = take(args, &mut index, "--base-url")?;
                if parsed.llm_base_url.is_some() {
                    return Err(CliError::Usage("only one --base-url is allowed".into()));
                }
                parsed.llm_base_url = Some(base_url);
            }
            "--api-key" => {
                let api_key = take(args, &mut index, "--api-key")?;
                if parsed.llm_api_key.is_some() {
                    return Err(CliError::Usage("only one --api-key is allowed".into()));
                }
                parsed.llm_api_key = Some(api_key);
            }
            "--model" => {
                let model = take(args, &mut index, "--model")?;
                if parsed.llm_model.is_some() {
                    return Err(CliError::Usage("only one --model is allowed".into()));
                }
                parsed.llm_model = Some(model);
            }
            "--timeout-secs" => {
                let raw = take(args, &mut index, "--timeout-secs")?;
                let timeout: u64 = raw.parse().map_err(|_| {
                    CliError::Usage(format!("--timeout-secs: `{raw}` is not a number"))
                })?;
                if parsed.llm_timeout_secs.is_some() {
                    return Err(CliError::Usage("only one --timeout-secs is allowed".into()));
                }
                parsed.llm_timeout_secs = Some(timeout);
            }
            "--list-engines" => {
                parsed.db_list_engines = true;
            }
            "--connection-id" => {
                let id = take(args, &mut index, "--connection-id")?;
                if parsed.db_connection_id.is_some() {
                    return Err(CliError::Usage(
                        "only one --connection-id is allowed".into(),
                    ));
                }
                parsed.db_connection_id = Some(id);
            }
            "--engine" => {
                let engine = take(args, &mut index, "--engine")?;
                if parsed.db_engine.is_some() {
                    return Err(CliError::Usage("only one --engine is allowed".into()));
                }
                parsed.db_engine = Some(engine);
            }
            "--endpoint" => {
                let endpoint = take(args, &mut index, "--endpoint")?;
                if parsed.db_endpoint.is_some() {
                    return Err(CliError::Usage("only one --endpoint is allowed".into()));
                }
                parsed.db_endpoint = Some(endpoint);
            }
            "--database" => {
                let database = take(args, &mut index, "--database")?;
                if parsed.db_database.is_some() {
                    return Err(CliError::Usage("only one --database is allowed".into()));
                }
                parsed.db_database = Some(database);
            }
            "--credential-env" => {
                let name = take(args, &mut index, "--credential-env")?;
                if parsed.db_credential_env.is_some() {
                    return Err(CliError::Usage(
                        "only one --credential-env is allowed".into(),
                    ));
                }
                parsed.db_credential_env = Some(name);
            }
            "--remove" => {
                let id = take(args, &mut index, "--remove")?;
                if parsed.db_remove.is_some() {
                    return Err(CliError::Usage("only one --remove is allowed".into()));
                }
                parsed.db_remove = Some(id);
            }
            "--code" => {
                let repo = take(args, &mut index, "--code")?;
                if parsed.chat_code.is_some() {
                    return Err(CliError::Usage("only one --code is allowed".into()));
                }
                parsed.chat_code = Some(repo);
            }
            "--revision" => {
                let revision = take(args, &mut index, "--revision")?;
                if parsed.chat_revision.is_some() {
                    return Err(CliError::Usage("only one --revision is allowed".into()));
                }
                parsed.chat_revision = Some(revision);
            }
            "--symbol" => {
                parsed
                    .chat_symbols
                    .push(take(args, &mut index, "--symbol")?);
            }
            "--intent" => {
                let intent = take(args, &mut index, "--intent")?;
                match intent.as_str() {
                    "explain" | "modify" | "debug" | "test" => {}
                    _ => {
                        return Err(CliError::Usage(format!(
                            "--intent must be one of explain, modify, debug, test (got `{intent}`)"
                        )))
                    }
                }
                if parsed.chat_intent.is_some() {
                    return Err(CliError::Usage("only one --intent is allowed".into()));
                }
                parsed.chat_intent = Some(intent);
            }
            "--evolve" => {
                parsed.chat_evolve = true;
            }
            "--review" => {
                let review = take(args, &mut index, "--review")?;
                if parsed.chat_review.is_some() {
                    return Err(CliError::Usage("only one --review is allowed".into()));
                }
                parsed.chat_review = Some(review);
            }
            other => parsed.positional.push(other.to_string()),
        }
        index += 1;
    }
    Ok(parsed)
}

pub(crate) fn take(args: &[String], index: &mut usize, flag: &str) -> Result<String, CliError> {
    *index += 1;
    args.get(*index)
        .cloned()
        .ok_or_else(|| CliError::Usage(format!("{flag} needs a value")))
}
