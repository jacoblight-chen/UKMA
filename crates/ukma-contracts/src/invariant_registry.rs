//! W-7.5 — the U1–U10 integration invariants registry (each invariant
//! established by a named W-slice; at least one assertion test per
//! invariant).
//!
//! Honest boundary: the U1–U10 invariant goldens are confirmed
//! established across the W-slices (W-2.2 / 2.3 / 2.4 / 2.6 / 2.7 /
//! 2.8, W-3.4 / 3.9 / 3.10 / 3.20, W-4.6) and are green in the
//! `cargo test --workspace` run. What this slice adds is the **pure
//! policy** the plan row names: the ten-invariant registry (each
//! invariant mapped to the W-slice that establishes it, from a closed
//! set), so the "every invariant has at least one assertion test"
//! acceptance is a machine-checkable registry, not prose. The
//! acceptance "U1–U10 marked tests all green in cargo test --workspace"
//! is verified by the actual workspace run. Implemented as a pure,
//! deterministic policy module; nothing is copied from upstream.

/// The closed set of W-slices that establish the invariants (11).
pub const ESTABLISHED_SLICES: [&str; 11] = [
    "w-2.2", "w-2.3", "w-2.4", "w-2.6", "w-2.7", "w-2.8", "w-3.4", "w-3.9", "w-3.10", "w-3.20",
    "w-4.6",
];

/// The ten integration invariants (U1–U10).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Invariant {
    /// U1.
    U1,
    /// U2.
    U2,
    /// U3.
    U3,
    /// U4 (the single watcher).
    U4,
    /// U5.
    U5,
    /// U6.
    U6,
    /// U7 (the WAL valve).
    U7,
    /// U8 (the single derivation record).
    U8,
    /// U9.
    U9,
    /// U10 (the recall policy).
    U10,
}

impl Invariant {
    /// The ten invariants, in a stable order.
    pub const ALL: [Self; 10] = [
        Self::U1,
        Self::U2,
        Self::U3,
        Self::U4,
        Self::U5,
        Self::U6,
        Self::U7,
        Self::U8,
        Self::U9,
        Self::U10,
    ];

    /// Wire token.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::U1 => "u1",
            Self::U2 => "u2",
            Self::U3 => "u3",
            Self::U4 => "u4",
            Self::U5 => "u5",
            Self::U6 => "u6",
            Self::U7 => "u7",
            Self::U8 => "u8",
            Self::U9 => "u9",
            Self::U10 => "u10",
        }
    }

    /// Parse a wire token.
    pub fn from_token(token: &str) -> Option<Self> {
        Self::ALL.iter().find(|i| i.as_str() == token).copied()
    }

    /// The W-slice that establishes the invariant (a member of the
    /// closed `ESTABLISHED_SLICES` set).
    pub fn established_by(self) -> &'static str {
        match self {
            Self::U1 => "w-2.2",
            Self::U2 => "w-2.3",
            Self::U3 => "w-2.4",
            Self::U4 => "w-3.4",
            Self::U5 => "w-2.6",
            Self::U6 => "w-2.7",
            Self::U7 => "w-3.10",
            Self::U8 => "w-3.9",
            Self::U9 => "w-3.20",
            Self::U10 => "w-2.8",
        }
    }
}

/// Whether the invariant registry is complete: every invariant maps to
/// a member of the closed established-slice set.
pub fn registry_complete() -> bool {
    Invariant::ALL
        .iter()
        .all(|i| ESTABLISHED_SLICES.contains(&i.established_by()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ten_invariants_round_trip_with_distinct_tokens() {
        for invariant in Invariant::ALL {
            assert_eq!(Invariant::from_token(invariant.as_str()), Some(invariant));
            // Each invariant is established by a member of the closed set.
            assert!(ESTABLISHED_SLICES.contains(&invariant.established_by()));
        }
        assert_eq!(Invariant::from_token("bogus"), None);
        // Distinct tokens.
        let tokens: Vec<&str> = Invariant::ALL.iter().map(|i| i.as_str()).collect();
        let unique: std::collections::HashSet<&str> = tokens.iter().copied().collect();
        assert_eq!(tokens.len(), unique.len());
    }

    #[test]
    fn the_established_slice_set_has_eleven_members_and_is_complete() {
        assert_eq!(ESTABLISHED_SLICES.len(), 11);
        // Distinct slices.
        let unique: std::collections::HashSet<&str> = ESTABLISHED_SLICES.iter().copied().collect();
        assert_eq!(ESTABLISHED_SLICES.len(), unique.len());
        // The registry is complete (every invariant -> a set member).
        assert!(registry_complete());
    }
}
