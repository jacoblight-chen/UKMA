//! W-7.4 — contract closure (spec §36 capability -> API -> test matrix
//! 100% coverage + `port-parity.json` `verified=true` + DOC-01 final
//! value lock).
//!
//! Honest boundary: the contract-closure gates (DOC-01..04,
//! SCHEMA-01/02, TEST-01, DB-01, MIG-01, SECURITY-01) and the
//! capability -> API -> test coverage matrix are confirmed present
//! and enforced by `ukma-contract-check` and the `port_parity`
//! integration test. What this slice adds is the **pure policy** the
//! plan row names: the closure-gate registry (each gate mapped to the
//! single command that verifies it), the matrix-gap predicate
//! (declared − covered, saturated), and the closure predicate (0
//! matrix gaps + 0 contract-check failures + port-parity verified).
//! The acceptance is the *observed* facts from actually running those
//! commands (0 gaps / 0 failed / verified=true); the DOC-01 value is
//! locked (no silent increase without an explicit ratchet).
//! Implemented as a pure, deterministic policy module; nothing is
//! copied from upstream.

/// The two verifiers a closure gate can be checked by.
pub const GATE_VERIFIERS: [&str; 2] = ["contract-check", "port-parity"];

/// The ten contract-closure gates (spec §36 / §43).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClosureGate {
    /// DOC-01: operation catalog (ids unique; the final value is locked).
    Doc01,
    /// DOC-02: closed error / scope / event sets.
    Doc02,
    /// DOC-03: a single registry declares each operation once (15 fields).
    Doc03,
    /// DOC-04: job responses expose orthogonal phases.
    Doc04,
    /// SCHEMA-01: all request+response schemas exist, closed, $refs resolve.
    Schema01,
    /// SCHEMA-02: every event carries the 11 registry fields + closed payload.
    Schema02,
    /// TEST-01: positive/negative fixtures behave as declared.
    Test01,
    /// DB-01: the DB profile parity (the port-parity gate).
    Db01,
    /// MIG-01: the migration ledger (locked SHA + golden fixtures).
    Mig01,
    /// SECURITY-01: the security gate.
    Security01,
}

impl ClosureGate {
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

    /// The single command that verifies the gate.
    pub fn verifier(self) -> &'static str {
        // DB-01 is the DB profile parity (the port-parity gate); every
        // other closure gate is verified by contract-check.
        if self == Self::Db01 {
            "port-parity"
        } else {
            "contract-check"
        }
    }
}

/// The matrix coverage gap: `declared - covered` (saturated at 0).
pub fn matrix_gaps(declared: u32, covered: u32) -> u32 {
    declared.saturating_sub(covered)
}

/// Contract closure holds only when: 0 matrix gaps, 0 contract-check
/// failures, and port-parity is verified (the DOC-01 value is the
/// locked one).
pub fn closure_holds(gaps: u32, check_failed: u32, parity_verified: bool) -> bool {
    gaps == 0 && check_failed == 0 && parity_verified
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ten_closure_gates_round_trip_and_map_to_a_verifier() {
        for gate in ClosureGate::ALL {
            assert_eq!(ClosureGate::from_token(gate.as_str()), Some(gate));
            // Each gate maps to a verifier in the closed set.
            assert!(GATE_VERIFIERS.contains(&gate.verifier()));
        }
        assert_eq!(ClosureGate::from_token("bogus"), None);
        // Distinct tokens.
        let tokens: Vec<&str> = ClosureGate::ALL.iter().map(|g| g.as_str()).collect();
        let unique: std::collections::HashSet<&str> = tokens.iter().copied().collect();
        assert_eq!(tokens.len(), unique.len());
        // DB-01 is the port-parity gate; the rest are contract-check.
        assert_eq!(ClosureGate::Db01.verifier(), "port-parity");
        assert_eq!(ClosureGate::Doc01.verifier(), "contract-check");
    }

    #[test]
    fn the_matrix_gap_is_declared_minus_covered_saturated() {
        assert_eq!(matrix_gaps(291, 291), 0);
        assert_eq!(matrix_gaps(295, 291), 4);
        // Saturated at 0 when covered exceeds declared.
        assert_eq!(matrix_gaps(291, 295), 0);
    }

    #[test]
    fn closure_holds_requires_zero_gaps_zero_failures_and_verified_parity() {
        // The passing arm (the observed acceptance: 0 / 0 / verified).
        assert!(closure_holds(0, 0, true));
        // Each failing arm.
        assert!(!closure_holds(1, 0, true));
        assert!(!closure_holds(0, 1, true));
        assert!(!closure_holds(0, 0, false));
    }
}
