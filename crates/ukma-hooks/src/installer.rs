//! The installer (M9-S13).
//!
//! Ten agent runtimes, one installer. It plans the files each target needs,
//! merges its own keys into whatever is already there, and reports what it changed
//! — so re-running it is a no-op (`unchanged`), not a rewrite. Overwriting a
//! developer's editor configuration to install a hook is the kind of thing that
//! gets a plugin uninstalled instead.
//!
//! The ten targets cover the runtimes an agent developer actually ships to: the
//! three that predate this extension (Claude Code, VS Code Copilot, Codex) plus
//! Cursor, Trae, Antigravity, ZCode, KimiCode, CodeBuddy and Qoder. A target
//! with a native lifecycle hook file (Claude Code, Cursor, Copilot) gets one;
//! every target gets its MCP server registered; a target with neither a hook
//! file nor an instruction convention gets MCP only, because the MCP server is
//! the one mechanism every runtime shares.

use serde_json::{json, Map, Value};

use crate::protocol::HookEventKind;
use crate::HOOK_COMMAND;

/// An agent runtime the installer knows how to configure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookTarget {
    /// Claude Code: lifecycle hooks plus an MCP server.
    ClaudeCode,
    /// Copilot in VS Code: an MCP server plus a native hook file (Preview),
    /// which the one-shot translates with `--platform copilot`.
    Copilot,
    /// Codex: an MCP server only.
    Codex,
    /// Cursor: a hooks file plus an MCP server.
    Cursor,
    /// Trae: an MCP server only.
    Trae,
    /// Antigravity: an MCP server only.
    Antigravity,
    /// ZCode: an MCP server only.
    ZCode,
    /// KimiCode: an MCP server only.
    KimiCode,
    /// CodeBuddy: an MCP server only.
    CodeBuddy,
    /// Qoder: an MCP server only.
    Qoder,
}

impl HookTarget {
    /// The ten targets, in a stable order, for the tests and the CLI help.
    pub const ALL: [Self; 10] = [
        Self::ClaudeCode,
        Self::Copilot,
        Self::Codex,
        Self::Cursor,
        Self::Trae,
        Self::Antigravity,
        Self::ZCode,
        Self::KimiCode,
        Self::CodeBuddy,
        Self::Qoder,
    ];

    /// Wire token.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude-code",
            Self::Copilot => "copilot",
            Self::Codex => "codex",
            Self::Cursor => "cursor",
            Self::Trae => "trae",
            Self::Antigravity => "antigravity",
            Self::ZCode => "zcode",
            Self::KimiCode => "kimicode",
            Self::CodeBuddy => "codebuddy",
            Self::Qoder => "qoder",
        }
    }

    /// Parse a wire token.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "claude-code" | "claude" => Some(Self::ClaudeCode),
            "copilot" | "copilot-vscode" => Some(Self::Copilot),
            "codex" => Some(Self::Codex),
            "cursor" => Some(Self::Cursor),
            "trae" => Some(Self::Trae),
            "antigravity" => Some(Self::Antigravity),
            "zcode" | "z-code" => Some(Self::ZCode),
            "kimicode" | "kimi" => Some(Self::KimiCode),
            "codebuddy" | "code-buddy" => Some(Self::CodeBuddy),
            "qoder" => Some(Self::Qoder),
            _ => None,
        }
    }

    /// Whether this runtime exposes a native lifecycle hook file a plugin can
    /// register into.
    ///
    /// Claude Code, Cursor and Copilot give a plugin a lifecycle callback. The
    /// rest are driven through their MCP server (every runtime shares that) and,
    /// for Codex, an instruction file that tells the agent when to call `ukma
    /// hook` (M9-S13-T7).
    pub fn hooks_supported(self) -> bool {
        matches!(self, Self::ClaudeCode | Self::Cursor | Self::Copilot)
    }

    /// Whether the runtime can be driven through *some* lifecycle mechanism.
    ///
    /// Every target can: the ones without a hook file are driven through the
    /// shared MCP server, so the answer is uniformly true.
    pub fn lifecycle_supported(self) -> bool {
        true
    }

    /// The files this target owns.
    pub fn files(self) -> &'static [&'static str] {
        match self {
            Self::ClaudeCode => &[".claude/settings.json", ".mcp.json"],
            Self::Copilot => &[
                ".vscode/mcp.json",
                ".github/hooks/ukma.json",
                ".github/copilot-instructions.md",
            ],
            Self::Codex => &[".codex/mcp.json", "AGENTS.md"],
            Self::Cursor => &[".cursor/hooks.json", ".cursor/mcp.json"],
            Self::Trae => &[".trae/mcp.json"],
            Self::Antigravity => &[".gemini/mcp_config.json"],
            Self::ZCode => &[".zcode/mcp.json"],
            Self::KimiCode => &[".kimi/mcp.json"],
            Self::CodeBuddy => &[".codebuddy/mcp.json"],
            Self::Qoder => &[".qoder/settings.json"],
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
    // A target that has a native hook file gets one; the path and the event
    // mapping differ per target, so the decision is one function.
    if let Some((path, content)) = hooks_plan(target, binary) {
        files.push(PlannedFile {
            path,
            action: FileAction::Hooks,
            content,
        });
    }
    // Every target gets its MCP server registered, under the key the runtime
    // expects, at the path the runtime reads.
    let (path, server_key) = mcp_target(target);
    files.push(PlannedFile {
        path: path.to_string(),
        action: FileAction::Mcp,
        content: mcp_block(binary, server_key),
    });
    // M9-S13-T7: Codex has no lifecycle callback, so the installer adds a
    // fenced instruction block that tells the agent when to call the hook
    // command. It is a real mechanism (the agent reads the file), not a
    // capability claim. Copilot is no longer given the instruction block: it
    // now gets a native hook file (above), and writing both would double-
    // capture every turn (the hook fires and the agent also calls it).
    if target == HookTarget::Codex {
        files.push(PlannedFile {
            path: "AGENTS.md".to_string(),
            action: FileAction::Instructions,
            content: Value::String(instructions_block(binary)),
        });
    }
    InstallPlan {
        target,
        binary: binary.to_string(),
        files,
    }
}

/// The hook file and its content, for the targets that expose a native hook
/// file. The rest are driven through the shared MCP server and (for Codex) an
/// instruction file, so they have no hook file.
fn hooks_plan(target: HookTarget, binary: &str) -> Option<(String, Value)> {
    match target {
        HookTarget::ClaudeCode => Some((
            ".claude/settings.json".to_string(),
            claude_hooks_block(binary),
        )),
        HookTarget::Cursor => Some((".cursor/hooks.json".to_string(), cursor_hooks_block(binary))),
        // Copilot's hooks are Preview and read `.github/hooks/*.json` in the
        // workspace (or `~/.copilot/hooks/` at user level); the command carries
        // `--platform copilot` so the one-shot translates the native payload.
        HookTarget::Copilot => Some((
            ".github/hooks/ukma.json".to_string(),
            copilot_hooks_block(binary),
        )),
        _ => None,
    }
}

/// The (path, server key) of the MCP registration, per target.
fn mcp_target(target: HookTarget) -> (&'static str, &'static str) {
    match target {
        HookTarget::ClaudeCode => (".mcp.json", "mcpServers"),
        HookTarget::Cursor => (".cursor/mcp.json", "mcpServers"),
        HookTarget::Copilot => (".vscode/mcp.json", "servers"),
        HookTarget::Codex => (".codex/mcp.json", "mcpServers"),
        HookTarget::Trae => (".trae/mcp.json", "mcpServers"),
        HookTarget::Antigravity => (".gemini/mcp_config.json", "mcpServers"),
        HookTarget::ZCode => (".zcode/mcp.json", "mcpServers"),
        HookTarget::KimiCode => (".kimi/mcp.json", "mcpServers"),
        HookTarget::CodeBuddy => (".codebuddy/mcp.json", "mcpServers"),
        HookTarget::Qoder => (".qoder/settings.json", "mcpServers"),
    }
}

/// Claude Code's lifecycle hook block.
///
/// The mapping is: `SessionStart` → `session_start` (inject context and the
/// skill catalog), `UserPromptSubmit` → `prompt` (per-prompt recall — it fires
/// before every prompt the user submits, so it is the recall point, not a
/// turn-end), `Stop` → `session_end` (commit the transcript).
fn claude_hooks_block(binary: &str) -> Value {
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
            "UserPromptSubmit": entry(HookEventKind::Prompt),
            "Stop": entry(HookEventKind::SessionEnd),
        }
    })
}

/// Cursor's lifecycle hook block.
///
/// Cursor exposes `beforeSubmitPrompt` (before the prompt is sent — the
/// per-prompt recall point) and `afterAgentResponse` (after the assistant
/// answers — a turn end). It has no dedicated session-start or session-stop
/// hook, so the two available points map to `prompt` and `turn_end`; session
/// start and end are served by the shared MCP server, which every runtime has.
fn cursor_hooks_block(binary: &str) -> Value {
    let command = HOOK_COMMAND.replace("{{binary}}", binary);
    let entry = |event: HookEventKind| {
        json!([{
            "command": format!("{command} --event {}", event.as_str()),
            "timeout": crate::HOOK_TIMEOUT_MS,
        }])
    };
    json!({
        "hooks": {
            "beforeSubmitPrompt": entry(HookEventKind::Prompt),
            "afterAgentResponse": entry(HookEventKind::TurnEnd),
        }
    })
}

/// Copilot's lifecycle hook block.
///
/// Copilot's hooks are Preview and use the shared format `{"version": 1,
/// "hooks": {"<event>": [{"type": "command", "command": "...", "timeoutSec":
/// N}]}}`, read from `.github/hooks/*.json` in the workspace (or
/// `~/.copilot/hooks/` at user level). The mapping is: `sessionStart` →
/// `session_start` (inject context and the skill catalog),
/// `userPromptSubmitted` → `prompt` (per-prompt recall), `agentStop` →
/// `turn_end` (append the turn), `sessionEnd` → `session_end` (commit the
/// transcript). There is no native `error` hook on any platform, so the
/// `error` event stays plugin-synthesized (W-114 WP2).
///
/// Each command carries `--platform copilot` so the one-shot process
/// translates the native payload rather than expecting the canonical shape.
/// `timeoutSec` is whole seconds (not ms like Claude/Cursor); it is 3 so the
/// hook's 1.5 s budget has room to finish, and a kill at 3 s still degrades
/// cleanly (a hook never blocks the agent).
fn copilot_hooks_block(binary: &str) -> Value {
    let command = HOOK_COMMAND.replace("{{binary}}", binary);
    let entry = |event: HookEventKind| {
        json!([{
            "type": "command",
            "command": format!("{command} --event {} --platform copilot", event.as_str()),
            "timeoutSec": 3,
        }])
    };
    json!({
        "version": 1,
        "hooks": {
            "sessionStart": entry(HookEventKind::SessionStart),
            "userPromptSubmitted": entry(HookEventKind::Prompt),
            "agentStop": entry(HookEventKind::TurnEnd),
            "sessionEnd": entry(HookEventKind::SessionEnd),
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
        for target in HookTarget::ALL {
            assert_eq!(HookTarget::parse(target.as_str()), Some(target));
        }
        assert_eq!(HookTarget::ALL.len(), 10);
        assert_eq!(HookTarget::parse("emacs"), None);
    }

    #[test]
    fn claude_cursor_and_copilot_get_a_hooks_block() {
        assert!(HookTarget::ClaudeCode.hooks_supported());
        assert!(HookTarget::Cursor.hooks_supported());
        // W-114: Copilot now exposes a native hook file (Preview), so it joins
        // Claude Code and Cursor as a native-hook target.
        assert!(HookTarget::Copilot.hooks_supported());
        assert!(!HookTarget::Codex.hooks_supported());
        assert!(!HookTarget::Trae.hooks_supported());
        // M9-S13-T7: Codex has no lifecycle callback, so it is still driven by
        // an instruction file; every target is drivable.
        assert!(HookTarget::Codex.lifecycle_supported());
        // Copilot gets a hook file and no instruction file (writing both would
        // double-capture every turn).
        let copilot = plan_install(HookTarget::Copilot, "ukma");
        assert!(copilot
            .files
            .iter()
            .any(|file| file.action == FileAction::Hooks));
        assert!(!copilot
            .files
            .iter()
            .any(|file| file.action == FileAction::Instructions));
        // Codex still gets an instruction file and no hook file.
        let codex = plan_install(HookTarget::Codex, "ukma");
        assert!(!codex
            .files
            .iter()
            .any(|file| file.action == FileAction::Hooks));
        assert!(codex
            .files
            .iter()
            .any(|file| file.action == FileAction::Instructions));
        // Every target, hook or not, gets exactly one MCP registration.
        for target in HookTarget::ALL {
            let plan = plan_install(target, "ukma");
            assert_eq!(
                plan.files
                    .iter()
                    .filter(|file| file.action == FileAction::Mcp)
                    .count(),
                1,
                "{:?} must register exactly one MCP server",
                target
            );
        }
    }

    #[test]
    fn the_cursor_block_maps_prompt_and_turn_end() {
        let cursor = plan_install(HookTarget::Cursor, "bin");
        let hooks = cursor
            .files
            .iter()
            .find(|file| file.action == FileAction::Hooks)
            .expect("cursor has a hooks file");
        assert_eq!(hooks.path, ".cursor/hooks.json");
        let command = hooks
            .content
            .pointer("/hooks/beforeSubmitPrompt/0/command")
            .and_then(Value::as_str)
            .expect("beforeSubmitPrompt is wired");
        assert!(command.contains("--event prompt"), "{command}");
        let command = hooks
            .content
            .pointer("/hooks/afterAgentResponse/0/command")
            .and_then(Value::as_str)
            .expect("afterAgentResponse is wired");
        assert!(command.contains("--event turn_end"), "{command}");
        let mcp = cursor
            .files
            .iter()
            .find(|file| file.action == FileAction::Mcp)
            .expect("cursor has an mcp file");
        assert_eq!(mcp.path, ".cursor/mcp.json");
    }

    #[test]
    fn the_instruction_install_is_idempotent_and_keeps_prose() {
        // M9-S13-T7: Codex has no lifecycle callback, so the installer writes a
        // fenced instruction block into AGENTS.md. A re-run must change nothing
        // and must keep operator prose around the block.
        let mut workspace = MemoryWorkspace::default();
        workspace.files.insert(
            "AGENTS.md".to_string(),
            "# House rules\n\nBe concise.\n".to_string(),
        );
        let plan = plan_install(HookTarget::Codex, "ukma");
        let first = install(&plan, &mut workspace);
        assert!(first.ok(), "{first:?}");
        let text = workspace.files.get("AGENTS.md").expect("written");
        assert!(text.contains("# House rules"), "operator prose is kept");
        assert!(text.contains("ukma hook --event session_start"));
        assert!(text.contains(INSTRUCTIONS_START));

        let second = install(&plan, &mut workspace);
        assert!(second.is_noop(), "a re-run must change nothing: {second:?}");

        // A second install after the block already exists replaces it, never
        // duplicates it.
        let occurrences = workspace
            .files
            .get("AGENTS.md")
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
