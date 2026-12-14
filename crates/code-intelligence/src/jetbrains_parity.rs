//! W-6.3 — JetBrains parity (Code Vision, graph panel, one-click MCP
//! registration).
//!
//! Honest boundary: the JetBrains plugin (`jetbrains`, Gradle/Kotlin) is
//! confirmed present. What this slice adds is the **pure policy** the
//! plan row names: the three parity features (Code Vision — parity with
//! the VS Code CodeLens set; the graph panel — the impact / graph
//! visualization; one-click MCP registration — the IDE registers the
//! UKMA MCP server in a single click), each pinned to a named
//! capability, with the invariant that the parity set is exactly these
//! three. Implemented as a pure, deterministic policy module; nothing is
//! copied from upstream.
//!
//! Capability note: Code Vision and one-click MCP registration are
//! IDE-side capability tokens (they compose existing operations); the
//! graph panel maps to the existing `code.analyze_impact` operation.

/// The number of JetBrains parity features.
pub const PARITY_FEATURE_COUNT: usize = 3;

/// The three JetBrains parity features.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParityFeature {
    /// Code Vision (inline code intelligence; parity with CodeLens).
    CodeVision,
    /// The graph panel (impact / graph visualization).
    GraphPanel,
    /// One-click MCP registration.
    OneClickMcp,
}

impl ParityFeature {
    /// The three features, in a stable order.
    pub const ALL: [Self; 3] = [Self::CodeVision, Self::GraphPanel, Self::OneClickMcp];

    /// Wire token.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::CodeVision => "code-vision",
            Self::GraphPanel => "graph-panel",
            Self::OneClickMcp => "one-click-mcp",
        }
    }

    /// Parse a wire token.
    pub fn from_token(token: &str) -> Option<Self> {
        Self::ALL.iter().find(|f| f.as_str() == token).copied()
    }

    /// The named capability the feature is pinned to.
    pub fn capability(self) -> &'static str {
        match self {
            // Code Vision is parity with the CodeLens set (a capability
            // token composing the three lens operations).
            Self::CodeVision => "code.vision",
            // The graph panel maps to the existing impact operation.
            Self::GraphPanel => "code.analyze_impact",
            // One-click MCP registration is an IDE-side capability token.
            Self::OneClickMcp => "mcp.register",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn the_three_parity_features_round_trip() {
        assert_eq!(PARITY_FEATURE_COUNT, 3);
        for feature in ParityFeature::ALL {
            assert_eq!(ParityFeature::from_token(feature.as_str()), Some(feature));
            assert!(!feature.capability().is_empty());
        }
        assert_eq!(ParityFeature::from_token("bogus"), None);
    }

    #[test]
    fn the_parity_set_is_exactly_three_with_distinct_capabilities() {
        // The parity set is exactly these three features.
        assert_eq!(ParityFeature::ALL.len(), 3);
        // Distinct capabilities per feature.
        let caps: HashSet<&str> = ParityFeature::ALL.iter().map(|f| f.capability()).collect();
        assert_eq!(caps.len(), 3);
        // The graph panel maps to the existing impact operation.
        assert_eq!(
            ParityFeature::GraphPanel.capability(),
            "code.analyze_impact"
        );
    }
}
