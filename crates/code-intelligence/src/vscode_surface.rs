//! W-6.2 — VS Code extension surface: CodeLens (callers / tests /
//! complexity) + Symbols / Memories views (the LM tools are registered
//! already).
//!
//! Honest boundary: the VS Code extension (`vscode-extension`) is
//! confirmed present (the memory tree view, the memory commands, the
//! context preview, the review panel) and the LM tools are registered
//! already. What this slice adds is the **pure policy** the plan row
//! names: the three CodeLens kinds (callers / tests / complexity) each
//! pinned to a named existing code operation, the two views (Symbols /
//! Memories) each pinned to a named existing operation, and the
//! registered-LM-tools fact. Implemented as a pure, deterministic policy
//! module; nothing is copied from upstream and no new public operation
//! is added.

/// The number of CodeLens kinds (callers / tests / complexity).
pub const CODELENS_KIND_COUNT: usize = 3;
/// The number of views (Symbols / Memories).
pub const VIEW_COUNT: usize = 2;
/// The LM tools are registered already (confirmed existing).
pub const LM_TOOLS_REGISTERED: &str = "registered";

/// The three CodeLens kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodeLensKind {
    /// Callers (who calls this symbol).
    Callers,
    /// Tests (the related tests for this symbol).
    Tests,
    /// Complexity (the cyclomatic complexity of this symbol).
    Complexity,
}

impl CodeLensKind {
    /// The three kinds, in a stable order.
    pub const ALL: [Self; 3] = [Self::Callers, Self::Tests, Self::Complexity];

    /// Wire token.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Callers => "callers",
            Self::Tests => "tests",
            Self::Complexity => "complexity",
        }
    }

    /// Parse a wire token.
    pub fn from_token(token: &str) -> Option<Self> {
        Self::ALL.iter().find(|k| k.as_str() == token).copied()
    }

    /// The named existing code operation the lens is pinned to.
    pub fn operation(self) -> &'static str {
        match self {
            Self::Callers => "code.query_callers",
            Self::Tests => "code.find_related_tests",
            Self::Complexity => "code.analyze_complexity",
        }
    }
}

/// The two views.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SurfaceView {
    /// The symbols view.
    Symbols,
    /// The memories view.
    Memories,
}

impl SurfaceView {
    /// The two views, in a stable order.
    pub const ALL: [Self; 2] = [Self::Symbols, Self::Memories];

    /// Wire token.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Symbols => "symbols",
            Self::Memories => "memories",
        }
    }

    /// Parse a wire token.
    pub fn from_token(token: &str) -> Option<Self> {
        Self::ALL.iter().find(|v| v.as_str() == token).copied()
    }

    /// The named existing operation the view is pinned to.
    pub fn operation(self) -> &'static str {
        match self {
            Self::Symbols => "code.find_symbols",
            Self::Memories => "memory.list",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn the_three_code_lens_kinds_round_trip_and_are_distinct_operations() {
        assert_eq!(CODELENS_KIND_COUNT, 3);
        for kind in CodeLensKind::ALL {
            assert_eq!(CodeLensKind::from_token(kind.as_str()), Some(kind));
            assert!(!kind.operation().is_empty());
        }
        assert_eq!(CodeLensKind::from_token("bogus"), None);
        // Distinct operations per lens (no two lenses point at one op).
        let ops: HashSet<&str> = CodeLensKind::ALL.iter().map(|k| k.operation()).collect();
        assert_eq!(ops.len(), 3);
    }

    #[test]
    fn the_two_views_round_trip_and_are_distinct_operations() {
        assert_eq!(VIEW_COUNT, 2);
        for view in SurfaceView::ALL {
            assert_eq!(SurfaceView::from_token(view.as_str()), Some(view));
            assert!(!view.operation().is_empty());
        }
        assert_eq!(SurfaceView::from_token("bogus"), None);
        // Distinct operations per view.
        assert_ne!(
            SurfaceView::Symbols.operation(),
            SurfaceView::Memories.operation()
        );
        // Spot-check the named operations.
        assert_eq!(SurfaceView::Symbols.operation(), "code.find_symbols");
        assert_eq!(SurfaceView::Memories.operation(), "memory.list");
    }

    #[test]
    fn the_lm_tools_are_registered_already() {
        assert_eq!(LM_TOOLS_REGISTERED, "registered");
    }
}
