//! The installer (M9-S13).
//!
//! Three agent runtimes, one installer. It plans the files each target needs,
//! merges its own keys into whatever is already there, and reports what it changed
//! — so re-running it is a no-op (`unchanged`), not a rewrite. Overwriting a
//! developer's editor configuration to install a hook is the kind of thing that
//! gets a plugin uninstalled instead.

use serde_json::{json, Map, Value};

use crate::protocol::HookEventKind;
use crate::HOOK_COMMAND;

/// An agent runtime the installer knows how to configure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookTarget {
    /// Claude Code: lifecycle hooks plus an MCP server.
    ClaudeCode,
    /// Copilot in VS Code: an MCP server only.
    Copilot,
    /// Codex: an MCP server only.
    Codex,
}

impl HookTarget {
    /// Wire token.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude-code",
            Self::Copilot => "copilot",
            Self::Codex => "codex",
        }
    }

    /// Parse a wire token.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "claude-code" | "claude" => Some(Self::ClaudeCode),
            "copilot" | "copilot-vscode" => Some(Self::Copilot),
            "codex" => Some(Self::Codex),
            _ => None,
        }
    }

    /// Whether this runtime exposes native lifecycle hooks at all.
    ///
    /// Only Claude Code gives a plugin a lifecycle callback. Copilot and Codex
    /// do not, so they are driven through an instruction file that tells the
    /// agent when to call `ukma hook` (M9-S13-T7): `lifecycle_supported` is true
    /// for them, `hooks_supported` (native callback) is false.
    pub fn hooks_supported(self) -> bool {
        matches!(self, Self::ClaudeCode)
    }

    /// Whether the runtime can be driven through *some* lifecycle mechanism.
    pub fn lifecycle_supported(self) -> bool {
        true
    }

    /// The files this target owns.
    pub fn files(self) -> &'static [&'static str] {
        match self {
            Self::ClaudeCode => &[".claude/settings.json", ".mcp.json"],
            Self::Copilot => &[".vscode/mcp.json", ".github/copilot-instructions.md"],
            Self::Codex => &[".codex/mcp.json", "AGENTS.md"],
        }
    }
}

/// What a planned file is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileAction {
    /// The lifecycle hook configuration.
    Hooks,
    /// The MCP server registration.
    Mcp,
    /// An instruction file that tells an agent when to call the hook command.
    Instructions,
}

impl FileAction {
    /// Wire token.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Hooks => "hooks",
            Self::Mcp => "mcp",
            Self::Instructions => "instructions",
        }
    }
}

/// One file the installer will write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedFile {
    /// Workspace-relative path.
    pub path: String,
    /// What the file carries.
    pub action: FileAction,
    /// The JSON to merge into the existing file.
    pub content: Value,
}

/// Everything one install will touch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallPlan {
    /// The runtime being configured.
    pub target: HookTarget,
    /// The binary the hooks and the server call.
    pub binary: String,
    /// Files, in a stable order.
    pub files: Vec<PlannedFile>,
}

/// The outcome of an install.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InstallReport {
    /// Files created or updated.
    pub written: Vec<String>,
    /// Files already exactly right.
    pub unchanged: Vec<String>,
    /// Files that could not be written.
    pub failures: Vec<(String, String)>,
}

impl InstallReport {
    /// Whether the install left the workspace exactly as intended.
    pub fn ok(&self) -> bool {
        self.failures.is_empty()
    }

    /// Whether the install changed nothing at all.
    pub fn is_noop(&self) -> bool {
        self.written.is_empty() && self.failures.is_empty()
    }
}

/// Where the installer reads and writes.
///
/// The trait exists so the whole installer can be tested without a filesystem and
/// without clobbering a real `.claude/` directory.
pub trait Workspace {
    /// Read a workspace-relative file.
    fn read(&self, path: &str) -> Option<String>;
    /// Write a workspace-relative file.
    fn write(&mut self, path: &str, content: &str) -> Result<(), String>;
}

/// The real filesystem, rooted at `root`.
pub struct FsWorkspace {
    root: std::path::PathBuf,
}

impl FsWorkspace {
    /// Root the installer at `root`.
    pub fn new(root: impl Into<std::path::PathBuf>) -> Self {
        Self { root: root.into() }
    }
}

impl Workspace for FsWorkspace {
    fn read(&self, path: &str) -> Option<String> {
        std::fs::read_to_string(self.root.join(path)).ok()
    }

    fn write(&mut self, path: &str, content: &str) -> Result<(), String> {
        let full = self.root.join(path);
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
        }
        std::fs::write(&full, content)
            .map_err(|error| format!("cannot write {}: {error}", full.display()))
    }
}

/// Plan an install for `target`.
///
/// The planned content is only the keys this installer owns; `install` merges them
/// into what is already in the file.
pub fn plan_install(target: HookTarget, binary: &str) -> InstallPlan {
    let mut files = Vec::new();
    if target.hooks_supported() {
        files.push(PlannedFile {
            path: ".claude/settings.json".to_string(),
            action: FileAction::Hooks,
            content: hooks_block(binary),
        });
    }
    let (path, content) = match target {
        HookTarget::ClaudeCode => (".mcp.json", mcp_block(binary, "mcpServers")),
        HookTarget::Copilot => (".vscode/mcp.json", mcp_block(binary, "servers")),
        HookTarget::Codex => (".codex/mcp.json", mcp_block(binary, "mcpServers")),
    };
    files.push(PlannedFile {
        path: path.to_string(),
        action: FileAction::Mcp,
        content,
    });
    // M9-S13-T7: Copilot and Codex have no lifecycle callback, so the installer
    // adds a fenced instruction block that tells the agent when to call the
    // hook command. It is a real mechanism (the agent reads the file), not a
    // capability claim.
    match target {
        HookTarget::Copilot => files.push(PlannedFile {
            path: ".github/copilot-instructions.md".to_string(),
            action: FileAction::Instructions,
            content: Value::String(instructions_block(binary)),
        }),
        HookTarget::Codex => files.push(PlannedFile {
            path: "AGENTS.md".to_string(),
            action: FileAction::Instructions,
            content: Value::String(instructions_block(binary)),
        }),
        HookTarget::ClaudeCode => {}
    }
    InstallPlan {
        target,
        binary: binary.to_string(),
        files,
    }
}

/// The lifecycle hook block.
fn hooks_block(binary: &str) -> Value {
    let command = HOOK_COMMAND.replace("{{binary}}", binary);
    let entry = |event: HookEventKind| {
        json!([{
            "hooks": [{
                "type": "command",
                "command": format!("{command} --event {}", event.as_str()),
                "timeout": crate::HOOK_TIMEOUT_MS,
            }]
        }])
    };
    json!({
        "hooks": {
            "SessionStart": entry(HookEventKind::SessionStart),
            "UserPromptSubmit": entry(HookEventKind::TurnEnd),
            "Stop": entry(HookEventKind::SessionEnd),
        }
    })
}

/// The MCP server registration, under the key the runtime expects.
fn mcp_block(binary: &str, server_key: &str) -> Value {
    json!({
        server_key: {
            "ukma": {
                "command": binary,
                "args": ["--mcp"],
                "type": "stdio"
            }
        }
    })
}

/// Marker that fences the installer-owned instruction block.
const INSTRUCTIONS_START: &str = "<!-- ukma:hooks:start -->";
/// End marker of the installer-owned instruction block.
const INSTRUCTIONS_END: &str = "<!-- ukma:hooks:end -->";

/// The instruction block for a runtime without lifecycle callbacks.
fn instructions_block(binary: &str) -> String {
    format!(
        "{INSTRUCTIONS_START}\n\
## UKMA memory lifecycle\n\n\
Call the UKMA memory hook at these points so the conversation is captured and\n\
remembers what earlier turns established:\n\n\
- **Session start**: run `{binary} hook --event session_start` with the user's\n\
  first message on stdin, and include any returned `injected` text in your\n\
  context.\n\
- **Turn end**: run `{binary} hook --event turn_end` with the user and assistant\n\
  messages on stdin.\n\
- **Session end**: run `{binary} hook --event session_end`.\n\n\
The hook always exits 0. If it prints `ok: false`, continue: a memory hook must\n\
never block the agent.\n\
{INSTRUCTIONS_END}\n"
    )
}

/// Merge `incoming` into `existing`, giving the incoming keys priority.
///
/// Objects merge recursively so an install never drops an unrelated key; arrays and
/// scalars are replaced, because a list this installer owns has exactly one correct
/// value.
fn merge(existing: &mut Value, incoming: &Value) {
    match (existing, incoming) {
        (Value::Object(target), Value::Object(source)) => {
            for (key, value) in source {
                match target.get_mut(key) {
                    Some(slot) => merge(slot, value),
                    None => {
                        target.insert(key.clone(), value.clone());
                    }
                }
            }
        }
        (slot, value) => *slot = value.clone(),
    }
}

/// Replace the installer-owned instruction block, keeping the rest of the file.
///
/// Idempotent: a second run produces the same bytes, and prose the operator
/// wrote around the block is never touched.
fn merge_instructions(existing: &str, block: &str) -> String {
    if let (Some(start), Some(end)) = (
        existing.find(INSTRUCTIONS_START),
        existing.find(INSTRUCTIONS_END),
    ) {
        if end > start {
            let after = end + INSTRUCTIONS_END.len();
            let mut merged = String::with_capacity(existing.len() + block.len());
            merged.push_str(&existing[..start]);
            merged.push_str(block);
            merged.push_str(existing[after..].trim_start_matches('\n'));
            return merged;
        }
    }
    if existing.trim().is_empty() {
        return block.to_string();
    }
    format!("{}\n\n{}", existing.trim_end(), block)
}

/// Install `plan` into `workspace`.
///
/// A file whose merged content is byte-identical to what is already there is
/// reported as `unchanged` and not written, which is what makes a second run a
/// no-op.
pub fn install(plan: &InstallPlan, workspace: &mut dyn Workspace) -> InstallReport {
    let mut report = InstallReport::default();
    for file in &plan.files {
        let existing = workspace.read(&file.path);
        if file.action == FileAction::Instructions {
            let block = file.content.as_str().unwrap_or_default();
            let rendered = merge_instructions(existing.as_deref().unwrap_or(""), block);
            if existing.as_deref() == Some(rendered.as_str()) {
                report.unchanged.push(file.path.clone());
                continue;
            }
            match workspace.write(&file.path, &rendered) {
                Ok(()) => report.written.push(file.path.clone()),
                Err(error) => report.failures.push((file.path.clone(), error)),
            }
            continue;
        }
        let mut document = match existing
            .as_deref()
            .and_then(|text| serde_json::from_str::<Value>(text).ok())
        {
            Some(value) => value,
            None => Value::Object(Map::new()),
        };
        if !document.is_object() {
            // A non-object config cannot be merged into without destroying it, so
            // it is reported rather than replaced.
            report.failures.push((
                file.path.clone(),
                "existing file is not a JSON object; refusing to overwrite it".to_string(),
            ));
            continue;
        }
        merge(&mut document, &file.content);
        let rendered = match serde_json::to_string_pretty(&document) {
            Ok(text) => format!("{text}\n"),
            Err(error) => {
                report
                    .failures
                    .push((file.path.clone(), format!("cannot serialize: {error}")));
                continue;
            }
        };
        if existing.as_deref() == Some(rendered.as_str()) {
            report.unchanged.push(file.path.clone());
            continue;
        }
        match workspace.write(&file.path, &rendered) {
            Ok(()) => report.written.push(file.path.clone()),
            Err(error) => report.failures.push((file.path.clone(), error)),
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[derive(Default)]
    struct MemoryWorkspace {
        files: BTreeMap<String, String>,
    }

    impl Workspace for MemoryWorkspace {
        fn read(&self, path: &str) -> Option<String> {
            self.files.get(path).cloned()
        }

        fn write(&mut self, path: &str, content: &str) -> Result<(), String> {
            self.files.insert(path.to_string(), content.to_string());
            Ok(())
        }
    }

    #[test]
    fn every_target_is_a_known_token() {
        for target in [
            HookTarget::ClaudeCode,
            HookTarget::Copilot,
            HookTarget::Codex,
        ] {
            assert_eq!(HookTarget::parse(target.as_str()), Some(target));
        }
        assert_eq!(HookTarget::parse("emacs"), None);
    }

    #[test]
    fn only_claude_code_gets_a_hooks_block() {
        assert!(HookTarget::ClaudeCode.hooks_supported());
        assert!(!HookTarget::Copilot.hooks_supported());
        assert!(!HookTarget::Codex.hooks_supported());
        // M9-S13-T7: Copilot and Codex are still driven by an instruction file.
        assert!(HookTarget::Copilot.lifecycle_supported());
        assert!(HookTarget::Codex.lifecycle_supported());
        let copilot = plan_install(HookTarget::Copilot, "ukma");
        assert!(!copilot
            .files
            .iter()
            .any(|file| file.action == FileAction::Hooks));
        assert!(copilot
            .files
            .iter()
            .any(|file| file.action == FileAction::Instructions));
    }

    #[test]
    fn mc_hook_t7_copilot_instruction_install_is_idempotent_and_keeps_prose() {
        let mut workspace = MemoryWorkspace::default();
        workspace.files.insert(
            ".github/copilot-instructions.md".to_string(),
            "# House rules\n\nBe concise.\n".to_string(),
        );
        let plan = plan_install(HookTarget::Copilot, "ukma");
        let first = install(&plan, &mut workspace);
        assert!(first.ok(), "{first:?}");
        let text = workspace
            .files
            .get(".github/copilot-instructions.md")
            .expect("written");
        assert!(text.contains("# House rules"), "operator prose is kept");
        assert!(text.contains("ukma hook --event session_start"));
        assert!(text.contains(INSTRUCTIONS_START));

        let second = install(&plan, &mut workspace);
        assert!(second.is_noop(), "a re-run must change nothing: {second:?}");

        // A second install after the block already exists replaces it, never
        // duplicates it.
        let occurrences = workspace
            .files
            .get(".github/copilot-instructions.md")
            .unwrap()
            .matches(INSTRUCTIONS_START)
            .count();
        assert_eq!(occurrences, 1);
    }

    #[test]
    fn the_first_install_writes_and_the_second_changes_nothing() {
        let plan = plan_install(HookTarget::ClaudeCode, "ukma");
        let mut workspace = MemoryWorkspace::default();
        let first = install(&plan, &mut workspace);
        assert!(first.ok());
        assert_eq!(first.written.len(), 2);
        let second = install(&plan, &mut workspace);
        assert!(second.ok());
        assert!(second.is_noop(), "a re-run must change nothing: {second:?}");
        assert_eq!(second.unchanged.len(), 2);
    }

    #[test]
    fn an_unrelated_key_survives_an_install() {
        let mut workspace = MemoryWorkspace::default();
        workspace.files.insert(
            ".claude/settings.json".to_string(),
            "{\"permissions\":{\"allow\":[\"Read\"]}}\n".to_string(),
        );
        let report = install(
            &plan_install(HookTarget::ClaudeCode, "ukma"),
            &mut workspace,
        );
        assert!(report.ok());
        let written: Value =
            serde_json::from_str(workspace.files.get(".claude/settings.json").unwrap()).unwrap();
        assert_eq!(written["permissions"]["allow"][0], "Read");
        assert!(written["hooks"]["SessionStart"].is_array());
    }

    #[test]
    fn a_non_object_config_is_reported_not_destroyed() {
        let mut workspace = MemoryWorkspace::default();
        workspace
            .files
            .insert(".mcp.json".to_string(), "[1,2,3]".to_string());
        let report = install(
            &plan_install(HookTarget::ClaudeCode, "ukma"),
            &mut workspace,
        );
        assert!(!report.ok());
        assert_eq!(report.failures[0].0, ".mcp.json");
        assert_eq!(workspace.files.get(".mcp.json").unwrap(), "[1,2,3]");
    }

    #[test]
    fn the_hook_command_names_the_binary_and_the_event() {
        let plan = plan_install(HookTarget::ClaudeCode, "/usr/local/bin/ukma");
        let hooks = plan
            .files
            .iter()
            .find(|file| file.action == FileAction::Hooks)
            .expect("hooks file");
        let command = hooks.content["hooks"]["SessionStart"][0]["hooks"][0]["command"]
            .as_str()
            .unwrap();
        assert!(command.contains("/usr/local/bin/ukma"));
        assert!(command.contains("--event session_start"));
    }
}
