//! W-4.6 MCP tool registry: `revision` / `input_revision` (sha256), the
//! five-step invoke order (credential resolution **after** the resource-access
//! check), `require_read_only` refusal of destructive tools, and the 60s
//! no-retry policy.
//!
//! Honest boundary: the `mcp_tool.register` / `find` / `invoke` / `unregister`
//! operations are confirmed present in the contract registry; this module
//! adds the **pure policy** the plan row names — the revision /
//! input-revision hashing, the five-step invoke ordering invariant, the
//! read-only refusal, and the no-retry policy — without touching the
//! wire-level API.

use sha2::{Digest, Sha256};

/// A registered MCP tool definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpTool {
    /// The tool name.
    pub name: String,
    /// The input JSON Schema (a string form).
    pub input_schema: String,
    /// Whether the tool is destructive.
    pub destructive: bool,
}

/// `revision` = sha256(the whole tool): a function of name, input schema, and
/// destructiveness.
pub fn revision_of(tool: &McpTool) -> String {
    let mut hasher = Sha256::new();
    hasher.update(tool.name.as_bytes());
    hasher.update([0u8]);
    hasher.update(tool.input_schema.as_bytes());
    hasher.update([0u8]);
    hasher.update([if tool.destructive { 1u8 } else { 0u8 }]);
    hex(&hasher.finalize())
}

/// `input_revision` = sha256({name, inputSchema}).
pub fn input_revision_of(name: &str, input_schema: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(name.as_bytes());
    hasher.update([0u8]);
    hasher.update(input_schema.as_bytes());
    hex(&hasher.finalize())
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// The five-step invoke order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvokeStep {
    /// 1: resolve the tool (find by revision).
    Resolve,
    /// 2: validate the input against its JSON Schema.
    ValidateInputSchema,
    /// 3: the resource-access check.
    ResourceAccessCheck,
    /// 4: server-side credential resolution (after the access check).
    CredentialResolution,
    /// 5: execute the tool.
    Execute,
}

/// The five-step invoke order.
pub fn invoke_sequence() -> [InvokeStep; 5] {
    [
        InvokeStep::Resolve,
        InvokeStep::ValidateInputSchema,
        InvokeStep::ResourceAccessCheck,
        InvokeStep::CredentialResolution,
        InvokeStep::Execute,
    ]
}

/// Invariant: credential resolution (step 4) comes after the resource-access
/// check (step 3) — never before it.
pub fn credential_after_access_check() -> bool {
    let seq = invoke_sequence();
    match (
        seq.iter()
            .position(|s| *s == InvokeStep::ResourceAccessCheck),
        seq.iter()
            .position(|s| *s == InvokeStep::CredentialResolution),
    ) {
        (Some(a), Some(c)) => a < c,
        _ => false,
    }
}

/// `require_read_only` refuses destructive tools.
pub fn is_allowed(tool: &McpTool, require_read_only: bool) -> bool {
    !require_read_only || !tool.destructive
}

/// The no-retry bound: a tool is not retried after 60 seconds.
pub const NO_RETRY_AFTER_MS: u64 = 60_000;

/// Whether a retry is allowed at the given elapsed time (no retry after 60s).
pub fn should_retry(elapsed_ms: u64) -> bool {
    elapsed_ms < NO_RETRY_AFTER_MS
}

/// A revision change requires a re-find.
pub fn needs_refind(old_revision: &str, new_revision: &str) -> bool {
    old_revision != new_revision
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool(name: &str, schema: &str, destructive: bool) -> McpTool {
        McpTool {
            name: name.to_string(),
            input_schema: schema.to_string(),
            destructive,
        }
    }

    #[test]
    fn the_revision_is_a_sha256_of_the_whole_tool() {
        let a = tool("search", "{\"type\":\"object\"}", false);
        let mut b = a.clone();
        b.destructive = true;
        assert_eq!(revision_of(&a).len(), 64);
        assert_ne!(revision_of(&a), revision_of(&b));
        // input_revision is a function of {name, inputSchema} only.
        assert_eq!(
            input_revision_of("search", "{\"type\":\"object\"}"),
            input_revision_of("search", "{\"type\":\"object\"}")
        );
        assert_ne!(
            input_revision_of("search", "{\"type\":\"object\"}"),
            input_revision_of("search", "{\"type\":\"array\"}")
        );
    }

    #[test]
    fn the_credential_resolution_comes_after_the_access_check() {
        assert!(credential_after_access_check());
        let seq = invoke_sequence();
        assert_eq!(seq.len(), 5);
    }

    #[test]
    fn require_read_only_refuses_destructive_tools() {
        let readonly = tool("get", "{}", false);
        let destructive = tool("delete", "{}", true);
        assert!(is_allowed(&readonly, true));
        assert!(!is_allowed(&destructive, true));
        assert!(is_allowed(&destructive, false));
    }

    #[test]
    fn there_is_no_retry_after_sixty_seconds() {
        assert!(should_retry(59_999));
        assert!(!should_retry(60_000));
        assert!(!should_retry(61_000));
    }

    #[test]
    fn a_revision_change_requires_a_refind() {
        assert!(needs_refind("abc", "def"));
        assert!(!needs_refind("abc", "abc"));
    }
}
