//! W-3.13 (U7): the index freshness mechanism.
//!
//! The read contract (§20.2: `eventual` may be partial/stale, MUST return
//! lag/freshness) is enforced here as a pure, deterministic policy. Answers
//! carry `index_generation` + `staleness` (the [`FreshnessReport`] shape, the
//! same form as the §20.2 read contract). Three behaviors:
//!
//! 1. **Freshness classification** — `Fresh` vs `Lagging`, deterministic from
//!    the index `stale` flag and, when a `required_generation` is requested, a
//!    generation mismatch.
//! 2. **Catch-up gate** — while the index is lagging, a *new* question is
//!    refused ([`Gate::Refused`]) rather than answered from a stale
//!    projection.
//! 3. **One-shot index-version warning** — the first stale observation of an
//!    index version warns; a repeat observation of the same version does not.
//!
//! Honest boundary: no freshness op is registered in the frozen 291-op
//! registry (SCHEMA_CLOSED), so this is a service-layer policy — it does not
//! add a wire field to any registered operation's response.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

/// The freshness state of an index relative to a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FreshnessState {
    /// The index is at the requested generation.
    Fresh,
    /// The index lags behind the requested generation (or is marked stale).
    Lagging,
}

/// The catch-up gate decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Gate {
    /// Proceed: the (new) question may be answered from the index.
    Proceed,
    /// Refuse: the index is lagging; a new question must not be answered from
    /// it until it catches up.
    Refused,
}

/// The lag in generations, when it can be computed.
///
/// `None` for a fresh index. `Some(n)` for a lagging one: the exact
/// `requested - index` delta when both generations are numeric, otherwise
/// `Some(1)` (at least one generation of lag).
pub type Lag = Option<u64>;

/// A pure classification of `(index_generation, requested, stale)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FreshnessDecision {
    /// Fresh or lagging.
    pub state: FreshnessState,
    /// The lag in generations (see [`Lag`]).
    pub lag: Lag,
}

/// The freshness report an answer carries — `index_generation` + a
/// lag/freshness marker, the same shape as the §20.2 read contract.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct FreshnessReport {
    /// The index generation the answer is served from.
    pub index_generation: String,
    /// The generation the request required (if any).
    pub requested_generation: Option<String>,
    /// Fresh or lagging.
    pub state: FreshnessState,
    /// The lag in generations (see [`Lag`]).
    pub lag: Lag,
    /// Whether the one-shot warning fired on this call (true only on the
    /// first stale observation of this index version).
    pub warned: bool,
    /// The catch-up gate: proceed or refuse the (new) question.
    pub gate: Gate,
}

/// The index freshness policy. Pure and deterministic: a given
/// `(index_generation, requested, stale)` plus the already-warned set maps to
/// exactly one report.
#[derive(Clone, Debug, Default)]
pub struct IndexFreshness {
    /// Index versions for which a stale warning has already been emitted.
    warned: BTreeSet<String>,
}

impl IndexFreshness {
    /// A policy with no version warned yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// One-shot warning (plan: “index-version 一次性警告”). True only on the
    /// first stale observation of this index version; a repeat observation of
    /// the same version returns false.
    pub fn warn_once(&mut self, index_generation: &str, stale: bool) -> bool {
        if !stale {
            return false;
        }
        self.warned.insert(index_generation.to_string())
    }

    /// The catch-up gate: while lagging, refuse new questions.
    pub fn catch_up_gate(&self, decision: &FreshnessDecision) -> Gate {
        if decision.state == FreshnessState::Lagging {
            Gate::Refused
        } else {
            Gate::Proceed
        }
    }

    /// Classify the index relative to the request.
    pub fn classify(
        &self,
        index_generation: &str,
        requested_generation: Option<&str>,
        stale: bool,
    ) -> FreshnessDecision {
        let lagging =
            stale || requested_generation.is_some_and(|requested| requested != index_generation);
        FreshnessDecision {
            state: if lagging {
                FreshnessState::Lagging
            } else {
                FreshnessState::Fresh
            },
            lag: if lagging {
                compute_lag(index_generation, requested_generation)
            } else {
                None
            },
        }
    }

    /// The full freshness evaluation: classify, apply the catch-up gate, and
    /// fire the one-shot warning.
    pub fn evaluate(
        &mut self,
        index_generation: &str,
        requested_generation: Option<&str>,
        stale: bool,
    ) -> FreshnessReport {
        let decision = self.classify(index_generation, requested_generation, stale);
        let warned = self.warn_once(index_generation, decision.state == FreshnessState::Lagging);
        FreshnessReport {
            index_generation: index_generation.to_string(),
            requested_generation: requested_generation.map(ToString::to_string),
            state: decision.state,
            lag: decision.lag,
            warned,
            gate: self.catch_up_gate(&decision),
        }
    }
}

fn compute_lag(index_generation: &str, requested: Option<&str>) -> Lag {
    let requested = match requested {
        Some(requested) => requested,
        // No explicit requested generation: a stale index is at least one
        // generation behind (the exact delta is unknown).
        None => return Some(1),
    };
    match (
        index_generation.parse::<u64>().ok(),
        requested.parse::<u64>().ok(),
    ) {
        (Some(current), Some(want)) if want > current => Some(want - current),
        // Numeric but not strictly ahead, or not numeric: report at least one
        // generation of lag.
        _ => Some(1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_index_proceeds_with_no_lag_and_no_warning() {
        let mut fresh = IndexFreshness::new();
        let report = fresh.evaluate("3", None, false);
        assert_eq!(report.state, FreshnessState::Fresh);
        assert_eq!(report.lag, None);
        assert_eq!(report.gate, Gate::Proceed);
        assert!(!report.warned, "a fresh index never warns");
        assert_eq!(report.index_generation, "3");
        assert_eq!(report.requested_generation, None);
    }

    #[test]
    fn a_stale_index_is_lagging_and_the_catch_up_gate_refuses() {
        let mut fresh = IndexFreshness::new();
        let report = fresh.evaluate("3", None, true);
        assert_eq!(report.state, FreshnessState::Lagging);
        assert_eq!(
            report.gate,
            Gate::Refused,
            "a lagging index refuses new questions"
        );
        assert_eq!(
            report.lag,
            Some(1),
            "a non-numeric lag is at least one generation"
        );
        assert!(report.warned, "the first stale observation warns");
    }

    #[test]
    fn a_required_generation_mismatch_is_lagging_even_if_not_marked_stale() {
        let mut fresh = IndexFreshness::new();
        let report = fresh.evaluate("3", Some("5"), false);
        assert_eq!(report.state, FreshnessState::Lagging);
        assert_eq!(report.gate, Gate::Refused);
        assert_eq!(report.lag, Some(2), "the numeric delta 5 - 3 = 2");
        assert!(report.warned, "a requested-generation mismatch also warns");
    }

    #[test]
    fn the_warning_is_one_shot_per_index_version() {
        let mut fresh = IndexFreshness::new();
        assert!(
            fresh.warn_once("7", true),
            "the first stale observation of version 7 warns"
        );
        assert!(
            !fresh.warn_once("7", true),
            "a repeat observation of version 7 does not re-warn"
        );
        assert!(
            fresh.warn_once("8", true),
            "a different index version warns again (the warning is per-version)"
        );
    }

    #[test]
    fn the_warning_never_fires_for_a_fresh_observation() {
        let mut fresh = IndexFreshness::new();
        assert!(!fresh.warn_once("9", false), "fresh never warns");
        assert!(
            fresh.warned.is_empty(),
            "no version is marked warned by a fresh observation"
        );
    }

    #[test]
    fn the_lag_is_the_numeric_generation_delta_when_numeric() {
        let fresh = IndexFreshness::new();
        let decision = fresh.classify("10", Some("13"), true);
        assert_eq!(decision.lag, Some(3));
    }

    #[test]
    fn the_report_carries_index_generation_and_staleness() {
        let mut fresh = IndexFreshness::new();
        let report = fresh.evaluate("4", Some("4"), false);
        // The report carries exactly the §20.2 read-contract shape: the
        // generation the answer is served from plus a lag/freshness marker.
        assert_eq!(report.index_generation, "4");
        assert_eq!(report.requested_generation.as_deref(), Some("4"));
        assert_eq!(report.state, FreshnessState::Fresh);
        assert_eq!(report.lag, None);
        let json = serde_json::to_value(&report).unwrap();
        assert!(json.get("index_generation").is_some());
        assert!(json.get("state").is_some());
    }
}
