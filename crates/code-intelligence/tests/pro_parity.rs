//! A-r2 (tripstream P3) — Pro parity gap analysis.
//!
//! Track A (codegraph-ai, frozen) ships "42 community tools, plus 27 more
//! (17 of them security analyzers) in CodeGraph Pro"
//! (`codegraph-ai/README.md:201,339-367`). UKMA's `pro` domain is a
//! *compatible re-implementation* (never a "Pro port" — UKMA's honest
//! boundary). This test is the A-r2 parity evidence:
//!
//! 1. **Zero gap against the 27** — every one of Track A's 27 Pro tools
//!    (10 code analysis + 17 security) has a corresponding `pro.<name>`
//!    operation registered in the closed schema.
//! 2. **UKMA is a superset** — the `pro` domain carries 41 operations: the
//!    27, plus two extra Track-A pro tools
//!    (`security_orchestrated_scan`, `security_codeql_warmup`, present in the
//!    Track-A harness `profiles.rs:241/243` but not in the README 27), plus
//!    the 8 Tier-3 bounty detectors of the docs' 35-tool set, plus the 4
//!    harness-only Tier-3 detectors (W-1.4, clean-room: no Track-A
//!    reference implementation).
//! 3. **The Tier-3 gap is closed** — the 8 Tier-3 bounty detectors
//!    (`tool-calling-guide.md:702-1501`) are registered `pro.<name>` ops.
//!    They were previously recorded here as an honest, bounded optional-
//!    extension gap; this test now pins them as parity (the gap-flip the
//!    original gap test promised).
//!
//! Registry parity only: this test asserts the operation **names/contract** are
//! present, not detector pattern coverage (CWE pattern counts / language
//! support / suppression gates) — that is `pro_matrix.rs`'s seeded-corpus
//! evidence and a separate (follow-up) acceptance matrix.

//! Parity is asserted against the single source of truth: the generated
//! `OPERATIONS` table (registry-derived, so it cannot drift from the
//! `operation-registry.yaml`).

use ukma_contracts::generated::OPERATIONS;

/// The 27 Track-A Pro tools (README `:339-367`): 10 code analysis + 17
/// security analyzers, in the README order.
const TRACK_A_PRO_TOOLS: &[&str] = &[
    // Security (17).
    "scan_security",
    "security_control_flow",
    "security_trace_data_flow",
    "security_generate_sbom",
    "security_audit_deps",
    "security_check_unchecked_returns",
    "security_check_resource_leaks",
    "security_check_misconfig",
    "security_check_input_validation",
    "security_check_error_exposure",
    "security_scan_iac",
    "security_check_licenses",
    "security_check_secrets_entropy",
    "security_detect_injection",
    "security_check_search_path",
    "security_check_crypto",
    "security_export_sarif",
    // Code analysis (10).
    "analyze_coupling",
    "find_unused_code",
    "find_duplicates",
    "find_similar",
    "cluster_symbols",
    "compare_symbols",
    "cross_project_search",
    "mine_git_history",
    "mine_git_history_for_file",
    "search_git_history",
];

/// The 8 Tier-3 bounty detectors in the docs' 35-tool set
/// (`tool-calling-guide.md:702-1501`) — *not* in the README 27, now
/// registered as real `pro.<name>` operations (the A-r2 gap closure).
const TIER3_BOUNTY_DETECTORS: &[&str] = &[
    "security_check_integer_overflow",
    "security_check_null_deref",
    "security_check_ssrf",
    "security_check_idor",
    "security_check_fail_open_verify",
    "security_check_fd_path_asymmetry",
    "security_check_path_join_absolute_rhs",
    "security_check_rest_handler_missing_auth",
];

/// The 2 extra UKMA `pro` operations that are Track-A pro tools (harness
/// `profiles.rs:241/243`) but not in the README 27.
const UKMA_EXTRA_PRO_OPS: &[&str] = &["security_orchestrated_scan", "security_codeql_warmup"];

/// The 4 harness-only Tier-3 detectors (W-1.4): they exist in the Track-A
/// harness only as zero-finding stub case files (CWE signal in the case
/// name), with no Track-A reference implementation — UKMA's detection
/// conditions are clean-room, derived from the CWE semantics.
const TIER3_HARNESS_ONLY_DETECTORS: &[&str] = &[
    "security_check_default_crypto",      // CWE-1188
    "security_check_encoding_mismatch",   // CWE-345
    "security_check_jwt_completeness",    // CWE-347
    "security_check_trust_anchor_source", // CWE-296
];

/// The registered `pro.*` operation ids.
fn pro_operation_ids() -> Vec<String> {
    OPERATIONS
        .iter()
        .filter(|spec| spec.operation_id.starts_with("pro."))
        .map(|spec| spec.operation_id.to_string())
        .collect()
}

#[test]
fn a_r2_every_track_a_pro_tool_has_a_ukma_pro_operation() {
    let pro_ops = pro_operation_ids();
    assert_eq!(
        TRACK_A_PRO_TOOLS.len(),
        27,
        "the README 27 must be 10 code + 17 security"
    );
    // Zero gap: every one of the 27 has a `pro.<name>` op.
    for tool in TRACK_A_PRO_TOOLS {
        let op = format!("pro.{tool}");
        assert!(
            pro_ops.iter().any(|id| id == &op),
            "Track-A Pro tool `{tool}` has no `pro.{tool}` operation (A-r2 gap)"
        );
    }
}

#[test]
fn a_r2_ukma_pro_is_a_superset_of_the_27() {
    let pro_ops = pro_operation_ids();
    // UKMA's pro domain is a strict superset: 37 >= 27, the two extras
    // (Track-A harness tools) are present, and the 8 Tier-3 bounty
    // detectors close the docs' 35-tool set.
    assert_eq!(
        pro_ops.len(),
        41,
        "the pro domain is the 27 + 2 extras + 8 Tier-3 detectors + 4 harness-only detectors"
    );
    assert!(
        pro_ops.len() >= 27,
        "the pro domain must cover at least the 27 (found {})",
        pro_ops.len()
    );
    for extra in UKMA_EXTRA_PRO_OPS {
        let op = format!("pro.{extra}");
        assert!(
            pro_ops.iter().any(|id| id == &op),
            "expected the extra Track-A pro op `{op}`"
        );
    }
}

#[test]
fn a_r2_tier3_detectors_are_registered() {
    let pro_ops = pro_operation_ids();
    // The 8 Tier-3 bounty detectors (docs 35) ARE registered — the A-r2
    // documented gap is closed; each is a real `pro.<name>` operation in the
    // closed schema (registry entry + schemas + fixtures + wire tuple).
    for detector in TIER3_BOUNTY_DETECTORS {
        let op = format!("pro.{detector}");
        assert!(
            pro_ops.iter().any(|id| id == &op),
            "the Tier-3 detector `{detector}` must be a registered pro op"
        );
    }
}

#[test]
fn w14_harness_only_tier3_detectors_are_registered() {
    let pro_ops = pro_operation_ids();
    // The 4 harness-only Tier-3 detectors (W-1.4, clean-room — no Track-A
    // reference implementation) are registered `pro.<name>` operations in the
    // closed schema (registry entry + schemas + fixtures + wire tuple).
    for detector in TIER3_HARNESS_ONLY_DETECTORS {
        let op = format!("pro.{detector}");
        assert!(
            pro_ops.iter().any(|id| id == &op),
            "the harness-only Tier-3 detector `{detector}` must be a registered pro op"
        );
    }
}
