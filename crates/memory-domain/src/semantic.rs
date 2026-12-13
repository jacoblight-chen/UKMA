//! The SemanticProcessor (W-2.5) — the deterministic core of the L0 (`.abstract.md`)
//! / L1 (`.overview.md`) sidecar generation.
//!
//! This is a clean-room port: there is no LLM here. The sample, the freshness
//! decision and the constants are **deterministic** and golden-pinned, so a
//! generation is reproducible for a fixed (namespace, constants) input. The
//! `namespace.abstract_generate` job carries the result of this core;
//! `namespace.abstract_status` reports the job's state.

/// The SemanticProcessor constants (Appendix A.3). The golden test
/// (`semantic_constants_golden`) pins every value; the bootstrap budget is
/// shared with `namespace.bootstrap_inject` (W-2.15).
pub mod consts {
    /// The L0 abstract-line budget (tokens).
    pub const ABSTRACT_BUDGET: u32 = 30_000;
    /// The L1 overview budget (tokens).
    pub const OVERVIEW_BUDGET: u32 = 12_000;
    /// The body (L2) budget (tokens).
    pub const BODY_BUDGET: u32 = 60_000;
    /// The maximum number of items a generation considers.
    pub const MAX_ITEMS: u32 = 50;
    /// The deterministic sample limit.
    pub const SAMPLE_LIMIT: usize = 32;
    /// The freshness threshold (`pending / total ≥ this → RefreshNow`).
    pub const FRESHNESS_THRESHOLD: f64 = 0.10;
    /// The maximum segments a namespace ref may carry.
    pub const MAX_SEGMENTS: usize = 256;
    /// The bootstrap budget (tokens; shared with W-2.15).
    pub const BOOTSTRAP_BUDGET: u32 = 4_000;
}

/// A freshness decision (W-2.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FreshnessAction {
    /// Regenerate now: the namespace is small (`total ≤ SAMPLE_LIMIT`), the
    /// refresh is forced, or the pending ratio is high.
    RefreshNow,
    /// Mark the refresh pending (lower priority).
    MarkPending,
}

/// The freshness decision (W-2.5, deterministic).
///
/// `total ≤ SAMPLE_LIMIT`, or a forced refresh, → [`FreshnessAction::RefreshNow`].
/// Otherwise a pending ratio of `≥ FRESHNESS_THRESHOLD` →
/// [`FreshnessAction::RefreshNow`]. Otherwise [`FreshnessAction::MarkPending`].
/// (A `pending > total` input is clamped: the ratio is capped at 1.0.)
pub fn decide_freshness(total: usize, pending: usize, force: bool) -> FreshnessAction {
    use consts::{FRESHNESS_THRESHOLD, SAMPLE_LIMIT};
    if total <= SAMPLE_LIMIT || force {
        return FreshnessAction::RefreshNow;
    }
    let ratio = (pending as f64 / total as f64).min(1.0);
    if ratio >= FRESHNESS_THRESHOLD {
        return FreshnessAction::RefreshNow;
    }
    FreshnessAction::MarkPending
}

/// `deterministic_sample` (W-2.5): a stride sample of `n` items down to `limit`.
///
/// The `i`-th index is `(i · (n − 1)) / (limit − 1)` (integer stride), so the
/// first and last items are always included and the sample is stable for a fixed
/// `(n, limit)`. When `limit ≥ n` every item is sampled; when `limit ≤ 1` the
/// single first item is returned.
pub fn deterministic_sample(n: usize, limit: usize) -> Vec<usize> {
    if n == 0 {
        return Vec::new();
    }
    let effective = limit.min(n);
    if effective <= 1 {
        return vec![0];
    }
    (0..effective)
        .map(|i| (i * (n - 1)) / (effective - 1))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semantic_constants_golden() {
        use consts::*;
        assert_eq!(ABSTRACT_BUDGET, 30_000);
        assert_eq!(OVERVIEW_BUDGET, 12_000);
        assert_eq!(BODY_BUDGET, 60_000);
        assert_eq!(MAX_ITEMS, 50);
        assert_eq!(SAMPLE_LIMIT, 32);
        assert_eq!(FRESHNESS_THRESHOLD, 0.10);
        assert_eq!(MAX_SEGMENTS, 256);
        assert_eq!(BOOTSTRAP_BUDGET, 4_000);
    }

    #[test]
    fn deterministic_sample_stride_golden() {
        // limit < n: the plan's stride `[(i*(n-1))//(limit-1)]`; first + last included.
        let stride = deterministic_sample(100, 32);
        assert_eq!(
            stride,
            vec![
                0, 3, 6, 9, 12, 15, 19, 22, 25, 28, 31, 35, 38, 41, 44, 47, 51, 54, 57, 60, 63, 67,
                70, 73, 76, 79, 83, 86, 89, 92, 95, 99,
            ]
        );
        // Stability: the same (n, limit) always yields the same sample; the
        // first and last items are always anchored.
        assert_eq!(stride, deterministic_sample(100, 32));
        assert_eq!(stride.first(), Some(&0));
        assert_eq!(stride.last(), Some(&99));
        assert!(stride.windows(2).all(|w| w[0] <= w[1]), "monotonic stride");
        // limit ≥ n: every item.
        assert_eq!(deterministic_sample(10, 32), (0..10).collect::<Vec<_>>());
        // limit ≤ 1: the single first item.
        assert_eq!(deterministic_sample(10, 1), vec![0]);
        assert_eq!(deterministic_sample(10, 0), vec![0]);
        // n == 0: nothing.
        assert_eq!(deterministic_sample(0, 32), Vec::<usize>::new());
        // n == 1: the single item.
        assert_eq!(deterministic_sample(1, 32), vec![0]);
    }

    #[test]
    fn freshness_decision_table() {
        use FreshnessAction::*;
        // total ≤ SAMPLE_LIMIT (32) → RefreshNow (regardless of pending/force).
        assert_eq!(decide_freshness(0, 0, false), RefreshNow);
        assert_eq!(decide_freshness(32, 0, false), RefreshNow);
        assert_eq!(decide_freshness(32, 5, false), RefreshNow);
        // forced → RefreshNow even when large.
        assert_eq!(decide_freshness(1000, 0, true), RefreshNow);
        // large, not forced: pending ratio ≥ 0.10 → RefreshNow.
        assert_eq!(decide_freshness(100, 10, false), RefreshNow); // 0.10 exactly
        assert_eq!(decide_freshness(100, 11, false), RefreshNow); // 0.11
                                                                  // large, not forced: pending ratio < 0.10 → MarkPending.
        assert_eq!(decide_freshness(100, 9, false), MarkPending); // 0.09
        assert_eq!(decide_freshness(100, 0, false), MarkPending);
        // pending > total is clamped to 1.0 (still ≥ threshold → RefreshNow).
        assert_eq!(decide_freshness(100, 500, false), RefreshNow);
    }
}
