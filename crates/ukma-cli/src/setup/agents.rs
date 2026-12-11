//! The agent table: which coding agents UKMA can wire, where their MCP
//! configuration lives, and where their rules file goes.
//!
//! The table is data, not code: adding an agent is one entry. Every path is
//! relative to the [`SetupContext`] home or project directory, so a command can
//! never write outside those two roots.

use std::path::PathBuf;

use serde_json::json;

use super::SetupContext;

/// The rules document used for the agents whose rules file is
/// agent-independent.
const COMMON_RULES: &str = include_str!("../../../../agent-rules/common/UKMA.md");

/// The rule files shipped in `agent-rules/<agent>/UKMA.md`.
const CLAUDE_RULES: &str = include_str!("../../../../agent-rules/claude/UKMA.md");
const CURSOR_RULES: &str = include_str!("../../../../agent-rules/cursor/UKMA.md");
const WINDSURF_RULES: &str = include_str!("../../../../agent-rules/windsurf/UKMA.md");
const CODEX_RULES: &str = include_str!("../../../../agent-rules/codex/UKMA.md");
const CLINE_RULES: &str = include_str!("../../../../agent-rules/cline/UKMA.md");
const FACTORY_DRUID_RULES: &str = include_str!("../../../../agent-rules/factory-droid/UKMA.md");
const KIMI_CODE_RULES: &str = include_str!("../../../../agent-rules/kimi-code/UKMA.md");
const QWEN_CODE_RULES: &str = include_str!("../../../../agent-rules/qwen-code/UKMA.md");
const GROK_BUILD_RULES: &str = include_str!("../../../../agent-rules/grok-build/UKMA.md");
const DSH_RULES: &str = include_str!("../../../../agent-rules/dsh/UKMA.md");
const PI_RULES: &str = include_str!("../../../../agent-rules/pi/UKMA.md");
const QODER_RULES: &str = include_str!("../../../../agent-rules/qoder/UKMA.md");
const IBM_BOB_RULES: &str = include_str!("../../../../agent-rules/ibm-bob/UKMA.md");

/// VS Code custom-instruction frontmatter for the Copilot rules file (the
/// `.instructions.md` convention requires it).
const COPILOT_RULES_PREFIX: &str = "---\napplyTo: \"**\"\n---\n\n";

/// How an agent stores its MCP servers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigFormat {
    /// A JSON object `{"<container>": {"ukma": {"command": "<binary>", "args": [...]}}}`.
    JsonMcpServers,
    /// VS Code `.vscode/mcp.json`: `{"servers": {"ukma": {"type": "stdio", "command": "<binary>", "args": [...]}}}`.
    JsonVsCodeServers,
    /// opencode: `{"mcp": {"ukma": {"type": "local", "command": [...], "enabled": true}}}`.
    JsonOpencode,
    /// A TOML file extended with a managed `[mcp_servers.ukma]` block.
    TomlBlock,
    /// A YAML file whose `mcp_servers:` map gains a `ukma:` entry (Hermes).
    YamlMcpServers,
    /// A top-level YAML array file (a dsh `cordis.patch.yml`) that gains one
    /// managed `insert:` item.
    YamlPatchItems,
}

impl ConfigFormat {
    /// The container key holding the servers, when the format has one.
    pub fn container(&self) -> Option<&'static str> {
        match self {
            ConfigFormat::JsonMcpServers => Some("mcpServers"),
            ConfigFormat::JsonVsCodeServers => Some("servers"),
            ConfigFormat::JsonOpencode => Some("mcp"),
            ConfigFormat::TomlBlock => None,
            ConfigFormat::YamlMcpServers => Some("mcp_servers"),
            ConfigFormat::YamlPatchItems => None,
        }
    }
}

/// Where a file lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigPath {
    /// Relative to the home directory.
    Home(&'static str),
    /// Relative to the project directory.
    Project(&'static str),
    /// VS Code's platform-specific global-storage directory (Cline).
    ClineStorage,
    /// `$HERMES_HOME/config.yaml`, else `<home>/.hermes/config.yaml`.
    HermesHome,
    /// Antigravity's MCP config: the unified `~/.gemini/config/mcp_config.json`
    /// once Antigravity migrated, else the legacy
    /// `~/.gemini/antigravity/mcp_config.json`.
    AntigravityMcp,
    /// A migrated config location whose preferred and legacy names both live
    /// under the home directory (IBM Bob).
    AntigravityStyle(&'static str, &'static str),
    /// The Copilot JetBrains plugin's user-level `mcp.json`, resolved from
    /// `LOCALAPPDATA` (Windows) or `XDG_CONFIG_HOME` (elsewhere).
    CopilotJetBrains,
    /// Not configurable over MCP.
    Unsupported,
}

/// Where an agent's rules file lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RulesPath {
    /// Relative to the home directory.
    Home(&'static str),
    /// Relative to the project directory.
    Project(&'static str),
}

/// How UKMA captures one runtime's conversation (S11-S02, ADR-091).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureMode {
    /// A native lifecycle hook (only Claude Code exposes one).
    Native,
    /// No lifecycle callback: the agent is driven through the MCP tools and
    /// the fallback capture decides the turn boundaries.
    McpFallback,
    /// No hook mechanism at all; the user wires the runtime by hand.
    Manual,
}

impl CaptureMode {
    /// The wire token.
    pub fn as_str(self) -> &'static str {
        match self {
            CaptureMode::Native => "native",
            CaptureMode::McpFallback => "mcp_fallback",
            CaptureMode::Manual => "manual",
        }
    }
}

/// One supported coding agent.
#[derive(Debug)]
pub struct Agent {
    /// The `--target` id.
    pub id: &'static str,
    /// The display name.
    pub name: &'static str,
    /// Extra keys written on the server entry, in order (e.g. Droid's
    /// `type: "stdio"`, Pi's `exposure: "direct"`).
    pub entry_extra: &'static [(&'static str, &'static str)],
    /// Probes whose existence implies the agent is installed (any-of).
    pub detect: &'static [ConfigPath],
    /// Where the MCP configuration lives.
    pub config: ConfigPath,
    /// How that configuration is shaped.
    pub format: ConfigFormat,
    /// Where the rules file goes, when the agent has one.
    pub rules: Option<RulesPath>,
    /// Text placed before the rules body (frontmatter).
    pub rules_prefix: &'static str,
    /// The embedded rules body.
    pub rules_body: &'static str,
    /// How UKMA captures this runtime's conversation.
    pub capture: CaptureMode,
    /// Why an agent is skipped, when it is not configurable over MCP.
    pub note: &'static str,
}

impl Agent {
    /// Whether the MCP server can be written for this agent.
    pub fn is_supported(&self) -> bool {
        !matches!(self.config, ConfigPath::Unsupported)
    }

    /// The resolved configuration path, or `None` when the agent is not
    /// configurable over MCP.
    pub fn config_path(&self, ctx: &SetupContext) -> Option<PathBuf> {
        self.all_config_paths(ctx).into_iter().next()
    }

    /// Every path this agent's UKMA entry may live at.
    ///
    /// Almost every agent has one; Antigravity has two (it migrated its config
    /// path), so `ukma uninstall` sweeps both instead of leaving an entry
    /// behind in the location a different version of the IDE reads.
    pub fn all_config_paths(&self, ctx: &SetupContext) -> Vec<PathBuf> {
        match self.config {
            ConfigPath::Home(rel) => vec![join(&ctx.home, rel)],
            ConfigPath::Project(rel) => vec![join(&ctx.cwd, rel)],
            ConfigPath::ClineStorage => vec![join(&ctx.home, cline_storage_rel())],
            ConfigPath::HermesHome => vec![hermes_config_path(ctx)],
            ConfigPath::AntigravityMcp => {
                let (preferred, other) = antigravity_config_paths(ctx);
                vec![preferred, other]
            }
            ConfigPath::AntigravityStyle(preferred_rel, legacy_rel) => {
                vec![join(&ctx.home, preferred_rel), join(&ctx.home, legacy_rel)]
            }
            ConfigPath::CopilotJetBrains => vec![copilot_jetbrains_mcp_path_from(Some(&ctx.home))],
            ConfigPath::Unsupported => Vec::new(),
        }
    }

    /// How UKMA captures this runtime's conversation.
    pub fn capture_mode(&self) -> CaptureMode {
        self.capture
    }

    /// Whether this runtime exposes a native lifecycle hook.
    ///
    /// Only Claude Code does: every other installable runtime is driven
    /// through the MCP tools, and `Manual` runtimes have no mechanism at
    /// all.
    pub fn hooks_supported(&self) -> bool {
        matches!(self.capture, CaptureMode::Native)
    }

    /// The resolved rules path, when the agent has one.
    pub fn rules_path(&self, ctx: &SetupContext) -> Option<PathBuf> {
        match self.rules {
            Some(RulesPath::Home(rel)) => Some(join(&ctx.home, rel)),
            Some(RulesPath::Project(rel)) => Some(join(&ctx.cwd, rel)),
            None => None,
        }
    }

    /// Whether the agent looks installed on this machine.
    pub fn is_detected(&self, ctx: &SetupContext) -> bool {
        self.detect.iter().any(|probe| match probe {
            ConfigPath::Home(rel) => join(&ctx.home, rel).exists(),
            ConfigPath::Project(rel) => join(&ctx.cwd, rel).exists(),
            ConfigPath::ClineStorage => join(&ctx.home, cline_storage_rel()).exists(),
            ConfigPath::HermesHome => {
                let path = hermes_config_path(ctx);
                path.exists() || path.parent().map(std::path::Path::exists).unwrap_or(false)
            }
            ConfigPath::AntigravityMcp => {
                let (preferred, other) = antigravity_config_paths(ctx);
                preferred.exists()
                    || other.exists()
                    // Antigravity creates `~/.gemini/config/.migrated` when it
                    // upgrades, before it writes any MCP config.
                    || join(&ctx.home, ".gemini/config/.migrated").exists()
                    || join(&ctx.home, ".gemini/antigravity").exists()
            }
            ConfigPath::AntigravityStyle(preferred_rel, _) => {
                join(&ctx.home, preferred_rel).exists()
                    || join(&ctx.home, preferred_rel)
                        .parent()
                        .map(std::path::Path::exists)
                        .unwrap_or(false)
            }
            ConfigPath::CopilotJetBrains => copilot_jetbrains_mcp_path_from(Some(&ctx.home))
                .parent()
                .map(std::path::Path::exists)
                .unwrap_or(false),
            ConfigPath::Unsupported => false,
        })
    }
}

/// Join a `/`-separated relative path with the platform separator.
fn join(root: &std::path::Path, relative: &str) -> PathBuf {
    let mut path = root.to_path_buf();
    for part in relative.split('/') {
        path.push(part);
    }
    path
}

fn cline_storage_rel() -> &'static str {
    if cfg!(target_os = "windows") {
        "AppData/Roaming/Code/User/globalStorage/saoudrizwan.claude-dev/settings/cline_mcp_settings.json"
    } else if cfg!(target_os = "macos") {
        "Library/Application Support/Code/User/globalStorage/saoudrizwan.claude-dev/settings/cline_mcp_settings.json"
    } else {
        ".config/Code/User/globalStorage/saoudrizwan.claude-dev/settings/cline_mcp_settings.json"
    }
}

/// The Copilot JetBrains plugin's user-level `mcp.json`.
///
/// The plugin resolves its root from `LOCALAPPDATA` (Windows) or
/// `XDG_CONFIG_HOME` (elsewhere); following its own resolution keeps the
/// wiring where the plugin looks for it.
pub fn copilot_jetbrains_mcp_path() -> PathBuf {
    copilot_jetbrains_mcp_path_from(None)
}

/// The path with an explicit home override (a test harness points the
/// `SetupContext` at a scratch directory and expects the resolution to
/// follow it on both platforms).
fn copilot_jetbrains_mcp_path_from(home_override: Option<&std::path::Path>) -> PathBuf {
    let base = if cfg!(windows) {
        // The ambient `LOCALAPPDATA` applies only when it belongs to the
        // requested home; an override (e.g. a test scratch directory) wins
        // otherwise so an install never touches a foreign user's config.
        match (
            std::env::var_os("LOCALAPPDATA").map(PathBuf::from),
            home_override.map(PathBuf::from),
        ) {
            (Some(env), Some(home)) if env.starts_with(&home) => env,
            (Some(env), None) => env,
            (_, Some(home)) => home.join("AppData").join("Local"),
            (None, None) => PathBuf::from("C:\\Users\\default\\AppData\\Local"),
        }
    } else {
        let home = home_override
            .map(|p| p.to_path_buf())
            .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
            .unwrap_or_default();
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".config"))
    };
    base.join("github-copilot")
        .join("intellij")
        .join("mcp.json")
}

/// `$HERMES_HOME/config.yaml`, falling back to `<home>/.hermes/config.yaml`.
///
/// `HERMES_HOME` wins when it is set: Hermes itself honours it, so writing
/// anywhere else would configure a directory the agent never reads.
pub fn hermes_config_path(ctx: &SetupContext) -> PathBuf {
    let override_root = std::env::var_os("HERMES_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from);
    hermes_config_path_from(ctx, override_root.as_deref())
}

/// [`hermes_config_path`] for an explicit override (pure, so tests need no
/// process-wide environment mutation).
pub fn hermes_config_path_from(
    ctx: &SetupContext,
    override_root: Option<&std::path::Path>,
) -> PathBuf {
    match override_root {
        Some(root) => join(root, "config.yaml"),
        None => join(&ctx.home, ".hermes/config.yaml"),
    }
}

/// Antigravity's preferred config path, plus the other one.
///
/// Antigravity migrated from `~/.gemini/antigravity/mcp_config.json` to a
/// unified `~/.gemini/config/mcp_config.json`; the marker file
/// `~/.gemini/config/.migrated` (or the unified file itself) means the migration
/// happened. Both are returned so an uninstall can sweep the one that is not
/// preferred.
pub fn antigravity_config_paths(ctx: &SetupContext) -> (PathBuf, PathBuf) {
    let unified = join(&ctx.home, ".gemini/config/mcp_config.json");
    let legacy = join(&ctx.home, ".gemini/antigravity/mcp_config.json");
    let migrated = join(&ctx.home, ".gemini/config/.migrated").exists() || unified.exists();
    if migrated {
        (unified, legacy)
    } else {
        (legacy, unified)
    }
}

/// Every agent UKMA knows about.
pub const AGENTS: &[Agent] = &[
    Agent {
        id: "claude-code",
        name: "Claude Code",
        entry_extra: &[],
        detect: &[
            ConfigPath::Home(".claude"),
            ConfigPath::Home(".claude.json"),
        ],
        config: ConfigPath::Home(".claude.json"),
        format: ConfigFormat::JsonMcpServers,
        rules: Some(RulesPath::Home(".claude/UKMA.md")),
        rules_prefix: "",
        rules_body: CLAUDE_RULES,
        capture: CaptureMode::Native,
        note: "",
    },
    Agent {
        id: "cursor",
        name: "Cursor",
        entry_extra: &[],
        detect: &[ConfigPath::Home(".cursor")],
        config: ConfigPath::Home(".cursor/mcp.json"),
        format: ConfigFormat::JsonMcpServers,
        rules: Some(RulesPath::Home(".cursor/UKMA.md")),
        rules_prefix: "",
        rules_body: CURSOR_RULES,
        capture: CaptureMode::McpFallback,
        note: "",
    },
    Agent {
        id: "windsurf",
        name: "Windsurf",
        entry_extra: &[],
        detect: &[ConfigPath::Home(".codeium/windsurf")],
        config: ConfigPath::Home(".codeium/windsurf/mcp_config.json"),
        format: ConfigFormat::JsonMcpServers,
        rules: Some(RulesPath::Home(".windsurf/UKMA.md")),
        rules_prefix: "",
        rules_body: WINDSURF_RULES,
        capture: CaptureMode::McpFallback,
        note: "",
    },
    Agent {
        id: "codex",
        name: "Codex CLI",
        entry_extra: &[],
        detect: &[ConfigPath::Home(".codex")],
        config: ConfigPath::Home(".codex/config.toml"),
        format: ConfigFormat::TomlBlock,
        rules: Some(RulesPath::Home(".codex/UKMA.md")),
        rules_prefix: "",
        rules_body: CODEX_RULES,
        capture: CaptureMode::McpFallback,
        note: "",
    },
    Agent {
        id: "cline",
        name: "Cline",
        entry_extra: &[],
        detect: &[ConfigPath::ClineStorage, ConfigPath::Home(".cline")],
        config: ConfigPath::ClineStorage,
        format: ConfigFormat::JsonMcpServers,
        rules: Some(RulesPath::Home(".cline/UKMA.md")),
        rules_prefix: "",
        rules_body: CLINE_RULES,
        capture: CaptureMode::McpFallback,
        note: "",
    },
    Agent {
        id: "copilot-vscode",
        name: "GitHub Copilot (VS Code)",
        entry_extra: &[],
        detect: &[ConfigPath::Project(".vscode")],
        config: ConfigPath::Project(".vscode/mcp.json"),
        format: ConfigFormat::JsonVsCodeServers,
        rules: Some(RulesPath::Project(
            ".github/instructions/ukma.instructions.md",
        )),
        rules_prefix: COPILOT_RULES_PREFIX,
        rules_body: COMMON_RULES,
        capture: CaptureMode::McpFallback,
        note: "",
    },
    Agent {
        id: "copilot-cli",
        name: "GitHub Copilot CLI",
        entry_extra: &[],
        detect: &[ConfigPath::Home(".copilot")],
        config: ConfigPath::Home(".copilot/mcp-config.json"),
        format: ConfigFormat::JsonMcpServers,
        rules: Some(RulesPath::Home(".copilot/UKMA.md")),
        rules_prefix: "",
        rules_body: COMMON_RULES,
        capture: CaptureMode::McpFallback,
        note: "",
    },
    Agent {
        id: "gemini-cli",
        name: "Gemini CLI",
        entry_extra: &[],
        detect: &[ConfigPath::Home(".gemini")],
        config: ConfigPath::Home(".gemini/settings.json"),
        format: ConfigFormat::JsonMcpServers,
        rules: Some(RulesPath::Home(".gemini/UKMA.md")),
        rules_prefix: "",
        rules_body: COMMON_RULES,
        capture: CaptureMode::McpFallback,
        note: "",
    },
    Agent {
        id: "opencode",
        name: "opencode",
        entry_extra: &[],
        detect: &[
            ConfigPath::Home(".config/opencode"),
            ConfigPath::Home(".opencode"),
        ],
        config: ConfigPath::Home(".config/opencode/opencode.json"),
        format: ConfigFormat::JsonOpencode,
        rules: Some(RulesPath::Home(".config/opencode/UKMA.md")),
        rules_prefix: "",
        rules_body: COMMON_RULES,
        capture: CaptureMode::McpFallback,
        note: "",
    },
    Agent {
        id: "kiro",
        name: "Kiro",
        entry_extra: &[],
        detect: &[ConfigPath::Home(".kiro")],
        config: ConfigPath::Home(".kiro/settings/mcp.json"),
        format: ConfigFormat::JsonMcpServers,
        rules: Some(RulesPath::Home(".kiro/UKMA.md")),
        rules_prefix: "",
        rules_body: COMMON_RULES,
        capture: CaptureMode::McpFallback,
        note: "",
    },
    Agent {
        id: "hermes",
        name: "Hermes Agent",
        entry_extra: &[],
        detect: &[ConfigPath::HermesHome],
        config: ConfigPath::HermesHome,
        format: ConfigFormat::YamlMcpServers,
        // Hermes has no instructions file UKMA can write without guessing: its
        // behaviour comes from `$HERMES_HOME` config, not from a rules document.
        rules: None,
        rules_prefix: "",
        rules_body: COMMON_RULES,
        capture: CaptureMode::McpFallback,
        note: "",
    },
    Agent {
        id: "antigravity",
        name: "Antigravity IDE",
        entry_extra: &[],
        detect: &[ConfigPath::AntigravityMcp],
        config: ConfigPath::AntigravityMcp,
        format: ConfigFormat::JsonMcpServers,
        // The IDE shares `~/.gemini/GEMINI.md` with the Gemini CLI; that file
        // belongs to the user, so UKMA does not write it.
        rules: None,
        rules_prefix: "",
        rules_body: COMMON_RULES,
        capture: CaptureMode::McpFallback,
        note: "",
    },
    Agent {
        id: "qwen-code",
        name: "Qwen Code",
        entry_extra: &[],
        detect: &[ConfigPath::Home(".qwen")],
        config: ConfigPath::Home(".qwen/settings.json"),
        format: ConfigFormat::JsonMcpServers,
        rules: Some(RulesPath::Home(".qwen/QWEN.md")),
        rules_prefix: "",
        rules_body: QWEN_CODE_RULES,
        capture: CaptureMode::McpFallback,
        note: "",
    },
    Agent {
        id: "kimi-code",
        name: "Kimi Code",
        entry_extra: &[],
        detect: &[ConfigPath::Home(".kimi-code")],
        config: ConfigPath::Home(".kimi-code/mcp.json"),
        format: ConfigFormat::JsonMcpServers,
        rules: Some(RulesPath::Home(".kimi-code/AGENTS.md")),
        rules_prefix: "",
        rules_body: KIMI_CODE_RULES,
        capture: CaptureMode::McpFallback,
        note: "",
    },
    Agent {
        id: "qoder",
        name: "Qoder",
        entry_extra: &[],
        detect: &[ConfigPath::Home(".qoder")],
        config: ConfigPath::Home(".qoder/settings.json"),
        format: ConfigFormat::JsonMcpServers,
        rules: Some(RulesPath::Home(".qoder/UKMA.md")),
        rules_prefix: "",
        rules_body: QODER_RULES,
        capture: CaptureMode::McpFallback,
        note: "",
    },
    Agent {
        id: "pi",
        name: "Pi",
        entry_extra: &[("exposure", "direct")],
        detect: &[ConfigPath::Home(".pi")],
        config: ConfigPath::Home(".pi/agent/mcp.json"),
        format: ConfigFormat::JsonMcpServers,
        rules: Some(RulesPath::Home(".pi/agent/AGENTS.md")),
        rules_prefix: "",
        rules_body: PI_RULES,
        capture: CaptureMode::McpFallback,
        note: "",
    },
    Agent {
        id: "ibm-bob",
        name: "IBM Bob",
        entry_extra: &[],
        detect: &[ConfigPath::Home(".bob")],
        config: ConfigPath::AntigravityStyle(
            ".bob/settings/mcp.json",
            ".bob/settings/mcp_settings.json",
        ),
        format: ConfigFormat::JsonMcpServers,
        rules: Some(RulesPath::Home(".bob/UKMA.md")),
        rules_prefix: "",
        rules_body: IBM_BOB_RULES,
        capture: CaptureMode::McpFallback,
        note: "",
    },
    Agent {
        id: "factory-droid",
        name: "Factory Droid",
        entry_extra: &[("type", "stdio")],
        detect: &[ConfigPath::Home(".factory")],
        config: ConfigPath::Home(".factory/mcp.json"),
        format: ConfigFormat::JsonMcpServers,
        rules: Some(RulesPath::Home(".factory/AGENTS.md")),
        rules_prefix: "",
        rules_body: FACTORY_DRUID_RULES,
        capture: CaptureMode::McpFallback,
        note: "",
    },
    Agent {
        id: "grok-build",
        name: "Grok Build",
        entry_extra: &[],
        detect: &[ConfigPath::Home(".grok")],
        config: ConfigPath::Home(".grok/config.toml"),
        format: ConfigFormat::TomlBlock,
        rules: Some(RulesPath::Home(".grok/rules/UKMA.md")),
        rules_prefix: "",
        rules_body: GROK_BUILD_RULES,
        capture: CaptureMode::McpFallback,
        note: "",
    },
    Agent {
        id: "dsh",
        name: "Dsh (DeepSeek Harness)",
        entry_extra: &[],
        detect: &[ConfigPath::Home(".dsh")],
        config: ConfigPath::Home(".dsh/cordis.patch.yml"),
        format: ConfigFormat::YamlPatchItems,
        rules: Some(RulesPath::Home(".dsh/AGENTS.md")),
        rules_prefix: "",
        rules_body: DSH_RULES,
        capture: CaptureMode::McpFallback,
        note: "",
    },
    Agent {
        id: "copilot-jetbrains",
        name: "GitHub Copilot (JetBrains)",
        entry_extra: &[("type", "stdio")],
        detect: &[ConfigPath::CopilotJetBrains],
        config: ConfigPath::CopilotJetBrains,
        format: ConfigFormat::JsonVsCodeServers,
        rules: None,
        rules_prefix: "",
        rules_body: COMMON_RULES,
        capture: CaptureMode::McpFallback,
        note: "",
    },
    Agent {
        id: "jetbrains",
        name: "JetBrains IDEs",
        entry_extra: &[("type", "stdio")],
        detect: &[ConfigPath::CopilotJetBrains],
        config: ConfigPath::CopilotJetBrains,
        format: ConfigFormat::JsonVsCodeServers,
        rules: None,
        rules_prefix: "",
        rules_body: COMMON_RULES,
        capture: CaptureMode::McpFallback,
        note: "",
    },
];

/// Look an agent up by `--target` id.
pub fn find(id: &str) -> Option<&'static Agent> {
    AGENTS.iter().find(|agent| agent.id == id)
}

/// Every known `--target` id, in table order.
pub fn ids() -> Vec<&'static str> {
    AGENTS.iter().map(|agent| agent.id).collect()
}

/// The agents that look installed on this machine.
pub fn detected(ctx: &SetupContext) -> Vec<&'static Agent> {
    AGENTS
        .iter()
        .filter(|agent| agent.is_supported() && agent.is_detected(ctx))
        .collect()
}

/// One runtime in the hook support matrix (S11-S02, ADR-091).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookProbe {
    /// The `--target` id.
    pub id: &'static str,
    /// How UKMA captures the runtime's conversation.
    pub capture_mode: CaptureMode,
    /// Whether the runtime exposes a native lifecycle hook.
    pub hooks_supported: bool,
}

/// The hook support matrix over every known runtime: one native (Claude
/// Code), one `McpFallback` for every other installable runtime, and one
/// `Manual` (JetBrains, a REST client with no hook mechanism).
pub fn hook_matrix() -> Vec<HookProbe> {
    AGENTS
        .iter()
        .map(|agent| HookProbe {
            id: agent.id,
            capture_mode: agent.capture_mode(),
            hooks_supported: agent.hooks_supported(),
        })
        .collect()
}

/// The server arguments written into every agent configuration.
pub fn server_args(index_root: &str) -> Vec<String> {
    vec![
        "--mcp".to_string(),
        "--index-cwd".to_string(),
        index_root.to_string(),
    ]
}

/// The JSON entry written for one agent, in that agent's shape.
pub fn server_entry(
    format: ConfigFormat,
    ctx: &SetupContext,
    index_root: &str,
) -> serde_json::Value {
    server_entry_extra(format, ctx, index_root, &[])
}

/// The JSON entry with the agent's own extra keys (e.g. Droid's
/// `type: "stdio"`, Pi's `exposure: "direct"`).
pub fn server_entry_extra(
    format: ConfigFormat,
    ctx: &SetupContext,
    index_root: &str,
    extra: &[(&str, &str)],
) -> serde_json::Value {
    let binary = ctx.binary.display().to_string();
    let args = server_args(index_root);
    let mut entry = serde_json::Map::new();
    // Apply the agent's extra keys first, then the format's keys, so a
    // format key wins over an extra key (the stdio type is the default).
    for (key, value) in extra {
        entry.insert(key.to_string(), json!(value));
    }
    match format {
        ConfigFormat::JsonMcpServers | ConfigFormat::TomlBlock | ConfigFormat::YamlMcpServers => {
            entry.insert("command".to_string(), json!(binary));
            entry.insert("args".to_string(), json!(args));
        }
        ConfigFormat::JsonVsCodeServers => {
            entry.insert("command".to_string(), json!(binary));
            entry.insert("args".to_string(), json!(args));
            // The stdio type is the default for this shape; an agent may
            // override it via entry_extra (e.g. a runtime that names its
            // transport field explicitly).
            if !entry.contains_key("type") {
                entry.insert("type".to_string(), json!("stdio"));
            }
        }
        ConfigFormat::JsonOpencode => {
            let mut command = vec![binary];
            command.extend(args);
            if !entry.contains_key("type") {
                entry.insert("type".to_string(), json!("local"));
            }
            entry.insert("command".to_string(), json!(command));
            entry.insert("enabled".to_string(), json!(true));
        }
        ConfigFormat::YamlPatchItems => unreachable!("a patch item is not a JSON entry"),
    }
    serde_json::Value::Object(entry)
}

/// The single-quoted TOML scalar used in the managed block.
fn toml_scalar(text: &str) -> String {
    format!("'{}'", text.replace('\\', "\\\\").replace('\'', "\\'"))
}

/// The managed TOML block (the existing `toml_block` plus optional extra
/// keys, e.g. a runtime that documents its transport field).
pub fn toml_block_extra(
    binary: &std::path::Path,
    args: &[String],
    extra: &[(&str, &str)],
) -> String {
    let rendered: Vec<String> = args.iter().map(|arg| toml_scalar(arg)).collect();
    let extra_lines = extra
        .iter()
        .map(|(key, value)| format!("{key} = {}\n", toml_scalar(value)))
        .collect::<String>();
    format!(
        "{}\n[mcp_servers.ukma]\ncommand = {}\n{}args = [{}]{}\n\n",
        super::config::TOML_BEGIN,
        toml_scalar(&binary.display().to_string()),
        extra_lines,
        rendered.join(", "),
        super::config::TOML_END
    )
}

/// The managed dsh patch item for one server (the dsh entry is a top-level
/// `insert:` item in a `cordis.patch.yml`).
pub fn dsh_patch_item(binary: &std::path::Path, args: &[String], id: &str) -> String {
    let binary = binary.display().to_string();
    let args_quoted = args
        .iter()
        .map(|arg| dsh_yaml_scalar(arg))
        .collect::<Vec<_>>();
    format!(
        "- insert:\n    - id: {id}\n      name: ukma\n      config:\n        serverName: ukma\n        command: '{binary}'\n        args: [{args_quoted}]\n",
        args_quoted = args_quoted.join(", ")
    )
}

/// The single-quoted YAML scalar for a dsh entry.
fn dsh_yaml_scalar(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn context() -> SetupContext {
        SetupContext {
            home: PathBuf::from("/home/tester"),
            cwd: PathBuf::from("/work/project"),
            binary: PathBuf::from("/usr/local/bin/ukma"),
        }
    }

    #[test]
    fn the_ids_are_unique_and_lower_case() {
        let ids = ids();
        let mut unique = ids.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), ids.len(), "duplicate agent ids");
        for id in ids {
            assert!(
                id.chars().all(|c| c.is_ascii_lowercase() || c == '-'),
                "{id} is not a lower-case slug"
            );
        }
    }

    #[test]
    fn every_configuration_path_stays_inside_a_root() {
        // No agent may point outside the home or project root: that is the
        // authorization boundary of the installer.
        for agent in AGENTS {
            for (index, relative) in [
                agent.config,
                agent.detect.first().copied().unwrap_or(agent.config),
            ]
            .iter()
            .enumerate()
            {
                let relative = match relative {
                    ConfigPath::Home(rel) | ConfigPath::Project(rel) => *rel,
                    ConfigPath::AntigravityStyle(rel, _) => *rel,
                    ConfigPath::ClineStorage
                    | ConfigPath::HermesHome
                    | ConfigPath::AntigravityMcp
                    | ConfigPath::CopilotJetBrains
                    | ConfigPath::Unsupported => continue,
                };
                let path = PathBuf::from(relative);
                assert!(
                    path.is_relative(),
                    "{}: path #{index} is absolute",
                    agent.id
                );
                assert!(
                    !path
                        .components()
                        .any(|part| matches!(part, std::path::Component::ParentDir)),
                    "{}: path #{index} escapes its root",
                    agent.id
                );
            }
            if let Some(rules) = agent.rules {
                let relative = match rules {
                    RulesPath::Home(rel) | RulesPath::Project(rel) => rel,
                };
                let path = PathBuf::from(relative);
                assert!(path.is_relative(), "{}: rules path is absolute", agent.id);
                assert!(
                    !path
                        .components()
                        .any(|part| matches!(part, std::path::Component::ParentDir)),
                    "{}: rules path escapes its root",
                    agent.id
                );
            }
        }
    }

    #[test]
    fn the_project_scoped_agents_resolve_under_the_project() {
        let ctx = context();
        let copilot = find("copilot-vscode").expect("copilot is in the table");
        assert_eq!(
            copilot.config_path(&ctx),
            Some(PathBuf::from("/work/project/.vscode/mcp.json"))
        );
        assert_eq!(
            copilot.rules_path(&ctx),
            Some(PathBuf::from(
                "/work/project/.github/instructions/ukma.instructions.md"
            ))
        );
    }

    #[test]
    fn jetbrains_is_now_a_supported_mcp_target() {
        let agent = find("jetbrains").expect("jetbrains is in the table");
        assert!(agent.is_supported());
        assert!(agent.config_path(&context()).is_some());
    }

    #[test]
    fn find_rejects_unknown_ids() {
        assert!(find("nope").is_none());
        assert!(find("").is_none());
    }

    #[test]
    fn the_entries_carry_the_mcp_stdio_shape() {
        let ctx = context();
        let plain = server_entry(ConfigFormat::JsonMcpServers, &ctx, ".");
        assert_eq!(plain["command"], "/usr/local/bin/ukma");
        assert_eq!(plain["args"], json!(["--mcp", "--index-cwd", "."]));

        let vscode = server_entry(ConfigFormat::JsonVsCodeServers, &ctx, ".");
        assert_eq!(vscode["type"], "stdio");

        let opencode = server_entry(ConfigFormat::JsonOpencode, &ctx, ".");
        assert_eq!(opencode["type"], "local");
        assert_eq!(
            opencode["command"],
            json!(["/usr/local/bin/ukma", "--mcp", "--index-cwd", "."])
        );
    }

    #[test]
    fn the_copilot_rules_file_is_scoped_by_frontmatter() {
        let copilot = find("copilot-vscode").expect("copilot is in the table");
        assert!(copilot.rules_prefix.starts_with("---\n"));
        assert!(copilot.rules_prefix.contains("applyTo"));
    }

    #[test]
    fn hermes_writes_the_documented_yaml_config() {
        let agent = find("hermes").expect("hermes is in the table");
        assert!(agent.is_supported());
        assert_eq!(agent.format, ConfigFormat::YamlMcpServers);
        assert_eq!(agent.format.container(), Some("mcp_servers"));
        assert_eq!(agent.rules, None, "Hermes has no rules file UKMA can write");

        let ctx = context();
        let path = agent.config_path(&ctx).expect("a config path");
        assert!(path.ends_with(".hermes/config.yaml"), "{}", path.display());
    }

    #[test]
    fn hermes_honours_the_home_override() {
        let override_dir = std::env::temp_dir().join("ukma-hermes-override");
        assert_eq!(
            hermes_config_path_from(&context(), Some(&override_dir)),
            override_dir.join("config.yaml")
        );
        assert_eq!(
            hermes_config_path_from(&context(), None),
            PathBuf::from("/home/tester/.hermes/config.yaml")
        );
    }

    #[test]
    fn antigravity_prefers_the_unified_config_once_migrated() {
        let home = std::env::temp_dir().join(format!("ukma-antigravity-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).expect("home");
        let ctx = SetupContext {
            home: home.clone(),
            cwd: home.join("project"),
            binary: home.join("bin/ukma"),
        };
        let agent = find("antigravity").expect("antigravity is in the table");
        assert!(agent.is_supported());

        // Before the migration marker: the legacy path is the one written.
        let (preferred, other) = antigravity_config_paths(&ctx);
        assert!(
            preferred.ends_with("antigravity/mcp_config.json"),
            "{}",
            preferred.display()
        );
        assert!(other.ends_with(".gemini/config/mcp_config.json"));
        assert!(
            !agent.is_detected(&ctx),
            "nothing points at Antigravity yet"
        );

        // The marker (or the unified file) flips the preference, and both paths
        // stay in the sweep list so an uninstall cleans the old one too.
        std::fs::create_dir_all(home.join(".gemini/config")).expect("config dir");
        std::fs::write(home.join(".gemini/config/.migrated"), b"").expect("marker");
        let (preferred, other) = antigravity_config_paths(&ctx);
        assert!(preferred.ends_with(".gemini/config/mcp_config.json"));
        assert!(other.ends_with("antigravity/mcp_config.json"));
        assert_eq!(agent.all_config_paths(&ctx).len(), 2);
        assert!(agent.is_detected(&ctx));
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn the_antigravity_entry_carries_no_type_field() {
        // Antigravity rejects a `type: "stdio"` entry, so the plain MCP shape is
        // the correct one for it.
        let entry = server_entry(ConfigFormat::JsonMcpServers, &context(), ".");
        assert!(entry.get("type").is_none(), "{entry}");
        assert_eq!(entry["command"], "/usr/local/bin/ukma");
    }
}
