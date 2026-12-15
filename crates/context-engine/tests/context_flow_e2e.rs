//! End-to-end functional test of the context lifecycle (§10.2, §22, §40.2).
//!
//! The five modules each carry their own unit tests; this suite drives the
//! documented **combined flow**: a model window is reduced to `C_usable`, the
//! depth-scaled `B_eff` is split into shares, one operation is checked
//! against its share, compression escalates under utilisation, blocks are
//! paged out and back in under every guard, and — when the budget cannot be
//! met — eviction refuses to touch protected content and reports the safe
//! failure instead of truncating.

use context_engine::budget::{
    allocate, b_eff, check_allocation, next_compression_stage, shares, BudgetError,
    CompressionStage, Reserves, B_FLOOR,
};
use context_engine::eviction::{Candidate, DeterministicPolicy, EvictionPolicy};
use context_engine::paging::{page_in, page_out, PageError};

fn candidate(id: &str, tokens: u32, relevance: f64, pinned: bool) -> Candidate {
    Candidate {
        id: id.into(),
        tokens,
        relevance,
        age_days: 1.0,
        importance: 0.5,
        referenced: false,
        pinned,
        protected: false,
        task_active: false,
    }
}

#[test]
fn the_budget_flow_reduces_a_window_to_a_checked_share() {
    // A 64k window with 20k of system + output + runtime reserves.
    let reserves = Reserves::new(65_536, 12_000, 6_000, 2_000);
    let c_usable = reserves.c_usable().unwrap();
    assert_eq!(c_usable, 65_536 - 20_000);

    // Depth scaling follows the §40.2 golden vectors.
    assert_eq!(b_eff(65_536, 0).unwrap(), 65_536);
    assert_eq!(b_eff(65_536, 1).unwrap(), 16_384);
    assert_eq!(b_eff(65_536, 2).unwrap(), 4_096);
    assert_eq!(
        b_eff(4_095, 0).unwrap_err().code(),
        "INSUFFICIENT_CONTEXT_BUDGET"
    );

    // The split sums exactly to B_eff and the shares follow the §22.1 table.
    let effective = b_eff(c_usable, 0).unwrap();
    let allocation = allocate(effective, 0);
    assert_eq!(allocation.total(), effective, "shares sum exactly to B_eff");
    let (wm, core, ring) = shares(0);
    assert_eq!((wm, core, ring), (60, 25, 15));
    assert_eq!(allocation.wm, effective * 60 / 100);

    // A single operation is checked against its share, never silently clamped.
    check_allocation(allocation.wm, allocation.wm).unwrap();
    let error = check_allocation(allocation.wm, allocation.wm + 1).unwrap_err();
    assert_eq!(error.code(), "CONTEXT_BUDGET_EXCEEDED");
    match error {
        BudgetError::ContextBudgetExceeded { limit, requested } => {
            assert_eq!(limit, allocation.wm);
            assert_eq!(requested, allocation.wm + 1);
        }
        other => panic!("expected a budget overrun, got {other:?}"),
    }
}

#[test]
fn compression_escalates_in_the_mandatory_order() {
    // Utilisation walks up the depth-0 thresholds; the stages must escalate
    // in order and never skip one.
    let walk = [
        (79u8, None),
        (80, Some(CompressionStage::RingReplacement)),
        (85, Some(CompressionStage::EpisodeSummary)),
        (90, Some(CompressionStage::Facts)),
        (93, Some(CompressionStage::BlockFolding)),
        (95, Some(CompressionStage::PolicyEviction)),
    ];
    let mut previous: Option<CompressionStage> = None;
    for (utilisation, expected) in walk {
        let stage = next_compression_stage(utilisation, 0);
        assert_eq!(stage, expected, "at {utilisation}% utilisation");
        if let (Some(previous), Some(current)) = (previous, stage) {
            assert!(
                current > previous,
                "stages escalate: {previous:?} -> {current:?}"
            );
        }
        previous = stage;
    }
}

#[test]
fn the_paging_flow_round_trips_under_every_guard() {
    let payload = b"working memory snapshot";
    let record = page_out("page-1", "block-1", 7, "gen-1", payload, false, None).unwrap();
    assert!(record.checksum.starts_with("sha256:"));

    // Happy path: authorized, visible, unexpired, intact.
    let opened = page_in(&record, payload, true, true, false).unwrap();
    assert_eq!(opened.payload, payload);

    // Every guard refuses with its own typed error — never papered over.
    assert!(matches!(
        page_in(&record, payload, true, true, true),
        Err(PageError::Expired { .. })
    ));
    assert!(matches!(
        page_in(&record, payload, false, true, false),
        Err(PageError::CrossScopeDenied { .. })
    ));
    assert!(matches!(
        page_in(&record, payload, true, false, false),
        Err(PageError::SourceUnavailable { .. })
    ));
    assert!(matches!(
        page_in(&record, b"tampered", true, true, false),
        Err(PageError::IntegrityFailed { .. })
    ));

    // Protected blocks are refused at page-out, not dropped quietly.
    assert!(matches!(
        page_out("page-2", "block-2", 7, "gen-1", payload, true, None),
        Err(PageError::PolicyDenied { .. })
    ));
}

#[test]
fn budget_pressure_drives_eviction_without_touching_protected_content() {
    // The working-memory share is the budget the ring must fit into.
    let allocation = allocate(b_eff(65_536, 0).unwrap(), 0);
    let overrun = 1_000u32;
    check_allocation(allocation.wm, allocation.wm - overrun).unwrap();

    let candidates = [
        candidate("low-value-old", 600, 0.2, false),
        candidate("mid-value", 500, 0.5, false),
        candidate("pinned-user", 400, 0.9, true),
        candidate("high-value", 300, 0.95, false),
    ];
    let policy = DeterministicPolicy;
    let ranking = policy.rank(&candidates, overrun);

    // The least valuable evictable block is chosen first; the pinned block is
    // never selected but is reported as protected.
    assert_eq!(
        ranking.selected.first().map(String::as_str),
        Some("low-value-old")
    );
    assert!(ranking.selected.iter().all(|id| id != "pinned-user"));
    assert_eq!(ranking.protected, vec!["pinned-user".to_string()]);
    assert!(!ranking.overflow_safe_failure);
    assert!(ranking.freed_tokens >= overrun);
    assert_eq!(policy.policy_version(), "deterministic-v1");

    // The evicted block is paged out (not deleted) so it can come back.
    let paged = page_out(
        "page-evicted",
        "low-value-old",
        8,
        "gen-2",
        b"state",
        false,
        None,
    );
    assert!(paged.is_ok());
}

#[test]
fn when_eviction_cannot_free_enough_it_fails_safely() {
    // Only one small evictable block against a large requirement: the policy
    // reports the safe failure instead of truncating protected content.
    let candidates = [
        candidate("small", 100, 0.3, false),
        candidate("pinned", 1_000, 0.9, true),
    ];
    let ranking = DeterministicPolicy.rank(&candidates, 5_000);
    assert!(ranking.overflow_safe_failure);
    assert!(ranking.freed_tokens < 5_000);
    assert_eq!(ranking.selected, vec!["small".to_string()]);
    assert_eq!(ranking.protected, vec!["pinned".to_string()]);
    assert!(
        ranking.reason.contains("protected"),
        "the reason names the safety rule: {}",
        ranking.reason
    );
}

#[test]
fn an_insufficient_window_refuses_to_start_an_agent() {
    // Reserves larger than the window: C_usable is negative, and the floor
    // refuses the agent (§10.2) with the registered code.
    let reserves = Reserves::new(8_192, 6_000, 4_000, 1_000);
    let error = reserves.c_usable().unwrap_err();
    assert_eq!(error.code(), "INSUFFICIENT_CONTEXT_BUDGET");
    match error {
        BudgetError::InsufficientContextBudget { c_usable } => {
            assert_eq!(c_usable, 8_192 - 11_000);
            assert!(c_usable < i64::from(B_FLOOR));
        }
        other => panic!("expected an insufficient-budget refusal, got {other:?}"),
    }
    // And b_eff refuses the same window, at any depth.
    assert!(b_eff(3_000, 5).is_err());
}
