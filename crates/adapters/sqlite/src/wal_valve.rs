//! W-3.10 (U7): the WAL valve — storage-adapter-layer checkpoint hardening.
//!
//! The WAL file grows as committed-but-uncheckpointed writes accumulate. Left
//! unmanaged, a single long checkpoint can take many minutes (the 19+ minute
//! baseline); the valve keeps the WAL bounded so a checkpoint stays in the
//! tens-of-seconds range (the 45-second target).
//!
//! Three-state backpressure + fail-closed:
//!
//!   Nominal           wal < soft            writes flow, no forced checkpoint
//!   SoftThrottle      soft <= wal < hard    writes flow (soft rate-limit: a
//!                                           checkpoint is scheduled, not blocking)
//!   HardBackpressure  wal >= hard           writes blocked (backpressure) until
//!                                           a checkpoint drains the WAL below soft
//!   FailClosed        a forced checkpoint at hard could not drain (or a
//!                                           checkpoint errored): the write path
//!                                           is aborted — fail closed, never
//!                                           silently drop data.
//!
//! At-rest trim: after a checkpoint drains the WAL, if the at-rest (main) file
//! exceeds the target, a VACUUM trim is scheduled.
//!
//! Honest boundary: no checkpoint / WAL op is registered in the frozen 291-op
//! registry (SCHEMA_CLOSED), so the valve lives at the storage-adapter layer
//! and is not implemented as an operation. It is a policy + state machine that
//! the host drives through [`crate::SqliteStore::wal_valve_tick`]: the tick
//! observes the sizes, runs the checkpoint the valve schedules and reports
//! whether writes may continue. The write path itself does not consult the
//! valve, so a host that never ticks gets no backpressure — a documented
//! contract, not a silent claim of automatic enforcement.

/// The documented production thresholds (the golden 256MB / 2× / 64MB).
pub const DEFAULT_SOFT_THRESHOLD_BYTES: u64 = 256 * 1024 * 1024;
pub const DEFAULT_HARD_MULTIPLIER: u64 = 2;
pub const DEFAULT_AT_REST_TARGET_BYTES: u64 = 64 * 1024 * 1024;

/// The valve configuration. The golden uses the documented defaults; tests may
/// lower the thresholds to observe transitions without allocating gigabytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WalValveConfig {
    /// Soft threshold: at/above this the WAL is large — a checkpoint is
    /// scheduled (soft rate-limit) but writes are not blocked.
    pub soft_threshold_bytes: u64,
    /// Hard threshold is `soft_threshold_bytes * hard_multiplier` (default 2×).
    pub hard_multiplier: u64,
    /// The at-rest (main file) size target; a VACUUM trim is scheduled after a
    /// checkpoint when the at-rest size exceeds this.
    pub at_rest_target_bytes: u64,
}

impl Default for WalValveConfig {
    fn default() -> Self {
        Self {
            soft_threshold_bytes: DEFAULT_SOFT_THRESHOLD_BYTES,
            hard_multiplier: DEFAULT_HARD_MULTIPLIER,
            at_rest_target_bytes: DEFAULT_AT_REST_TARGET_BYTES,
        }
    }
}

impl WalValveConfig {
    /// The hard threshold (2× soft by default).
    pub fn hard_threshold_bytes(&self) -> u64 {
        self.soft_threshold_bytes
            .saturating_mul(self.hard_multiplier)
    }
}

/// The valve's backpressure state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValveState {
    /// `wal < soft`.
    Nominal,
    /// `soft <= wal < hard` (soft rate-limit: checkpoint scheduled, writes flow).
    SoftThrottle,
    /// `wal >= hard` (backpressure: writes blocked until a checkpoint drains).
    HardBackpressure,
    /// A forced checkpoint could not drain (or a checkpoint errored). The write
    /// path is aborted — fail closed, never silently drop data.
    FailClosed,
}

/// The valve's decision for one observation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ValveDecision {
    /// The resulting state.
    pub state: ValveState,
    /// Whether a write may proceed (false on HardBackpressure / FailClosed).
    pub allow_write: bool,
    /// Whether a checkpoint must be run now (true on SoftThrottle /
    /// HardBackpressure / FailClosed).
    pub should_checkpoint: bool,
    /// Whether the at-rest file exceeds the target (a VACUUM trim is scheduled).
    pub should_trim: bool,
}

/// A snapshot of the WAL / at-rest sizes after a checkpoint-and-trim, reported
/// by the storage-adapter I/O layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WalValveReport {
    /// The WAL file size before the checkpoint.
    pub wal_before: u64,
    /// The WAL file size after the checkpoint (≈ 0 after a TRUNCATE checkpoint).
    pub wal_after: u64,
    /// The at-rest (main file) size before the trim.
    pub at_rest_before: u64,
    /// The at-rest (main file) size after the trim.
    pub at_rest_after: u64,
    /// Whether a VACUUM trim was run.
    pub trimmed: bool,
}

/// The WAL valve: a pure, deterministic policy + state machine.
#[derive(Debug, Clone)]
pub struct WalValve {
    config: WalValveConfig,
    state: ValveState,
    /// Sticky: once a forced checkpoint failed to drain (or errored), the valve
    /// stays FailClosed until the WAL is observed clean (below soft) — the reset.
    failed: bool,
}

impl WalValve {
    /// Construct a valve with the given configuration.
    pub fn new(config: WalValveConfig) -> Self {
        Self {
            config,
            state: ValveState::Nominal,
            failed: false,
        }
    }

    /// Construct a valve with the documented production defaults.
    pub fn with_defaults() -> Self {
        Self::new(WalValveConfig::default())
    }

    /// The configuration.
    pub fn config(&self) -> &WalValveConfig {
        &self.config
    }

    /// The current state.
    pub fn state(&self) -> ValveState {
        self.state
    }

    /// The at-rest trim predicate (independent of the WAL state).
    pub fn should_trim_at_rest(&self, at_rest_bytes: u64) -> bool {
        at_rest_bytes > self.config.at_rest_target_bytes
    }

    /// Observe the current WAL file size and at-rest size, and advance the
    /// valve. Deterministic: the same sequence of inputs yields the same
    /// sequence of decisions; re-observing the same sizes is a no-op.
    pub fn observe(&mut self, wal_bytes: u64, at_rest_bytes: u64) -> ValveDecision {
        if self.failed {
            // FailClosed is sticky: a clean (drained, below soft) observation is
            // the only reset.
            if wal_bytes < self.config.soft_threshold_bytes {
                self.failed = false;
                self.state = ValveState::Nominal;
            } else {
                self.state = ValveState::FailClosed;
            }
        } else {
            let soft = self.config.soft_threshold_bytes;
            let hard = self.config.hard_threshold_bytes();
            self.state = if wal_bytes >= hard {
                ValveState::HardBackpressure
            } else if wal_bytes >= soft {
                ValveState::SoftThrottle
            } else {
                ValveState::Nominal
            };
        }
        self.decision(at_rest_bytes)
    }

    fn decision(&self, at_rest_bytes: u64) -> ValveDecision {
        let (allow_write, should_checkpoint) = match self.state {
            ValveState::Nominal => (true, false),
            ValveState::SoftThrottle => (true, true),
            ValveState::HardBackpressure => (false, true),
            ValveState::FailClosed => (false, true),
        };
        ValveDecision {
            state: self.state,
            allow_write,
            should_checkpoint,
            should_trim: self.should_trim_at_rest(at_rest_bytes),
        }
    }

    /// Report the outcome of a checkpoint that was scheduled. If we were in
    /// HardBackpressure (a forced checkpoint) and it could not drain the WAL
    /// below hard, the valve fails closed.
    pub fn record_checkpoint_outcome(&mut self, drained: bool, wal_bytes_after: u64) {
        let hard = self.config.hard_threshold_bytes();
        let drained_below_hard = drained && wal_bytes_after < hard;
        if self.state == ValveState::HardBackpressure && !drained_below_hard {
            self.failed = true;
            self.state = ValveState::FailClosed;
        }
    }

    /// Report that a checkpoint errored: fail closed.
    pub fn record_checkpoint_error(&mut self) {
        self.failed = true;
        self.state = ValveState::FailClosed;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A config with small, documented thresholds for the golden.
    fn cfg() -> WalValveConfig {
        WalValveConfig {
            soft_threshold_bytes: 100,
            hard_multiplier: 2,
            at_rest_target_bytes: 50,
        }
    }

    #[test]
    fn the_documented_defaults_are_256mb_2x_64mb() {
        let config = WalValveConfig::default();
        assert_eq!(config.soft_threshold_bytes, 256 * 1024 * 1024);
        assert_eq!(config.hard_multiplier, 2);
        assert_eq!(config.at_rest_target_bytes, 64 * 1024 * 1024);
        assert_eq!(config.hard_threshold_bytes(), 512 * 1024 * 1024);
    }

    #[test]
    fn three_state_transitions_nominal_soft_hard() {
        let mut valve = WalValve::new(cfg());
        // Nominal: below soft.
        let nominal = valve.observe(0, 0);
        assert_eq!(nominal.state, ValveState::Nominal);
        assert!(nominal.allow_write);
        assert!(!nominal.should_checkpoint);
        // Soft: at/above soft, below hard (hard = 200).
        let soft = valve.observe(100, 0);
        assert_eq!(soft.state, ValveState::SoftThrottle);
        assert!(soft.allow_write, "soft is a rate-limit, not a block");
        assert!(soft.should_checkpoint);
        // Hard: at/above hard.
        let hard = valve.observe(200, 0);
        assert_eq!(hard.state, ValveState::HardBackpressure);
        assert!(!hard.allow_write, "hard backpressure blocks writes");
        assert!(hard.should_checkpoint);
    }

    #[test]
    fn a_forced_checkpoint_that_cannot_drain_fails_closed() {
        let mut valve = WalValve::new(cfg());
        // Enter hard backpressure.
        valve.observe(200, 0);
        assert_eq!(valve.state(), ValveState::HardBackpressure);
        // The forced checkpoint could not drain below hard.
        valve.record_checkpoint_outcome(false, 200);
        assert_eq!(valve.state(), ValveState::FailClosed);
        // FailClosed is sticky: a still-large observation stays failed.
        let stuck = valve.observe(150, 0);
        assert_eq!(stuck.state, ValveState::FailClosed);
        assert!(!stuck.allow_write);
    }

    #[test]
    fn a_checkpoint_error_fails_closed_and_a_clean_observation_resets() {
        let mut valve = WalValve::new(cfg());
        valve.observe(200, 0);
        valve.record_checkpoint_error();
        assert_eq!(valve.state(), ValveState::FailClosed);
        // A clean (drained, below soft) observation is the reset.
        let reset = valve.observe(0, 0);
        assert_eq!(reset.state, ValveState::Nominal);
        assert!(reset.allow_write);
        assert!(!reset.should_checkpoint);
    }

    #[test]
    fn a_checkpoint_that_drains_below_hard_does_not_fail_closed() {
        let mut valve = WalValve::new(cfg());
        valve.observe(200, 0);
        assert_eq!(valve.state(), ValveState::HardBackpressure);
        // The forced checkpoint drained below hard.
        valve.record_checkpoint_outcome(true, 50);
        // Still hard state until the next observation; not failed.
        assert_eq!(valve.state(), ValveState::HardBackpressure);
        // Next observation below soft returns to nominal.
        let next = valve.observe(0, 0);
        assert_eq!(next.state, ValveState::Nominal);
    }

    #[test]
    fn the_at_rest_trim_predicate() {
        let valve = WalValve::new(cfg());
        assert!(!valve.should_trim_at_rest(50));
        assert!(valve.should_trim_at_rest(51));
    }

    #[test]
    fn the_decision_reports_should_trim() {
        let mut valve = WalValve::new(cfg());
        // at_rest 60 > target 50 → should_trim.
        let decision = valve.observe(0, 60);
        assert!(decision.should_trim);
        // at_rest 40 <= target 50 → no trim.
        let decision = valve.observe(0, 40);
        assert!(!decision.should_trim);
    }

    #[test]
    fn re_observing_the_same_sizes_is_a_no_op() {
        let mut valve = WalValve::new(cfg());
        let first = valve.observe(100, 60);
        let second = valve.observe(100, 60);
        assert_eq!(first, second);
        assert_eq!(valve.state(), ValveState::SoftThrottle);
    }
}
