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
//! 2. **UKMA is a superset** — the `pro` domain carries 29 operations, the
//!    27 plus two extra Track-A pro tools
//!    (`security_orchestrated_scan`, `security_codeql_warmup`, present in the
//!    Track-A harness `profiles.rs:241/243` but not in the README 27).
//! 3. **Documented optional extension gap** — the docs' 35-tool set
//!    (`tool-calling-guide.md:702`) adds 8 Tier-3 bounty detectors that are
//!    *not* in the 27 and have no UKMA `pro` op. They are recorded here as an
//!    honest, bounded gap (a later work package's acceptance matrix), not
//!    silently treated as parity.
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
/// (`tool-calling-guide.md:702-1501`) — *not* in the README 27, and no UKMA
/// `pro` op. Recorded as the honest, bounded optional-extension gap.
const TIER3_OPTIONAL_GAP: &[&str] = &[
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
const UKMA_EXTRA_PRO_OPS: &[&str] =
    &["security_orchestrated_scan", "security_codeql_warmup"];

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
    // UKMA's pro domain is a strict superset: 29 >= 27, and the two extras
    // (Track-A harness tools) are present.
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
fn a_r2_tier3_detectors_are_a_documented_optional_gap() {
    let pro_ops = pro_operation_ids();
    // The 8 Tier-3 bounty detectors (docs 35) are NOT registered — recorded as
    // the honest, bounded optional-extension gap (a later acceptance matrix),
    // not silently treated as parity.
    for detector in TIER3_OPTIONAL_GAP {
        let op = format!("pro.{detector}");
        assert!(
            !pro_ops.iter().any(|id| id == &op),
            "the Tier-3 detector `{detector}` must remain an unregistered \
             optional-extension gap (a later work package), not a silent parity claim"
        );
    }
}
