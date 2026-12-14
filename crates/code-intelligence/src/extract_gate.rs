//! W-3.20: the extraction gate (U5, ADR-INT-013) — the grammar-version parity
//! gate (CI-enforced), engine capability negotiation, and the per-file
//! transparent fallback.
//!
//! Three pure, deterministic mechanisms (no clock, no filesystem, no I/O):
//!
//! 1. **`verify_contract`** — the `verifyContract` parity: a *pinned grammar
//!    version* plus the `SymbolKind` / `CodeEdgeKind` tables (the UKMA
//!    NodeKind/EdgeKind tables) verified **byte-equal** against a pinned
//!    golden. Any drift (a renamed or new kind, a version bump) fails the CI
//!    gate (`ContractStatus::Pinned` is the only passing state).
//! 2. **`negotiate`** — the kernel↔WASM capability negotiation: the kernel
//!    (native extractor) is preferred, WASM is the fallback, and a language
//!    neither engine supports is refused honestly (never a silent fallback).
//! 3. **`fallback_decision`** — every per-file failure mode (defer/timeout
//!    memo, timeout, error-tree policy, UTF-16 reparse) routes *that file* to
//!    the WASM engine: transparently (recorded, never silent), per file (the
//!    batch continues; it is not a whole-batch degradation).
//!
//! Honest boundary: the concrete dual-engine runtime lands at P8 (the service
//! today is the single-process reference implementation). This module is the
//! deterministic, testable gate core; no checkpoint / extract-gate op is
//! registered in the frozen 291-op registry (SCHEMA_CLOSED), so this is a
//! service-layer policy, not an operation. The W-3.11 `ParseBudget` supplies
//! the per-file timeout/budget signals that feed the failure modes.

use serde::{Deserialize, Serialize};

use crate::{CodeEdgeKind, SymbolKind};

// ── 1. The grammar-version parity gate (verifyContract parity) ─────────────

/// The pinned grammar version (plan: pin grammar 版本).
pub const PINNED_GRAMMAR_VERSION: &str = "ukma-grammar-v1";

/// The pinned, canonical NodeKind table (byte-equal golden): the `SymbolKind`
/// wire names in lexicographic order.
pub const PINNED_NODE_KIND_TABLE: &str =
    "class,constant,enum,field,function,interface,method,module,other,struct,trait,variable";

/// The pinned, canonical EdgeKind table (byte-equal golden): the
/// `CodeEdgeKind` wire names in lexicographic order.
pub const PINNED_EDGE_KIND_TABLE: &str = "calls,defines,depends_on,implements,imports,references";

/// The parity gate verdict: only `Pinned` passes the CI gate (破表即 FAIL).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ContractStatus {
    /// The pinned grammar version and both kind tables verify byte-equal.
    Pinned,
    /// The live grammar version drifted from the pin.
    VersionDrift {
        /// The live version.
        live: String,
        /// The pinned version.
        pinned: &'static str,
    },
    /// The NodeKind table drifted from the pinned golden.
    NodeTableDrift {
        /// The live table.
        live: String,
        /// The pinned golden.
        pinned: &'static str,
    },
    /// The EdgeKind table drifted from the pinned golden.
    EdgeTableDrift {
        /// The live table.
        live: String,
        /// The pinned golden.
        pinned: &'static str,
    },
}

/// The `SymbolKind` wire name (the serde `rename_all = "snake_case"` form).
/// Exhaustive: a new variant must be added here on purpose, which then changes
/// the computed table and fails the pinned golden if the golden is not
/// re-pinned — the CI gate catching a broken table.
fn node_wire_name(kind: SymbolKind) -> &'static str {
    match kind {
        SymbolKind::Module => "module",
        SymbolKind::Class => "class",
        SymbolKind::Struct => "struct",
        SymbolKind::Trait => "trait",
        SymbolKind::Interface => "interface",
        SymbolKind::Function => "function",
        SymbolKind::Method => "method",
        SymbolKind::Field => "field",
        SymbolKind::Variable => "variable",
        SymbolKind::Constant => "constant",
        SymbolKind::Enum => "enum",
        SymbolKind::Other => "other",
    }
}

/// The `CodeEdgeKind` wire name (the serde `rename_all = "snake_case"` form).
fn edge_wire_name(kind: CodeEdgeKind) -> &'static str {
    match kind {
        CodeEdgeKind::Calls => "calls",
        CodeEdgeKind::Imports => "imports",
        CodeEdgeKind::DependsOn => "depends_on",
        CodeEdgeKind::Implements => "implements",
        CodeEdgeKind::References => "references",
        CodeEdgeKind::Defines => "defines",
    }
}

/// The canonical (lexicographic) NodeKind table computed from the live
/// `SymbolKind` enum.
pub fn canonical_node_kind_table() -> String {
    let variants: [SymbolKind; 12] = [
        SymbolKind::Module,
        SymbolKind::Class,
        SymbolKind::Struct,
        SymbolKind::Trait,
        SymbolKind::Interface,
        SymbolKind::Function,
        SymbolKind::Method,
        SymbolKind::Field,
        SymbolKind::Variable,
        SymbolKind::Constant,
        SymbolKind::Enum,
        SymbolKind::Other,
    ];
    let mut names: Vec<&str> = variants.iter().copied().map(node_wire_name).collect();
    names.sort();
    names.join(",")
}

/// The canonical (lexicographic) EdgeKind table computed from the live
/// `CodeEdgeKind` enum.
pub fn canonical_edge_kind_table() -> String {
    let variants: [CodeEdgeKind; 6] = [
        CodeEdgeKind::Calls,
        CodeEdgeKind::Imports,
        CodeEdgeKind::DependsOn,
        CodeEdgeKind::Implements,
        CodeEdgeKind::References,
        CodeEdgeKind::Defines,
    ];
    let mut names: Vec<&str> = variants.iter().copied().map(edge_wire_name).collect();
    names.sort();
    names.join(",")
}

/// The parity gate over explicit (live) values: `verify_contract` feeds it the
/// computed tables; the tests feed it tampered ones (the gate-fail proof).
/// Precedence: version first, then the NodeKind table, then the EdgeKind
/// table.
pub fn verify_tables(live_version: &str, live_nodes: &str, live_edges: &str) -> ContractStatus {
    if live_version != PINNED_GRAMMAR_VERSION {
        return ContractStatus::VersionDrift {
            live: live_version.to_string(),
            pinned: PINNED_GRAMMAR_VERSION,
        };
    }
    if live_nodes != PINNED_NODE_KIND_TABLE {
        return ContractStatus::NodeTableDrift {
            live: live_nodes.to_string(),
            pinned: PINNED_NODE_KIND_TABLE,
        };
    }
    if live_edges != PINNED_EDGE_KIND_TABLE {
        return ContractStatus::EdgeTableDrift {
            live: live_edges.to_string(),
            pinned: PINNED_EDGE_KIND_TABLE,
        };
    }
    ContractStatus::Pinned
}

/// The CI gate: the pinned grammar version plus the live NodeKind/EdgeKind
/// tables verified **byte-equal** against the pinned goldens (`verifyContract`
/// parity). `Pinned` is the only passing state (破表即 FAIL).
pub fn verify_contract(live_version: &str) -> ContractStatus {
    verify_tables(
        live_version,
        &canonical_node_kind_table(),
        &canonical_edge_kind_table(),
    )
}

/// Whether a gate verdict passes the CI gate.
pub fn gate_passes(status: &ContractStatus) -> bool {
    matches!(status, ContractStatus::Pinned)
}

// ── 2. Engine capability negotiation (kernel↔WASM routing) ─────────────────

/// The extraction engines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExtractionEngine {
    /// The native (kernel) extractor.
    Kernel,
    /// The WASM extractor (the fallback engine).
    Wasm,
}

/// The routing verdict for one language.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RouteDecision {
    /// The kernel has the capability: route to the kernel (preferred).
    Kernel,
    /// Only WASM has the capability: route to WASM.
    Wasm,
    /// Neither engine has the capability: an honest refusal (never a silent
    /// fallback).
    Unsupported,
}

/// The capability negotiation: the kernel is preferred, WASM is the fallback,
/// and an unsupported language is refused honestly.
pub fn negotiate(kernel_supports: bool, wasm_supports: bool) -> RouteDecision {
    if kernel_supports {
        RouteDecision::Kernel
    } else if wasm_supports {
        RouteDecision::Wasm
    } else {
        RouteDecision::Unsupported
    }
}

// ── 3. All failure modes → per-file transparent WASM fallback ──────────────

/// The four per-file failure modes that each fall back to the WASM engine
/// (upstream parity: defer/timeout memo, error-tree policy, UTF-16 reparse).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureMode {
    /// The parse was deferred (defer/timeout memo).
    Defer,
    /// The per-file parse timeout tripped.
    Timeout,
    /// The error-tree policy classified the parse as failed.
    ErrorTree,
    /// The UTF-16 reparse (encoding retry) path.
    Utf16Reparse,
}

/// The per-file fallback decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FallbackDecision {
    /// The engine the file is retried on (always WASM).
    pub engine: ExtractionEngine,
    /// The failure mode that triggered the fallback.
    pub mode: FailureMode,
    /// Transparent per file: only this file falls back.
    pub per_file: bool,
    /// The batch continues: not a whole-batch failure.
    pub batch_continues: bool,
    /// `false`: the fallback is recorded (never a silent degradation).
    pub silent: bool,
}

/// All failure modes route the file to the WASM engine — transparently
/// (recorded), per file, with the batch continuing.
pub fn fallback_decision(mode: FailureMode) -> FallbackDecision {
    FallbackDecision {
        engine: ExtractionEngine::Wasm,
        mode,
        per_file: true,
        batch_continues: true,
        silent: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pinned_contract_verifies_byte_equal() {
        let status = verify_contract(PINNED_GRAMMAR_VERSION);
        assert_eq!(status, ContractStatus::Pinned);
        assert!(gate_passes(&status));
        assert_eq!(canonical_node_kind_table().as_str(), PINNED_NODE_KIND_TABLE);
        assert_eq!(canonical_edge_kind_table().as_str(), PINNED_EDGE_KIND_TABLE);
    }

    #[test]
    fn a_broken_table_fails_the_gate() {
        // A version bump fails first (precedence).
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
        assert!(!gate_passes(&status));
        // A renamed / dropped node kind fails the NodeKind table.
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
        // A broken edge kind fails the EdgeKind table.
        let status = verify_tables(PINNED_GRAMMAR_VERSION, PINNED_NODE_KIND_TABLE, "calls");
        assert!(
            matches!(status, ContractStatus::EdgeTableDrift { .. }),
            "a broken EdgeKind table must fail the gate: {status:?}"
        );
        assert!(!gate_passes(&status));
    }

    #[test]
    fn negotiation_prefers_the_kernel_over_wasm() {
        assert_eq!(negotiate(true, true), RouteDecision::Kernel);
        assert_eq!(negotiate(false, true), RouteDecision::Wasm);
        assert_eq!(negotiate(true, false), RouteDecision::Kernel);
        assert_eq!(negotiate(false, false), RouteDecision::Unsupported);
    }

    #[test]
    fn every_failure_mode_falls_back_to_wasm_per_file() {
        for mode in [
            FailureMode::Defer,
            FailureMode::Timeout,
            FailureMode::ErrorTree,
            FailureMode::Utf16Reparse,
        ] {
            let decision = fallback_decision(mode);
            assert_eq!(decision.engine, ExtractionEngine::Wasm);
            assert_eq!(decision.mode, mode);
            assert!(decision.per_file);
            assert!(decision.batch_continues);
            assert!(!decision.silent);
        }
    }
}
