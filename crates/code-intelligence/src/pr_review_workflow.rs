//! W-6.4 — GitHub Action PR review workflow (flag -> pr_context ->
//! marker update).
//!
//! Honest boundary: the GitHub Action (`github-action`, `action.yaml` +
//! `run.sh`) is confirmed present — it indexes the PR checkout as the
//! `@cwd` revision, runs one tool by name, and posts the result as a
//! review comment. What this slice adds is the **pure policy** the
//! plan row names: the three-stage PR review workflow contract (the
//! equivalent flag `--graph-only --run-tool pr_context` -> the
//! `code.pr_context` operation -> the CI marker comment update, which
//! is the W-3.8 `code.change_classify` operation, in the code domain),
//! with the invariant that the three stages run in that exact order.
//! Implemented as a pure, deterministic policy module; nothing is copied
//! from upstream and no new public operation is added.

/// The number of PR review workflow stages.
pub const WORKFLOW_STAGE_COUNT: usize = 3;
/// The equivalent flag: `--graph-only`.
pub const FLAG_GRAPH_ONLY: &str = "--graph-only";
/// The equivalent flag: `--run-tool`.
pub const FLAG_RUN_TOOL: &str = "--run-tool";
/// The tool named by the flag set.
pub const RUN_TOOL_PR_CONTEXT: &str = "pr_context";

/// The three PR review workflow stages, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// The flag set (`--graph-only --run-tool pr_context`).
    Flag,
    /// The `code.pr_context` operation.
    PrContext,
    /// The CI marker comment update (the W-3.8 `code.change_classify`
    /// operation, in the code domain).
    MarkerUpdate,
}

impl Stage {
    /// The three stages, in a stable order.
    pub const ALL: [Self; 3] = [Self::Flag, Self::PrContext, Self::MarkerUpdate];

    /// Wire token.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Flag => "flag",
            Self::PrContext => "pr_context",
            Self::MarkerUpdate => "marker_update",
        }
    }

    /// Parse a wire token.
    pub fn from_token(token: &str) -> Option<Self> {
        Self::ALL.iter().find(|s| s.as_str() == token).copied()
    }
}

/// The exact order of the three stages.
pub fn workflow_order() -> [Stage; 3] {
    Stage::ALL
}

/// The equivalent flag set: `--graph-only --run-tool pr_context`.
pub fn equivalent_flag_set() -> [&'static str; 3] {
    [FLAG_GRAPH_ONLY, FLAG_RUN_TOOL, RUN_TOOL_PR_CONTEXT]
}

/// The named existing operation each stage is pinned to (the flag names
/// the tool; the middle stage is `code.pr_context`; the marker update is
/// the W-3.8 `code.change_classify` operation).
pub fn stage_operation(stage: Stage) -> &'static str {
    match stage {
        Stage::Flag => "pr_context",
        Stage::PrContext => "code.pr_context",
        Stage::MarkerUpdate => "code.change_classify",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_three_stages_run_in_the_exact_order() {
        assert_eq!(WORKFLOW_STAGE_COUNT, 3);
        let order = workflow_order();
        assert_eq!(order[0], Stage::Flag);
        assert_eq!(order[1], Stage::PrContext);
        assert_eq!(order[2], Stage::MarkerUpdate);
        for stage in Stage::ALL {
            assert_eq!(Stage::from_token(stage.as_str()), Some(stage));
            assert!(!stage_operation(stage).is_empty());
        }
        assert_eq!(Stage::from_token("bogus"), None);
    }

    #[test]
    fn the_equivalent_flag_is_graph_only_run_tool_pr_context() {
        let flags = equivalent_flag_set();
        assert_eq!(flags, ["--graph-only", "--run-tool", "pr_context"]);
        // The middle stage is the pr_context operation; the marker
        // update is the W-3.8 change_classify operation (code domain).
        assert_eq!(stage_operation(Stage::PrContext), "code.pr_context");
        assert_eq!(stage_operation(Stage::MarkerUpdate), "code.change_classify");
    }
}
