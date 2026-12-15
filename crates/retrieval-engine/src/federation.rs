//! W-4.7 TC2-federation: **design only** (no implementation; federation is a
//! separate case). The `impact cross_project` parameter maintains an honest
//! [`FederationOutcome::ModelUnavailable`] refusal (C-4: never silently
//! degrade, never fabricate).
//!
//! **Layering (why there are two `federation` modules):** this module is the
//! *result-type* layer — it pins the honest refusal shape for the
//! `impact cross_project` parameter so a regression to a silent or fabricated
//! result is caught by the golden. The C6 **protocol** layer (the
//! separate-process bridge envelope, the connector delegation verdicts and the
//! invariants) lives in [`code-intelligence::federation`](../code-intelligence/src/federation.rs)
//! and is an optional, feature-gated extension (D6 C-b); it is never the
//! default path, and C-c (code merge) remains prohibited. The two are
//! complementary by design, not a duplication: a lower crate (this one) cannot
//! depend on the higher `code-intelligence` crate, so the protocol stays
//! where it is and this module only owns the refusal shape.
//!
//! Honest boundary: federation is a **named deviation** (not implemented; it
//! is a separate case). The `impact cross_project` scope therefore never
//! degrades silently — it is refused with the honest `ModelUnavailable`
//! shape. This module pins that refusal shape so a regression to a silent or
//! fabricated result is caught by the golden.

/// The outcome of a federation-scoped `impact cross_project` request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FederationOutcome {
    /// The honest refusal: the capability is unavailable (C-4). The wire
    /// token is `MODEL_UNAVAILABLE`.
    ModelUnavailable,
    /// A silent (no-refusal) outcome — a C-4 violation.
    Silent,
    /// A fabricated outcome — a C-4 violation.
    Fabricated,
}

impl FederationOutcome {
    /// Whether this is the honest refusal (not a silent / fabricated
    /// degradation).
    pub fn is_honest_refusal(&self) -> bool {
        matches!(self, Self::ModelUnavailable)
    }

    /// The wire token for this outcome.
    pub fn wire_token(&self) -> &'static str {
        match self {
            Self::ModelUnavailable => "MODEL_UNAVAILABLE",
            Self::Silent => "SILENT",
            Self::Fabricated => "FABRICATED",
        }
    }
}

/// The named-deviation identifier for TC2-federation (registered as a named
/// deviation per §14; not implemented; a separate case).
pub const FEDERATION_NAMED_DEVIATION_ID: &str = "DEV-TC2-FEDERATION";

/// Whether federation is a named deviation (not implemented; a separate case).
pub fn federation_is_named_deviation() -> bool {
    !FEDERATION_NAMED_DEVIATION_ID.is_empty()
}

/// The `impact cross_project` parameter's honest refusal shape: it is always
/// a [`FederationOutcome::ModelUnavailable`] — never a silent or fabricated
/// result.
pub fn impact_cross_project_outcome() -> FederationOutcome {
    FederationOutcome::ModelUnavailable
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_impact_cross_project_is_an_honest_model_unavailable_refusal() {
        let out = impact_cross_project_outcome();
        assert!(out.is_honest_refusal());
        assert_eq!(out.wire_token(), "MODEL_UNAVAILABLE");
    }

    #[test]
    fn a_silent_or_fabricated_outcome_is_not_an_honest_refusal() {
        assert!(!FederationOutcome::Silent.is_honest_refusal());
        assert!(!FederationOutcome::Fabricated.is_honest_refusal());
    }

    #[test]
    fn federation_is_a_named_deviation() {
        assert!(federation_is_named_deviation());
    }
}
