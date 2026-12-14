//! W-3.20 goldens — the extraction gate (U5, ADR-INT-013): the grammar-version
//! parity gate (CI-enforced, 破表即 FAIL), engine capability negotiation, and
//! the four failure-mode per-file transparent WASM fallbacks.
//!
//! Honest boundary: the concrete dual-engine runtime lands at P8 (the service
//! is the single-process reference implementation today), and no extract-gate
//! op is registered in the frozen 291-op registry (SCHEMA_CLOSED). These
//! goldens exercise the pure `extract_gate` policy: the `verifyContract`
//! parity (pinned grammar version + byte-equal NodeKind/EdgeKind tables), the
//! kernel↔WASM capability negotiation, and the per-file transparent fallback
//! for every failure mode.

use code_intelligence::{
    canonical_edge_kind_table, canonical_node_kind_table, fallback_decision, gate_passes,
    negotiate, verify_contract, verify_tables, ContractStatus, ExtractionEngine, FailureMode,
    RouteDecision, PINNED_EDGE_KIND_TABLE, PINNED_GRAMMAR_VERSION, PINNED_NODE_KIND_TABLE,
};

#[test]
fn the_pinned_contract_verifies_byte_equal() {
    // The CI gate: the pinned version plus the live kind tables verify
    // byte-equal (verifyContract parity).
    let status = verify_contract(PINNED_GRAMMAR_VERSION);
    assert_eq!(status, ContractStatus::Pinned);
    assert!(
        gate_passes(&status),
        "the pinned contract must pass the CI gate"
    );
    // The computed tables are the pinned goldens.
    assert_eq!(
        canonical_node_kind_table().as_str(),
        PINNED_NODE_KIND_TABLE,
        "the NodeKind table must byte-match the pinned golden"
    );
    assert_eq!(
        canonical_edge_kind_table().as_str(),
        PINNED_EDGE_KIND_TABLE,
        "the EdgeKind table must byte-match the pinned golden"
    );
}

#[test]
fn a_broken_table_fails_the_ci_gate() {
    // 破表即 FAIL: a version bump fails first (precedence).
    let status = verify_tables(
        "ukma-grammar-v2",
        PINNED_NODE_KIND_TABLE,
        PINNED_EDGE_KIND_TABLE,
    );
    assert_eq!(
        status,
        ContractStatus::VersionDrift {
            live: "ukma-grammar-v2".to_string(),
            pinned: PINNED_GRAMMAR_VERSION,
        }
    );
    assert!(
        !gate_passes(&status),
        "a drifted version must fail the gate"
    );
    // A broken NodeKind table fails the gate.
    let status = verify_tables(
        PINNED_GRAMMAR_VERSION,
        "class,constant,enum",
        PINNED_EDGE_KIND_TABLE,
    );
    assert!(
        matches!(status, ContractStatus::NodeTableDrift { .. }),
        "a broken NodeKind table must fail the gate: {status:?}"
    );
    assert!(!gate_passes(&status));
    // A broken EdgeKind table fails the gate.
    let status = verify_tables(PINNED_GRAMMAR_VERSION, PINNED_NODE_KIND_TABLE, "calls");
    assert!(
        matches!(status, ContractStatus::EdgeTableDrift { .. }),
        "a broken EdgeKind table must fail the gate: {status:?}"
    );
    assert!(!gate_passes(&status));
}

#[test]
fn capability_negotiation_routes_kernel_preferred_wasm_fallback() {
    // The kernel is preferred when both support the language.
    assert_eq!(negotiate(true, true), RouteDecision::Kernel);
    // WASM is the fallback when only it supports the language.
    assert_eq!(negotiate(false, true), RouteDecision::Wasm);
    // The kernel wins even when only it supports the language.
    assert_eq!(negotiate(true, false), RouteDecision::Kernel);
    // An unsupported language is refused honestly (never a silent fallback).
    assert_eq!(negotiate(false, false), RouteDecision::Unsupported);
}

#[test]
fn the_four_failure_modes_fall_back_to_wasm_per_file() {
    // All failure modes (defer/timeout memo, timeout, error-tree policy,
    // UTF-16 reparse) route the file to the WASM engine — transparently,
    // per file, with the batch continuing.
    for mode in [
        FailureMode::Defer,
        FailureMode::Timeout,
        FailureMode::ErrorTree,
        FailureMode::Utf16Reparse,
    ] {
        let decision = fallback_decision(mode);
        assert_eq!(
            decision.engine,
            ExtractionEngine::Wasm,
            "{mode:?} must fall back to the WASM engine"
        );
        assert_eq!(decision.mode, mode);
        assert!(
            decision.per_file,
            "{mode:?} must fall back per file (not a whole-batch degradation)"
        );
        assert!(
            decision.batch_continues,
            "{mode:?} must let the batch continue"
        );
        assert!(
            !decision.silent,
            "{mode:?} must be recorded (never a silent degradation)"
        );
    }
}
