//! W-7.6 — the §43 release gate set + the release evidence artifacts.
//!
//! Honest boundary: the §43 release gates (DOC-01..04, SCHEMA-01/02,
//! TEST-01, DB-01, MIG-01, SECURITY-01) are confirmed enforced by
//! `ukma-contract-check` (and the `port_parity` integration test for
//! DB-01), and the release evidence artifacts are derived by the
//! `release-evidence` tool (inventory / SBOM / digest / signature).
//! What this slice adds is the **pure policy** the plan row names:
//! the ten-gate release-gate registry, the four release-evidence
//! artifacts, and the release-gate predicate (all ten gates PASS +
//! all four evidence artifacts present). The acceptance "all gates
//! PASS; release evidence artifacts complete" is verified by the
//! actual gate run + the derived artifacts. Implemented as a pure,
//! deterministic policy module; nothing is copied from upstream.

/// The ten §43 release gates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReleaseGate {
    /// DOC-01: the operation catalog (the locked final value).
    Doc01,
    /// DOC-02: the closed error / scope / event sets.
    Doc02,
    /// DOC-03: the single registry (15 fields).
    Doc03,
    /// DOC-04: the orthogonal job phases.
    Doc04,
    /// SCHEMA-01: the request/response schemas.
    Schema01,
    /// SCHEMA-02: the event schemas.
    Schema02,
    /// TEST-01: the fixtures behave as declared.
    Test01,
    /// DB-01: the DB profile parity.
    Db01,
    /// MIG-01: the migration ledger.
    Mig01,
    /// SECURITY-01: the security gate.
    Security01,
}

impl ReleaseGate {
    /// The ten gates, in a stable order.
    pub const ALL: [Self; 10] = [
        Self::Doc01,
        Self::Doc02,
        Self::Doc03,
        Self::Doc04,
        Self::Schema01,
        Self::Schema02,
        Self::Test01,
        Self::Db01,
        Self::Mig01,
        Self::Security01,
    ];

    /// Wire token.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Doc01 => "doc-01",
            Self::Doc02 => "doc-02",
            Self::Doc03 => "doc-03",
            Self::Doc04 => "doc-04",
            Self::Schema01 => "schema-01",
            Self::Schema02 => "schema-02",
            Self::Test01 => "test-01",
            Self::Db01 => "db-01",
            Self::Mig01 => "mig-01",
            Self::Security01 => "security-01",
        }
    }

    /// Parse a wire token.
    pub fn from_token(token: &str) -> Option<Self> {
        Self::ALL.iter().find(|g| g.as_str() == token).copied()
    }
}

/// The number of release gates (10).
pub const RELEASE_GATE_COUNT: usize = 10;

/// The four release evidence artifacts (derived by `release-evidence`).
pub const RELEASE_EVIDENCE: [&str; 4] = [
    "third-party-inventory.json",
    "sbom.cyclonedx.json",
    "sbom.digest.json",
    "sbom.signature.json",
];

/// The release gate holds only when: all ten gates PASS **and** all
/// four evidence artifacts are present.
pub fn release_gate_holds(gates_passed: usize, evidence_present: usize) -> bool {
    gates_passed == RELEASE_GATE_COUNT && evidence_present == RELEASE_EVIDENCE.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ten_release_gates_round_trip_with_distinct_tokens() {
        for gate in ReleaseGate::ALL {
            assert_eq!(ReleaseGate::from_token(gate.as_str()), Some(gate));
        }
        assert_eq!(ReleaseGate::from_token("bogus"), None);
        assert_eq!(RELEASE_GATE_COUNT, 10);
        // Distinct tokens.
        let tokens: Vec<&str> = ReleaseGate::ALL.iter().map(|g| g.as_str()).collect();
        let unique: std::collections::HashSet<&str> = tokens.iter().copied().collect();
        assert_eq!(tokens.len(), unique.len());
    }

    #[test]
    fn the_four_evidence_artifacts_are_distinct() {
        assert_eq!(RELEASE_EVIDENCE.len(), 4);
        let unique: std::collections::HashSet<&str> = RELEASE_EVIDENCE.iter().copied().collect();
        assert_eq!(RELEASE_EVIDENCE.len(), unique.len());
    }

    #[test]
    fn the_release_gate_requires_all_ten_gates_and_all_four_artifacts() {
        // The passing arm (10 gates + 4 artifacts).
        assert!(release_gate_holds(10, 4));
        // Each failing arm.
        assert!(!release_gate_holds(9, 4));
        assert!(!release_gate_holds(10, 3));
        assert!(!release_gate_holds(10, 5));
    }
}
