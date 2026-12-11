//! Installer target coverage for the S07 targets added in the Phase-10 gap
//! closure (G-107): `qwen-code`, `kimi-code`, `qoder`, `pi`, `ibm-bob`,
//! `factory-droid`, `grok-build`, `dsh` and `copilot-jetbrains`.
//!
//! Every test points a [`SetupContext`] at its own scratch directory, so no
//! real agent configuration, home directory or project is touched, and the
//! tests are safe to run in parallel.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{json, Value};

use ukma_cli::setup::install::{self, Action, InstallRequest, UninstallRequest};
use ukma_cli::setup::SetupContext;

/// A scratch directory tree with a home, a project and a binary path.
struct Scratch {
    root: PathBuf,
}

impl Scratch {
    fn new(tag: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let unique = COUNTER.fetch_add(1, Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!(
            "ukma-targets-{tag}-{}-{unique}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("home")).expect("scratch home");
        fs::create_dir_all(root.join("project")).expect("scratch project");
        Self { root }
    }

    fn home(&self) -> PathBuf {
        self.root.join("home")
    }

    fn project(&self) -> PathBuf {
        self.root.join("project")
    }

    fn binary(&self) -> PathBuf {
        self.root.join("bin").join(SetupContext::binary_name())
    }

    fn context(&self) -> SetupContext {
        SetupContext {
            home: self.home(),
            cwd: self.project(),
            binary: self.binary(),
        }
    }

    fn read(&self, path: &Path) -> String {
        fs::read_to_string(path).unwrap_or_else(|error| {
            panic!("cannot read {:?}: {error}", path.as_os_str());
        })
    }

    fn json(&self, path: &Path) -> Value {
        serde_json::from_str(&self.read(path)).unwrap_or_else(|error| {
            panic!("{} is not JSON: {error}", path.display());
        })
    }

    fn touch_dir(&self, relative: &str) {
        fs::create_dir_all(self.home().join(relative)).expect("scratch dir");
    }

    /// Write a seed file under the home, creating the parent directory.
    fn write_at(&self, relative: &str, content: &str) -> PathBuf {
        let path = self.home().join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("scratch dir");
        }
        fs::write(&path, content).expect("seed");
        path
    }

    /// The `mcpServers` (or `servers`) entry UKMA writes, for the given
    /// container; panics when the entry is missing.
    fn server(&self, path: &Path, container: &str) -> Value {
        let doc = self.json(path);
        doc[container]
            .get("ukma")
            .cloned()
            .expect("the managed entry is missing")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn targets(list: &[&str]) -> Vec<String> {
    list.iter().map(|id| id.to_string()).collect()
}

fn install_target(ctx: &SetupContext, id: &str) -> ukma_cli::setup::install::InstallReport {
    install::install(
        ctx,
        &InstallRequest {
            targets: targets(&[id]),
            ..InstallRequest::default()
        },
    )
    .expect("install")
}

fn uninstall_target(ctx: &SetupContext, id: &str) -> ukma_cli::setup::install::InstallReport {
    install::uninstall(
        ctx,
        &UninstallRequest {
            targets: targets(&[id]),
            yes: true,
            ..UninstallRequest::default()
        },
    )
    .expect("uninstall")
}

/// The entry shape every bare-stdio target must write: `command` + the two
/// `--mcp` args, and no `type` field.
fn assert_bare_stdio(entry: &Value, binary: &Path) {
    assert_eq!(
        entry["command"],
        json!(binary.display().to_string()),
        "the entry points at the ukma binary"
    );
    assert_eq!(
        entry["args"],
        json!(["--mcp", "--index-cwd", "."]),
        "the entry starts the MCP server"
    );
    assert!(
        entry.get("type").is_none(),
        "bare-stdio targets do not document the transport"
    );
}

// ------------------------------------------------------------- qwen-code ---

#[test]
fn qwen_code_wires_settings_json_and_its_rules_file() {
    let scratch = Scratch::new("qwen");
    let ctx = scratch.context();
    let settings = scratch.write_at(
        ".qwen/settings.json",
        r#"{"theme": "dark", "model": "qwen3-coder"}"#,
    );

    let report = install_target(&ctx, "qwen-code");
    assert_eq!(report.count(Action::Updated), 1, "{}", report.text());

    let entry = scratch.server(&settings, "mcpServers");
    assert_bare_stdio(&entry, &ctx.binary);
    let doc = scratch.json(&settings);
    assert_eq!(doc["theme"], json!("dark"), "user keys are preserved");

    let rules = scratch.home().join(".qwen/QWEN.md");
    assert!(rules.is_file(), "the rules file is written");
    assert!(scratch
        .read(&rules)
        .contains("code graph rules (Qwen Code)"));

    // Idempotent: a second run changes nothing.
    let again = install_target(&ctx, "qwen-code");
    assert_eq!(again.count(Action::Unchanged), 1, "{}", again.text());

    // Uninstall is symmetric.
    let gone = uninstall_target(&ctx, "qwen-code");
    assert_eq!(gone.count(Action::Removed), 1, "{}", gone.text());
    assert!(!scratch.home().join(".qwen/QWEN.md").exists());
    let doc = scratch.json(&settings);
    assert!(
        doc["mcpServers"].get("ukma").is_none(),
        "the entry is removed"
    );
    assert_eq!(
        doc["theme"],
        json!("dark"),
        "user keys survive the uninstall"
    );
}

// ------------------------------------------------------------- kimi-code ---

#[test]
fn kimi_code_wires_mcp_json_and_its_rules_file() {
    let scratch = Scratch::new("kimi");
    let ctx = scratch.context();
    let mcp = scratch.write_at(
        ".kimi-code/mcp.json",
        r#"{"mcpServers": {"other": {"command": "other"}}}"#,
    );

    let report = install_target(&ctx, "kimi-code");
    assert_eq!(report.count(Action::Updated), 1, "{}", report.text());

    let entry = scratch.server(&mcp, "mcpServers");
    assert_bare_stdio(&entry, &ctx.binary);
    assert_eq!(
        scratch.json(&mcp)["mcpServers"]["other"]["command"],
        json!("other"),
        "the user's server is preserved"
    );
    let rules = scratch.home().join(".kimi-code/AGENTS.md");
    assert!(rules.is_file(), "the rules file is written");

    let again = install_target(&ctx, "kimi-code");
    assert_eq!(again.count(Action::Unchanged), 1, "{}", again.text());

    let gone = uninstall_target(&ctx, "kimi-code");
    assert_eq!(gone.count(Action::Removed), 1, "{}", gone.text());
    assert!(
        scratch.json(&mcp)["mcpServers"].get("ukma").is_none(),
        "the entry is removed"
    );
    assert!(
        !scratch.home().join(".kimi-code/AGENTS.md").exists(),
        "the unmodified rules file is removed"
    );
}

// ----------------------------------------------------------------- qoder ---

#[test]
fn qoder_wires_settings_and_leaves_the_project_mcp_json_untouched() {
    let scratch = Scratch::new("qoder");
    let ctx = scratch.context();
    let settings = scratch.write_at(".qoder/settings.json", r#"{"chat": {"auto": true}}"#);
    // The project `.mcp.json` is Claude Code's local configuration: Qoder
    // deliberately does not write it, so it must survive byte-for-byte.
    let project_mcp = scratch.project().join(".mcp.json");
    fs::write(
        &project_mcp,
        r#"{"mcpServers": {"local": {"command": "local"}}}"#,
    )
    .expect("seed");

    let report = install_target(&ctx, "qoder");
    assert_eq!(report.count(Action::Updated), 1, "{}", report.text());

    let entry = scratch.server(&settings, "mcpServers");
    assert_bare_stdio(&entry, &ctx.binary);
    assert_eq!(
        scratch.json(&settings)["chat"]["auto"],
        json!(true),
        "user keys are preserved"
    );
    assert_eq!(
        fs::read_to_string(&project_mcp).expect("read"),
        r#"{"mcpServers": {"local": {"command": "local"}}}"#,
        "the project .mcp.json is untouched"
    );

    let gone = uninstall_target(&ctx, "qoder");
    assert_eq!(gone.count(Action::Removed), 1, "{}", gone.text());
    assert!(
        scratch.json(&settings)["mcpServers"].get("ukma").is_none(),
        "the entry is removed"
    );
}

// -------------------------------------------------------------------- pi ---

#[test]
fn pi_wires_direct_exposure_and_its_rules_file() {
    let scratch = Scratch::new("pi");
    let ctx = scratch.context();
    let mcp = scratch.home().join(".pi/agent/mcp.json");

    let report = install_target(&ctx, "pi");
    assert_eq!(report.count(Action::Configured), 1, "{}", report.text());

    let entry = scratch.server(&mcp, "mcpServers");
    assert_eq!(entry["command"], json!(ctx.binary.display().to_string()));
    assert_eq!(entry["args"], json!(["--mcp", "--index-cwd", "."]));
    assert_eq!(
        entry["exposure"],
        json!("direct"),
        "without it, Pi's default codemode hides the tools from the model"
    );
    let rules = scratch.home().join(".pi/agent/AGENTS.md");
    assert!(rules.is_file(), "the rules file is written");
    assert!(scratch.read(&rules).contains("code graph rules (Pi)"));

    let again = install_target(&ctx, "pi");
    assert_eq!(again.count(Action::Unchanged), 1, "{}", again.text());

    let gone = uninstall_target(&ctx, "pi");
    assert_eq!(gone.count(Action::Removed), 1, "{}", gone.text());
    let unwired = !mcp.is_file() || scratch.json(&mcp)["mcpServers"].get("ukma").is_none();
    assert!(
        unwired,
        "the entry is removed (a file that held nothing but it is removed with it)"
    );
}

// --------------------------------------------------------------- ibm-bob ---

#[test]
fn ibm_bob_wires_the_preferred_settings_file_and_uninstall_sweeps_both_names() {
    let scratch = Scratch::new("bob");
    let ctx = scratch.context();
    let canonical = scratch.home().join(".bob/settings/mcp.json");
    let legacy = scratch.home().join(".bob/settings/mcp_settings.json");
    fs::create_dir_all(canonical.parent().expect("dir")).expect("dir");
    fs::write(
        &canonical,
        r#"{"mcpServers": {"other": {"command": "other"}}}"#,
    )
    .expect("seed");
    fs::write(
        &legacy,
        r#"{"mcpServers": {"legacy": {"command": "legacy"}}}"#,
    )
    .expect("seed");

    let report = install_target(&ctx, "ibm-bob");
    assert_eq!(report.count(Action::Updated), 1, "{}", report.text());

    let entry = scratch.server(&canonical, "mcpServers");
    assert_bare_stdio(&entry, &ctx.binary);

    // The house pattern (as with antigravity): the preferred name is
    // written; the legacy name is only *swept* by the uninstall.
    assert!(
        scratch.json(&legacy)["mcpServers"].get("ukma").is_none(),
        "the legacy name is not written by the install"
    );

    let gone = uninstall_target(&ctx, "ibm-bob");
    assert_eq!(gone.count(Action::Removed), 1, "{}", gone.text());
    assert!(
        scratch.json(&canonical)["mcpServers"].get("ukma").is_none(),
        "the canonical file is unwired"
    );
    assert_eq!(
        scratch.json(&canonical)["mcpServers"]["other"]["command"],
        json!("other"),
        "user servers survive"
    );
    assert_eq!(
        scratch.json(&legacy)["mcpServers"]["legacy"]["command"],
        json!("legacy"),
        "the legacy file is untouched"
    );
}

// --------------------------------------------------------- factory-droid ---

#[test]
fn factory_droid_wires_a_stdio_typed_entry_and_its_rules_file() {
    let scratch = Scratch::new("droid");
    let ctx = scratch.context();
    let mcp = scratch.write_at(
        ".factory/mcp.json",
        r#"{"mcpServers": {"other": {"command": "other"}}}"#,
    );

    let report = install_target(&ctx, "factory-droid");
    assert_eq!(report.count(Action::Updated), 1, "{}", report.text());

    let entry = scratch.server(&mcp, "mcpServers");
    assert_eq!(entry["command"], json!(ctx.binary.display().to_string()));
    assert_eq!(entry["args"], json!(["--mcp", "--index-cwd", "."]));
    assert_eq!(
        entry["type"],
        json!("stdio"),
        "Droid documents the transport field"
    );
    let rules = scratch.home().join(".factory/AGENTS.md");
    assert!(rules.is_file(), "the rules file is written");

    let again = install_target(&ctx, "factory-droid");
    assert_eq!(again.count(Action::Unchanged), 1, "{}", again.text());

    let gone = uninstall_target(&ctx, "factory-droid");
    assert_eq!(gone.count(Action::Removed), 1, "{}", gone.text());
    assert!(
        scratch.json(&mcp)["mcpServers"].get("ukma").is_none(),
        "the entry is removed"
    );
    assert!(
        !scratch.home().join(".factory/AGENTS.md").exists(),
        "the unmodified rules file is removed"
    );
}

// ---------------------------------------------------------- grok-build ---

#[test]
fn grok_build_wires_a_toml_block_and_its_rules_file() {
    let scratch = Scratch::new("grok");
    let ctx = scratch.context();
    let toml = scratch.write_at(
        ".grok/config.toml",
        "model = \"grok-4\"\n[other]\nkey = \"value\"\n",
    );

    let report = install_target(&ctx, "grok-build");
    assert_eq!(report.count(Action::Updated), 1, "{}", report.text());

    let text = scratch.read(&toml);
    assert!(
        text.starts_with("model = \"grok-4\"\n"),
        "user content is preserved: {text}"
    );
    assert!(
        text.contains("[other]\nkey = \"value\"\n"),
        "the user's table is preserved: {text}"
    );
    assert!(
        text.contains("[mcp_servers.ukma]"),
        "the managed table is written: {text}"
    );
    assert!(
        text.contains("command = ") && text.contains("'--mcp'"),
        "the server entry is complete: {text}"
    );
    let rules = scratch.home().join(".grok/rules/UKMA.md");
    assert!(rules.is_file(), "the rules file is written");
    assert!(scratch
        .read(&rules)
        .contains("code graph rules (Grok Build)"));

    let again = install_target(&ctx, "grok-build");
    assert_eq!(again.count(Action::Unchanged), 1, "{}", again.text());

    let gone = uninstall_target(&ctx, "grok-build");
    assert_eq!(gone.count(Action::Removed), 1, "{}", gone.text());
    let after = scratch.read(&toml);
    assert!(
        !after.contains("[mcp_servers.ukma]"),
        "the managed table is removed: {after}"
    );
    assert!(
        after.contains("[other]\nkey = \"value\"\n"),
        "the user's table survives: {after}"
    );
}

// ------------------------------------------------------------------ dsh ---

#[test]
fn dsh_wires_a_patch_item_preserving_other_items_and_uninstall_is_symmetric() {
    let scratch = Scratch::new("dsh");
    let ctx = scratch.context();
    let patch = scratch.write_at(
        ".dsh/cordis.patch.yml",
        "- insert:\n    - id: mcp-other\n      name: '@deepseek-ai/other'\n      config:\n        serverName: other\n",
    );

    let report = install_target(&ctx, "dsh");
    assert_eq!(report.count(Action::Updated), 1, "{}", report.text());

    let text = scratch.read(&patch);
    assert!(
        text.contains("id: mcp-ukma"),
        "the managed item is written: {text}"
    );
    assert!(
        text.contains("serverName: ukma"),
        "the server identity is `ukma`: {text}"
    );
    assert!(
        text.contains("id: mcp-other"),
        "the user's item survives: {text}"
    );
    assert!(
        text.contains("command: '"),
        "the command is a single-quoted scalar: {text}"
    );
    assert!(
        text.starts_with("- insert:"),
        "the file stays a top-level array with the user's item first: {text}"
    );
    let rules = scratch.home().join(".dsh/AGENTS.md");
    assert!(rules.is_file(), "the rules file is written");
    assert!(scratch
        .read(&rules)
        .contains("code graph rules (DeepSeek Harness)"));

    let again = install_target(&ctx, "dsh");
    assert_eq!(again.count(Action::Unchanged), 1, "{}", again.text());

    let gone = uninstall_target(&ctx, "dsh");
    assert_eq!(gone.count(Action::Removed), 1, "{}", gone.text());
    let after = scratch.read(&patch);
    assert!(
        !after.contains("mcp-ukma"),
        "the managed item is removed: {after}"
    );
    assert!(
        after.contains("id: mcp-other"),
        "the user's item survives: {after}"
    );
}

#[test]
fn dsh_uninstall_of_the_only_item_leaves_an_empty_list() {
    let scratch = Scratch::new("dsh-only");
    let ctx = scratch.context();
    let patch = scratch.home().join(".dsh/cordis.patch.yml");

    // A fresh machine: the file does not exist yet.
    install_target(&ctx, "dsh");
    let gone = uninstall_target(&ctx, "dsh");
    assert_eq!(gone.count(Action::Removed), 1, "{}", gone.text());
    assert_eq!(
        scratch.read(&patch),
        "[]\n",
        "dsh refuses a file that is not a top-level array, so the file is left as `[]` rather than deleted"
    );

    // A second uninstall is a no-op on the marker-less file.
    let again = uninstall_target(&ctx, "dsh");
    assert_eq!(again.count(Action::Unchanged), 1, "{}", again.text());
}

// ---------------------------------------------------- copilot-jetbrains ---

#[test]
fn copilot_jetbrains_wires_the_user_level_plugin_file() {
    let scratch = Scratch::new("copilot-jetbrains");
    let ctx = scratch.context();

    // The plugin's root resolves from `LOCALAPPDATA` (Windows) or
    // `XDG_CONFIG_HOME` (elsewhere); point it at the scratch tree for the
    // duration of this test only. On Windows the value must belong to the
    // requested home (the guard that keeps a foreign user's config out).
    let (key, previous) = if cfg!(windows) {
        ("LOCALAPPDATA", std::env::var_os("LOCALAPPDATA"))
    } else {
        ("XDG_CONFIG_HOME", std::env::var_os("XDG_CONFIG_HOME"))
    };
    let base = scratch.home().join("AppData").join("Local");
    fs::create_dir_all(base.join("github-copilot").join("intellij")).expect("probe");
    std::env::set_var(key, &base);
    struct Restore(&'static str, Option<std::ffi::OsString>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let previous = std::mem::take(&mut self.1);
            match previous {
                Some(value) => std::env::set_var(self.0, value),
                None => std::env::remove_var(self.0),
            }
        }
    }
    let _restore = Restore(key, previous);

    let mcp = base
        .join("github-copilot")
        .join("intellij")
        .join("mcp.json");
    fs::write(&mcp, r#"{"servers": {"other": {"command": "other"}}}"#).expect("seed");

    let report = install_target(&ctx, "copilot-jetbrains");
    assert_eq!(report.count(Action::Updated), 1, "{}", report.text());
    assert!(
        mcp.as_path().ends_with("github-copilot/intellij/mcp.json"),
        "the file is the plugin's user-level intellij/mcp.json: {}",
        mcp.display()
    );
    let entry = scratch.server(&mcp, "servers");
    assert_eq!(entry["command"], json!(ctx.binary.display().to_string()));
    assert_eq!(entry["args"], json!(["--mcp", "--index-cwd", "."]));
    assert_eq!(
        entry["type"],
        json!("stdio"),
        "the plugin expects the VS Code shape"
    );
    assert_eq!(
        scratch.json(&mcp)["servers"]["other"]["command"],
        json!("other"),
        "the user's server is preserved"
    );

    let gone = uninstall_target(&ctx, "copilot-jetbrains");
    assert_eq!(gone.count(Action::Removed), 1, "{}", gone.text());
    assert!(
        scratch.json(&mcp)["servers"].get("ukma").is_none(),
        "the entry is removed"
    );
}

// ------------------------------------------------------------------ suite ---

#[test]
fn the_eight_env_free_targets_wire_in_one_run() {
    // Explicit targets: the "every detected agent" form would also consult
    // `copilot-jetbrains`'s probe, which resolves from `LOCALAPPDATA` /
    // `XDG_CONFIG_HOME` — a process-global environment a parallel test owns
    // (see the dedicated test). Explicit targets never read the environment.
    let scratch = Scratch::new("all-wired");
    let ctx = scratch.context();

    let report = install::install(
        &ctx,
        &InstallRequest {
            targets: targets(&[
                "qwen-code",
                "kimi-code",
                "qoder",
                "pi",
                "ibm-bob",
                "factory-droid",
                "grok-build",
                "dsh",
            ]),
            ..InstallRequest::default()
        },
    )
    .expect("install");
    assert_eq!(
        report.count(Action::Configured),
        8,
        "the eight env-free new targets are wired in one run; {}",
        report.text()
    );

    for (id, marker) in [
        ("qwen-code", ".qwen/settings.json"),
        ("kimi-code", ".kimi-code/mcp.json"),
        ("qoder", ".qoder/settings.json"),
        ("pi", ".pi/agent/mcp.json"),
        ("ibm-bob", ".bob/settings/mcp.json"),
        ("factory-droid", ".factory/mcp.json"),
        ("grok-build", ".grok/config.toml"),
        ("dsh", ".dsh/cordis.patch.yml"),
    ] {
        let path = scratch.home().join(marker);
        assert!(path.is_file(), "{id}: {} was written", path.display());
    }

    // The binary itself is not installed by the agent loop.
    assert_eq!(
        report
            .actions
            .iter()
            .filter(|entry| entry.id == "cli")
            .count(),
        0
    );
}

#[test]
fn each_new_target_is_detected_by_its_probe_directory() {
    use ukma_cli::setup::agents;

    for (id, probe) in [
        ("qwen-code", ".qwen"),
        ("kimi-code", ".kimi-code"),
        ("qoder", ".qoder"),
        ("pi", ".pi"),
        ("ibm-bob", ".bob"),
        ("factory-droid", ".factory"),
        ("grok-build", ".grok"),
        ("dsh", ".dsh"),
    ] {
        // A fresh scratch without the probe directory: not detected.
        let absent = Scratch::new(&format!("detect-{id}-absent"));
        let absent_ctx = absent.context();
        assert!(
            !agents::find(id)
                .expect("known target")
                .is_detected(&absent_ctx),
            "{id}: the absent probe directory is not detected"
        );

        // With the probe directory: detected.
        let present = Scratch::new(&format!("detect-{id}-present"));
        present.touch_dir(probe);
        let present_ctx = present.context();
        assert!(
            agents::find(id)
                .expect("known target")
                .is_detected(&present_ctx),
            "{id}: the probe directory is detected"
        );
    }
}

#[test]
fn a_dry_run_wires_nothing() {
    let scratch = Scratch::new("dry-run");
    let ctx = scratch.context();

    let report = install::install(
        &ctx,
        &InstallRequest {
            targets: targets(&["qwen-code", "dsh"]),
            dry_run: true,
            ..InstallRequest::default()
        },
    )
    .expect("dry run");
    assert_eq!(report.count(Action::Planned), 2, "{}", report.text());
    assert!(!scratch.home().join(".qwen/settings.json").exists());
    assert!(!scratch.home().join(".qwen/QWEN.md").exists());
    assert!(!scratch.home().join(".dsh/cordis.patch.yml").exists());
}
