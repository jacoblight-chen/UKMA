//! Memory-pressure degradation decision (plan W-3.18; ADR-INT-006 / §3.9).
//!
//! The `~1.5 GB` RAM gate for loading the embedding model already exists in
//! the crate root (`RAM_GATE_BYTES`, `skip_memory_check`, `effective_mode`,
//! `MemoryProbe`). What this module adds is the **four-state decision** the
//! plan row names, plus the **low-memory batch rule** for the embed loop:
//!
//! - `available >= EMBED_LOW_MEM_BYTES` (1536 MiB) — **normal**: load the
//!   model, full batch.
//! - `available == 0` — **`ProceedDetectionFailed`**: the probe reported zero
//!   free bytes, which cannot be trusted; this takes precedence over the
//!   `CODEGRAPH_SKIP_MEMORY_CHECK` bypass (a probe that cannot measure the
//!   host is a detection failure even in a deployment that asked to skip the
//!   check).
//! - `0 < available < MODEL_MIN_FREE_BYTES` (1.5 GB) — **graph-only**:
//!   degrade, no embeddings.
//! - `CODEGRAPH_SKIP_MEMORY_CHECK` set (`skip = true`, `available > 0`) —
//!   **bypass**: load the model regardless of available memory (the embed
//!   batch is still sized by available memory).
//! - `EMBED_LOW_MEM_MB = 1536` (MiB): with the model loaded and
//!   `available < 1536 MiB`, the embed loop runs with a **halved batch**
//!   (never below 1).
//!
//! The decision is a pure function of `(available_bytes, skip)` so it is
//! deterministic in tests; `skip` is the caller's reading of
//! `CODEGRAPH_SKIP_MEMORY_CHECK` (see `skip_memory_check` in the crate
//! root). Nothing here changes the two-state `BackendMode` wire type.

/// The plan name for the `~1.5 GB` RAM gate (a parity alias of
/// `RAM_GATE_BYTES` in the crate root; both are `1.5 * 10^9` bytes).
pub const MODEL_MIN_FREE_BYTES: u64 = 1_500_000_000;

/// The low-memory threshold for the embed loop, in MiB (the plan names it
/// `EMBED_LOW_MEM_MB`; `1536 MiB`).
pub const EMBED_LOW_MEM_MB: u64 = 1536;

/// The low-memory threshold, in bytes (`1536 * 1024 * 1024`).
pub const EMBED_LOW_MEM_BYTES: u64 = EMBED_LOW_MEM_MB * 1024 * 1024;

/// The four-state memory gate decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateDecision {
    /// Load the embedding model; `halve_batch` is the embed-loop sizing.
    WithModel {
        /// `true` when `available < EMBED_LOW_MEM_BYTES` (1536 MiB): the
        /// embed loop runs with a halved batch.
        halve_batch: bool,
    },
    /// Degrade to graph-only (no embeddings).
    GraphOnly,
    /// The probe reported zero available bytes — detection failed; this takes
    /// precedence over the skip-env bypass.
    ProceedDetectionFailed,
}

/// Decide the gate from `(available bytes, whether the skip env var is set)`.
///
/// Precedence: a zero-byte probe is a detection failure (even with the
/// bypass); then the bypass / gate decides load vs degrade; the batch flag
/// is always sized by available memory.
pub fn gate_decision(available_bytes: u64, skip: bool) -> GateDecision {
    if available_bytes == 0 {
        return GateDecision::ProceedDetectionFailed;
    }
    if skip || available_bytes >= MODEL_MIN_FREE_BYTES {
        GateDecision::WithModel {
            halve_batch: available_bytes < EMBED_LOW_MEM_BYTES,
        }
    } else {
        GateDecision::GraphOnly
    }
}

/// Whether the embed loop halves its batch for this decision.
pub fn halve_embed_batch(decision: GateDecision) -> bool {
    matches!(decision, GateDecision::WithModel { halve_batch: true })
}

/// The embed-loop batch size for a base batch, given the decision.
///
/// A halved batch is `base / 2`, clamped to at least `1`.
pub fn embed_batch_size(base: usize, decision: GateDecision) -> usize {
    if halve_embed_batch(decision) {
        (base / 2).max(1)
    } else {
        base
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{model_gate_passes, RAM_GATE_BYTES};

    fn with_model(halve: bool) -> GateDecision {
        GateDecision::WithModel { halve_batch: halve }
    }

    #[test]
    fn the_gate_thresholds_are_the_plan_values() {
        assert_eq!(MODEL_MIN_FREE_BYTES, 1_500_000_000);
        assert_eq!(EMBED_LOW_MEM_MB, 1536);
        assert_eq!(EMBED_LOW_MEM_BYTES, 1_610_612_736);
        // The plan-named const is a parity alias of the existing gate.
        assert_eq!(MODEL_MIN_FREE_BYTES, RAM_GATE_BYTES);
    }

    #[test]
    fn normal_memory_loads_the_model_with_a_full_batch() {
        assert_eq!(gate_decision(EMBED_LOW_MEM_BYTES, false), with_model(false));
        assert_eq!(
            gate_decision(EMBED_LOW_MEM_BYTES * 4, false),
            with_model(false)
        );
    }

    #[test]
    fn a_zero_byte_probe_is_a_detection_failure_even_with_the_bypass() {
        assert_eq!(
            gate_decision(0, false),
            GateDecision::ProceedDetectionFailed
        );
        assert_eq!(gate_decision(0, true), GateDecision::ProceedDetectionFailed);
    }

    #[test]
    fn insufficient_memory_degrades_to_graph_only() {
        assert_eq!(gate_decision(1, false), GateDecision::GraphOnly);
        assert_eq!(
            gate_decision(MODEL_MIN_FREE_BYTES - 1, false),
            GateDecision::GraphOnly
        );
    }

    #[test]
    fn the_skip_env_var_bypasses_the_gate() {
        // Bypass loads the model even far under the gate (batch halved).
        assert_eq!(gate_decision(1, true), with_model(true));
        // Bypass at or above the low-mem threshold: full batch.
        assert_eq!(gate_decision(EMBED_LOW_MEM_BYTES, true), with_model(false));
    }

    #[test]
    fn below_the_low_mem_threshold_the_batch_is_halved() {
        // At the gate (1.5 GB) the model loads but the batch is halved
        // (1.5 GB < 1536 MiB).
        assert_eq!(gate_decision(MODEL_MIN_FREE_BYTES, false), with_model(true));
        assert_eq!(
            gate_decision(MODEL_MIN_FREE_BYTES + 1, false),
            with_model(true)
        );
        // Just below the 1536 MiB threshold: halved.
        assert_eq!(
            gate_decision(EMBED_LOW_MEM_BYTES - 1, false),
            with_model(true)
        );
    }

    #[test]
    fn the_embed_batch_size_is_halved_and_never_below_one() {
        assert_eq!(embed_batch_size(64, with_model(true)), 32);
        assert_eq!(embed_batch_size(63, with_model(true)), 31);
        assert_eq!(embed_batch_size(1, with_model(true)), 1);
        assert_eq!(embed_batch_size(2, with_model(true)), 1);
        assert_eq!(embed_batch_size(64, with_model(false)), 64);
        assert_eq!(embed_batch_size(64, GateDecision::GraphOnly), 64);
        assert_eq!(
            embed_batch_size(64, GateDecision::ProceedDetectionFailed),
            64
        );
        assert!(halve_embed_batch(with_model(true)));
        assert!(!halve_embed_batch(with_model(false)));
    }

    #[test]
    fn the_new_decision_agrees_with_the_existing_two_state_gate() {
        // Where the existing gate says "load", the new decision says
        // `WithModel` (batch flag aside); where it says "degrade", the new
        // decision says `GraphOnly` — except a zero-byte probe, which the
        // new decision distinguishes as a detection failure.
        for available in [
            1u64,
            MODEL_MIN_FREE_BYTES - 1,
            MODEL_MIN_FREE_BYTES,
            MODEL_MIN_FREE_BYTES + 1,
            EMBED_LOW_MEM_BYTES,
            EMBED_LOW_MEM_BYTES * 8,
        ] {
            if model_gate_passes(available) {
                assert!(matches!(
                    gate_decision(available, false),
                    GateDecision::WithModel { .. }
                ));
            } else {
                assert_eq!(gate_decision(available, false), GateDecision::GraphOnly);
            }
        }
    }
}
