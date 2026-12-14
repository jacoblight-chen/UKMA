//! W-7.2 — tau2-bench acceptance (Retail / Airline).
//!
//! Honest boundary: a full tau2-bench run requires a **live LLM
//! provider and the published tau2 dataset** (external,
//! non-deterministic). What this slice adds is the **pure policy**
//! the plan row names: the two-suite *recorded* baseline
//! (Retail / Airline), the isolated-slot port mapping (slot N ->
//! 1933+N / 18790+N / 1944+N), the default harness parameters
//! (commit-concurrency 200 / epochs 2 / trials 8 / train-trials 1),
//! and the `exact_identity` recall policy (W-2.8). Implemented as a
//! pure, deterministic policy module; nothing is copied from
//! upstream.

/// One tau2 suite's recorded baseline (percent, before -> after).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tau2Suite {
    /// The suite name.
    pub name: &'static str,
    /// The baseline before UKMA (percent).
    pub from_pct: f64,
    /// The result after UKMA (percent).
    pub to_pct: f64,
}

impl Tau2Suite {
    /// The improvement gap (to − from, percent points).
    pub fn gap_pct(self) -> f64 {
        self.to_pct - self.from_pct
    }
}

/// The two-suite recorded baseline.
pub fn recorded_suites() -> [Tau2Suite; 2] {
    [
        Tau2Suite {
            name: "retail",
            from_pct: 70.94,
            to_pct: 77.81,
        },
        Tau2Suite {
            name: "airline",
            from_pct: 54.38,
            to_pct: 66.25,
        },
    ]
}

/// The three port bases for an isolated slot (one per profile).
pub const SLOT_PORT_BASES: [u32; 3] = [1_933, 18_790, 1_944];

/// The isolated-slot port for the given slot number and profile index
/// (0 / 1 / 2): `base + slot`.
pub fn slot_port(slot: u32, profile: usize) -> u32 {
    SLOT_PORT_BASES[profile] + slot
}

/// The default harness parameters.
pub const DEFAULT_COMMIT_CONCURRENCY: u32 = 200;
pub const DEFAULT_EPOCHS: u32 = 2;
pub const DEFAULT_TRIALS: u32 = 8;
pub const DEFAULT_TRAIN_TRIALS: u32 = 1;

/// The recall policy (W-2.8): `exact_identity`.
pub const RECALL_POLICY: &str = "exact_identity";

/// Honest boundary: a full run requires these (external, non-deterministic).
pub const RUN_REQUIRES: &[&str] = &["llm-provider", "tau2-dataset"];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_two_suite_gaps_are_to_minus_from() {
        let suites = recorded_suites();
        assert_eq!(suites.len(), 2);
        // Retail: 77.81 - 70.94 = 6.87.
        assert!((suites[0].gap_pct() - 6.87).abs() < 1e-9);
        // Airline: 66.25 - 54.38 = 11.87.
        assert!((suites[1].gap_pct() - 11.87).abs() < 1e-9);
        // Distinct suite names.
        assert_ne!(suites[0].name, suites[1].name);
    }

    #[test]
    fn the_isolated_slot_ports_are_base_plus_slot() {
        // Three distinct bases.
        assert_eq!(SLOT_PORT_BASES, [1_933, 18_790, 1_944]);
        // Slot 0 maps to the base; slot 5 maps to base + 5.
        assert_eq!(slot_port(0, 0), 1_933);
        assert_eq!(slot_port(5, 0), 1_938);
        assert_eq!(slot_port(5, 1), 18_795);
        assert_eq!(slot_port(5, 2), 1_949);
    }

    #[test]
    fn the_default_parameters_are_as_recorded() {
        assert_eq!(DEFAULT_COMMIT_CONCURRENCY, 200);
        assert_eq!(DEFAULT_EPOCHS, 2);
        assert_eq!(DEFAULT_TRIALS, 8);
        assert_eq!(DEFAULT_TRAIN_TRIALS, 1);
        // The default flag set, reconstructed from the constants.
        let flags = [
            format!("--commit-concurrency {}", DEFAULT_COMMIT_CONCURRENCY),
            format!("--epochs {}", DEFAULT_EPOCHS),
            format!("--trials {}", DEFAULT_TRIALS),
            format!("--train-trials {}", DEFAULT_TRAIN_TRIALS),
        ];
        assert_eq!(flags[0], "--commit-concurrency 200");
        assert_eq!(flags[1], "--epochs 2");
        assert_eq!(flags[2], "--trials 8");
        assert_eq!(flags[3], "--train-trials 1");
    }

    #[test]
    fn the_recall_policy_is_exact_identity_and_a_run_needs_an_llm() {
        assert_eq!(RECALL_POLICY, "exact_identity");
        assert!(RUN_REQUIRES.contains(&"llm-provider"));
        assert!(RUN_REQUIRES.contains(&"tau2-dataset"));
    }
}
