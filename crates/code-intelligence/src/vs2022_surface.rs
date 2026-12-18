//! C-class — VS 2022 extension surface: the three commands (Explore /
//! Memory Search / Status) each pinned to a named existing operation, the
//! dot->underscore tool-name mapping, and the long-lived `ukma --mcp` stdio
//! child (line-delimited JSON-RPC 2.0).
//!
//! Honest boundary: this is a clean-room design port. The `vs2022-extension`
//! (C#) speaks the same line-delimited JSON-RPC 2.0 protocol the DSH plugin
//! and the VS Code extension use — it does **not** speak LSP (UKMA has no LSP
//! endpoint). What this slice pins is the pure policy the surface is built on:
//! the three commands each pinned to a named existing operation, the tool-name
//! mapping, and the long-lived-child transport fact. Nothing is copied from the
//! upstream (the upstream `vs-extension` speaks LSP to `codegraph-server`) and
//! no new public operation is added.

/// The number of commands (Explore / Memory Search / Status).
pub const COMMAND_COUNT: usize = 3;
/// The transport: a long-lived `ukma --mcp` child (line-delimited JSON-RPC 2.0
/// over stdio) — not a per-command spawn, and not LSP.
pub const TRANSPORT: &str = "ukma-mcp-stdio-jsonrpc";
/// The protocol the child speaks.
pub const PROTOCOL: &str = "jsonrpc-2.0-line-delimited";
/// There is no LSP endpoint (the design difference, stated plainly).
pub const NO_LSP: &str = "no-lsp";

/// The three commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Vs2022Command {
    /// `UKMA: Explore` — read the context for a symbol.
    Explore,
    /// `UKMA: Memory Search` — recall memories matching a query.
    MemorySearch,
    /// `UKMA: Status` — the capabilities probe.
    Status,
}

impl Vs2022Command {
    /// The three commands, in a stable order.
    pub const ALL: [Self; 3] = [Self::Explore, Self::MemorySearch, Self::Status];

    /// Wire token.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Explore => "explore",
            Self::MemorySearch => "memory_search",
            Self::Status => "status",
        }
    }

    /// Parse a wire token.
    pub fn from_token(token: &str) -> Option<Self> {
        Self::ALL.iter().find(|c| c.as_str() == token).copied()
    }

    /// The named existing operation the command is pinned to.
    pub fn operation(self) -> &'static str {
        match self {
            Self::Explore => "code.get_read_context",
            Self::MemorySearch => "memory.search",
            Self::Status => "system.capabilities",
        }
    }
}

/// The `ukma` operation id (dot form) -> MCP tool name (underscore form).
/// `code.get_read_context` -> `ukma_code_get_read_context_v1`.
pub fn tool_name_for(operation_id: &str) -> String {
    format!("ukma_{}{}", operation_id.replace('.', "_"), "_v1")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn the_three_commands_round_trip_and_are_distinct_operations() {
        assert_eq!(COMMAND_COUNT, 3);
        for cmd in Vs2022Command::ALL {
            assert_eq!(Vs2022Command::from_token(cmd.as_str()), Some(cmd));
            assert!(!cmd.operation().is_empty());
        }
        assert_eq!(Vs2022Command::from_token("bogus"), None);
        // Distinct operations per command (no two commands point at one op).
        let ops: HashSet<&str> = Vs2022Command::ALL.iter().map(|c| c.operation()).collect();
        assert_eq!(ops.len(), 3);
    }

    #[test]
    fn the_commands_are_pinned_to_named_existing_operations() {
        assert_eq!(Vs2022Command::Explore.operation(), "code.get_read_context");
        assert_eq!(Vs2022Command::MemorySearch.operation(), "memory.search");
        assert_eq!(Vs2022Command::Status.operation(), "system.capabilities");
    }

    #[test]
    fn the_tool_name_mapping_matches_the_underscore_form() {
        assert_eq!(
            tool_name_for("code.get_read_context"),
            "ukma_code_get_read_context_v1"
        );
        assert_eq!(tool_name_for("memory.search"), "ukma_memory_search_v1");
        assert_eq!(
            tool_name_for("system.capabilities"),
            "ukma_system_capabilities_v1"
        );
    }

    #[test]
    fn the_transport_is_a_long_lived_mcp_stdio_child_not_lsp() {
        assert_eq!(TRANSPORT, "ukma-mcp-stdio-jsonrpc");
        assert_eq!(PROTOCOL, "jsonrpc-2.0-line-delimited");
        assert_eq!(NO_LSP, "no-lsp");
    }
}
