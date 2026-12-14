//! W-3.11: worker recycling + per-file parse budget.
//!
//! The parse "worker" is the long-lived parse execution context. Its backing
//! runtime (a WASM linear-memory heap, or a long-lived tree-sitter arena) only
//! grows — freed memory is not returned to the OS — so a worker that parses
//! unbounded files leaks. The `ParseBudget` bounds that: every
//! [`ParseBudgetConfig::recycle_every`] files the worker is recycled (rebuilt),
//! and every file is held to a per-file parse timeout and a per-file parse cost
//! budget. A file that trips either budget falls back transparently for *that
//! file only* (the batch continues; it is not a whole-batch failure).
//!
//! Deterministic: the policy is a pure state machine. The caller supplies the
//! per-file `elapsed_ms` and `cost` (a virtual clock, the same pattern as
//! `RepoWatcher::tick(at_ms)`), so the golden is fully deterministic without a
//! wall clock. In production the service feeds the measured `Instant` elapsed
//! time and a symbol-count cost proxy.
//!
//! Honest boundary: the concrete worker runtime lands at P8 (the service today
//! is the single-process reference implementation). The `ParseBudget` state
//! machine and the worker-generation counter are the deterministic, testable
//! core of the recycling cycle; no checkpoint / parse-budget op is registered in
//! the frozen 291-op registry (SCHEMA_CLOSED), so this is a service-layer
//! policy, not an operation.

use serde::{Deserialize, Serialize};

/// The documented production default: recycle the worker every 250 files.
pub const DEFAULT_RECYCLE_EVERY: u64 = 250;
/// The documented production default per-file parse timeout (milliseconds).
pub const DEFAULT_PER_FILE_TIMEOUT_MS: u64 = 10_000;
/// The documented production default per-file parse cost budget (symbols).
pub const DEFAULT_PER_FILE_BUDGET_COST: u64 = 100_000;

/// The parse budget configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParseBudgetConfig {
    /// Recycle the worker every `recycle_every` files (WASM linear memory only
    /// grows, so the worker must be recycled to bound memory).
    pub recycle_every: u64,
    /// Per-file parse timeout (milliseconds). A file whose parse elapsed time
    /// reaches this is a transparent per-file fallback (not a batch failure).
    pub per_file_timeout_ms: u64,
    /// Per-file parse cost budget. A file whose parse cost exceeds this is a
    /// transparent per-file fallback.
    pub per_file_budget_cost: u64,
}

impl Default for ParseBudgetConfig {
    fn default() -> Self {
        Self {
            recycle_every: DEFAULT_RECYCLE_EVERY,
            per_file_timeout_ms: DEFAULT_PER_FILE_TIMEOUT_MS,
            per_file_budget_cost: DEFAULT_PER_FILE_BUDGET_COST,
        }
    }
}

/// The per-file classification produced by the budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParseBudgetState {
    /// The file parsed within the budget.
    WithinBudget,
    /// The file's parse elapsed time reached the per-file timeout.
    TimeoutFallback,
    /// The file's parse cost exceeded the per-file budget.
    BudgetFallback,
}

/// The budget's decision for one file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParseBudgetDecision {
    /// The per-file classification.
    pub state: ParseBudgetState,
    /// Whether this file falls back transparently (the batch continues).
    pub fallback: bool,
    /// Whether a cooperative yield should happen now (a yield point between
    /// files: after a fallback, or when a recycle just became due).
    pub yield_now: bool,
}

/// The parse budget: a pure, deterministic worker-lifecycle state machine.
#[derive(Debug, Clone)]
pub struct ParseBudget {
    config: ParseBudgetConfig,
    /// Files parsed since the last recycle.
    files_since_recycle: u64,
    /// Sticky: set when `files_since_recycle` reaches `recycle_every`; cleared
    /// by `record_recycle`.
    recycle_due: bool,
    /// The worker generation: increments on every recycle (the observable
    /// recycling cycle).
    worker_generation: u64,
}

impl ParseBudget {
    /// Construct a budget with the given configuration.
    pub fn new(config: ParseBudgetConfig) -> Self {
        Self {
            config,
            files_since_recycle: 0,
            recycle_due: false,
            worker_generation: 0,
        }
    }

    /// Construct a budget with the documented production defaults.
    pub fn with_defaults() -> Self {
        Self::new(ParseBudgetConfig::default())
    }

    /// The configuration.
    pub fn config(&self) -> &ParseBudgetConfig {
        &self.config
    }

    /// Files parsed since the last recycle.
    pub fn files_since_recycle(&self) -> u64 {
        self.files_since_recycle
    }

    /// The worker generation (number of recycles performed).
    pub fn worker_generation(&self) -> u64 {
        self.worker_generation
    }

    /// Whether a worker recycle is due (the worker must be recycled before the
    /// next file is parsed).
    pub fn should_recycle(&self) -> bool {
        self.recycle_due
    }

    /// Observe a completed (or timed-out / over-budget) parse: given the file's
    /// `elapsed_ms` and `cost`, classify it and advance the recycle cycle.
    /// Deterministic: the caller supplies the values (virtual clock).
    pub fn observe_parse(&mut self, elapsed_ms: u64, cost: u64) -> ParseBudgetDecision {
        let state = if elapsed_ms >= self.config.per_file_timeout_ms {
            ParseBudgetState::TimeoutFallback
        } else if cost > self.config.per_file_budget_cost {
            ParseBudgetState::BudgetFallback
        } else {
            ParseBudgetState::WithinBudget
        };
        self.files_since_recycle += 1;
        if self.files_since_recycle >= self.config.recycle_every {
            self.recycle_due = true;
        }
        let recycle_just_became_due = self.files_since_recycle == self.config.recycle_every;
        let fallback = state != ParseBudgetState::WithinBudget;
        ParseBudgetDecision {
            state,
            fallback,
            yield_now: fallback || recycle_just_became_due,
        }
    }

    /// Record that the worker was actually recycled: consume the pending recycle,
    /// reset the cycle, and advance the worker generation. Idempotent: only
    /// acts when a recycle is due.
    pub fn record_recycle(&mut self) {
        if self.recycle_due {
            self.recycle_due = false;
            self.files_since_recycle = 0;
            self.worker_generation += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A config with small, documented thresholds for the golden.
    fn cfg(recycle_every: u64) -> ParseBudgetConfig {
        ParseBudgetConfig {
            recycle_every,
            per_file_timeout_ms: 10,
            per_file_budget_cost: 5,
        }
    }

    #[test]
    fn the_documented_defaults_are_250_files_10s_100k_symbols() {
        let config = ParseBudgetConfig::default();
        assert_eq!(config.recycle_every, DEFAULT_RECYCLE_EVERY);
        assert_eq!(config.per_file_timeout_ms, DEFAULT_PER_FILE_TIMEOUT_MS);
        assert_eq!(config.per_file_budget_cost, DEFAULT_PER_FILE_BUDGET_COST);
        let budget = ParseBudget::with_defaults();
        assert_eq!(budget.files_since_recycle(), 0);
        assert_eq!(budget.worker_generation(), 0);
        assert!(!budget.should_recycle());
    }

    #[test]
    fn the_recycle_cycle_is_every_250_files() {
        let mut budget = ParseBudget::new(cfg(4)); // small recycle_every for the golden
                                                   // Parse 4 files within budget: after the 4th, a recycle is due.
        for _ in 0..4 {
            let decision = budget.observe_parse(0, 0);
            assert!(!decision.fallback);
        }
        assert_eq!(budget.files_since_recycle(), 4);
        assert!(
            budget.should_recycle(),
            "a recycle is due after recycle_every files"
        );
        // Recycle the worker: the cycle resets and the generation advances.
        budget.record_recycle();
        assert_eq!(budget.files_since_recycle(), 0);
        assert_eq!(budget.worker_generation(), 1);
        assert!(!budget.should_recycle());
        // A second cycle: 4 more files, a second recycle.
        for _ in 0..4 {
            budget.observe_parse(0, 0);
        }
        assert!(budget.should_recycle());
        budget.record_recycle();
        assert_eq!(budget.worker_generation(), 2);
        // record_recycle is idempotent: no recycle due → no double increment.
        budget.record_recycle();
        assert_eq!(budget.worker_generation(), 2);
    }

    #[test]
    fn a_timeout_is_a_per_file_fallback_not_a_batch_failure() {
        let mut budget = ParseBudget::new(cfg(4));
        // A file whose parse elapsed time reaches the timeout.
        let decision = budget.observe_parse(10, 0); // 10 >= 10
        assert_eq!(decision.state, ParseBudgetState::TimeoutFallback);
        assert!(decision.fallback);
        assert!(decision.yield_now);
        // The batch continues: the next file is still classified.
        let next = budget.observe_parse(0, 0);
        assert_eq!(next.state, ParseBudgetState::WithinBudget);
        assert!(!next.fallback);
        assert_eq!(budget.files_since_recycle(), 2);
    }

    #[test]
    fn an_over_budget_file_is_a_per_file_fallback() {
        let mut budget = ParseBudget::new(cfg(4));
        // A file whose parse cost exceeds the budget (cost 6 > 5).
        let decision = budget.observe_parse(0, 6);
        assert_eq!(decision.state, ParseBudgetState::BudgetFallback);
        assert!(decision.fallback);
    }

    #[test]
    fn a_within_budget_file_is_not_a_fallback() {
        let mut budget = ParseBudget::new(cfg(4));
        let decision = budget.observe_parse(9, 5); // 9 < 10, 5 <= 5
        assert_eq!(decision.state, ParseBudgetState::WithinBudget);
        assert!(!decision.fallback);
        assert!(!decision.yield_now);
    }

    #[test]
    fn a_yield_point_is_raised_on_fallback_and_on_recycle_due() {
        let mut budget = ParseBudget::new(cfg(3));
        // File 1 within budget: no yield.
        assert!(!budget.observe_parse(0, 0).yield_now);
        // File 2 within budget: no yield.
        assert!(!budget.observe_parse(0, 0).yield_now);
        // File 3 within budget, but the recycle just became due: yield.
        let decision = budget.observe_parse(0, 0);
        assert!(
            decision.yield_now,
            "a yield point is raised when a recycle is due"
        );
        assert!(budget.should_recycle());
    }
}
