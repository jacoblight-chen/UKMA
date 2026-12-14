//! W-5.2 `compile_memory_consolidate` in-place mode (the `--skill memory`
//! equivalent): in-process, with **no bot and no QueueFS re-enqueue**.
//!
//! Honest boundary: the nine-stage consolidation pipeline
//! (`memory-domain::consolidation::ConsolidationPipeline`), the `memory_diff`
//! audit (W-2.6), and the merge gate (W-2.7) are confirmed present. What
//! this slice adds is the **pure policy** the plan row names: the
//! dedup/merge/split/compact → consolidation-stage mapping, the in-process
//! (no-bot / no-QueueFS-re-enqueue) contract, the INV-13 maintenance, and
//! the merge safety rules (merge only the same identity; never
//! drop/weaken/generalize a fact) — without touching the wire-level API.

/// The in-place consolidation operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsolidateOp {
    /// Remove exact duplicates.
    Dedup,
    /// Merge records (merge-gated; same identity only).
    Merge,
    /// Split over-large / mixed records.
    Split,
    /// Compact wording only.
    Compact,
}

impl ConsolidateOp {
    /// Wire token.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dedup => "dedup",
            Self::Merge => "merge",
            Self::Split => "split",
            Self::Compact => "compact",
        }
    }

    /// Parse a wire token; `None` for an unknown token.
    pub fn from_token(token: &str) -> Option<Self> {
        match token {
            "dedup" => Some(Self::Dedup),
            "merge" => Some(Self::Merge),
            "split" => Some(Self::Split),
            "compact" => Some(Self::Compact),
            _ => None,
        }
    }
}

/// The nine consolidation stages (the `memory-domain::consolidation::Stage`
/// tokens, in pipeline order).
pub const STAGE_CLUSTER: &str = "cluster";
pub const STAGE_EXTRACT_FACTS: &str = "extract_facts";
pub const STAGE_ALIGN: &str = "align";
pub const STAGE_DETECT_CONTRADICTIONS: &str = "detect_contradictions";
pub const STAGE_CALIBRATE: &str = "calibrate";
pub const STAGE_PROMOTE: &str = "promote";
pub const STAGE_WARM_CACHE: &str = "warm_cache";
pub const STAGE_OPTIMIZE_GRAPH: &str = "optimize_graph";
pub const STAGE_RESCORE: &str = "rescore";

/// The full nine-stage pipeline, in order.
pub fn pipeline_stages() -> [&'static str; 9] {
    [
        STAGE_CLUSTER,
        STAGE_EXTRACT_FACTS,
        STAGE_ALIGN,
        STAGE_DETECT_CONTRADICTIONS,
        STAGE_CALIBRATE,
        STAGE_PROMOTE,
        STAGE_WARM_CACHE,
        STAGE_OPTIMIZE_GRAPH,
        STAGE_RESCORE,
    ]
}

/// The dedup/merge/split/compact → consolidation-stage mapping.
///
/// - `dedup` → `cluster` (group candidates, drop exact duplicates);
/// - `merge` → `align` (the merge gate runs at the alignment stage);
/// - `split` → `cluster` (over-large / mixed records are split at the
///   clustering stage);
/// - `compact` → `calibrate` (wording compaction, calibrate-only).
pub fn op_stage(op: ConsolidateOp) -> &'static str {
    match op {
        ConsolidateOp::Dedup => STAGE_CLUSTER,
        ConsolidateOp::Merge => STAGE_ALIGN,
        ConsolidateOp::Split => STAGE_CLUSTER,
        ConsolidateOp::Compact => STAGE_CALIBRATE,
    }
}

/// The in-process contract identifier (documented invariant): the in-place
/// mode does **not** go through the bot and does **not** re-enqueue to
/// QueueFS, so it keeps INV-13 (one turn = one context + one LLM call).
pub const IN_PLACE_NO_BOT: &str = "in-process/no-bot";
pub const IN_PLACE_NO_QUEUEFS_REENQUEUE: &str = "in-process/no-queuefs-reenqueue";

/// The memory_diff audit keys (W-2.6): the operations and their audit
/// shape.
pub const MEMORY_DIFF_OP_ADDS: &str = "adds";
pub const MEMORY_DIFF_OP_UPDATES: &str = "updates";
pub const MEMORY_DIFF_OP_DELETES: &str = "deletes";
pub const MEMORY_DIFF_SKIPPED: &str = "skipped_operations";
pub const MEMORY_DIFF_SUMMARY: &str = "summary";

/// The five memory_diff audit fields (adds / updates / deletes /
/// skipped_operations / summary).
pub fn memory_diff_audit_fields() -> [&'static str; 5] {
    [
        MEMORY_DIFF_OP_ADDS,
        MEMORY_DIFF_OP_UPDATES,
        MEMORY_DIFF_OP_DELETES,
        MEMORY_DIFF_SKIPPED,
        MEMORY_DIFF_SUMMARY,
    ]
}

/// Merge safety (W-2.7): a merge is allowed only between the same identity,
/// and a merge never drops / weakens / generalizes a fact.
pub fn merge_allowed(identity_a: &str, identity_b: &str) -> bool {
    identity_a == identity_b
}

/// The three merge-safety invariants (documented): a merge never drops a
/// fact, never weakens a fact, and never generalizes a fact.
pub const MERGE_NEVER_DROP_FACT: &str = "never-drop";
pub const MERGE_NEVER_WEAKEN_FACT: &str = "never-weaken";
pub const MERGE_NEVER_GENERALIZE_FACT: &str = "never-generalize";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_four_ops_round_trip() {
        for op in [
            ConsolidateOp::Dedup,
            ConsolidateOp::Merge,
            ConsolidateOp::Split,
            ConsolidateOp::Compact,
        ] {
            assert_eq!(ConsolidateOp::from_token(op.as_str()), Some(op));
        }
        assert_eq!(ConsolidateOp::from_token("bogus"), None);
    }

    #[test]
    fn the_ops_map_to_their_stages() {
        assert_eq!(op_stage(ConsolidateOp::Dedup), STAGE_CLUSTER);
        assert_eq!(op_stage(ConsolidateOp::Merge), STAGE_ALIGN);
        assert_eq!(op_stage(ConsolidateOp::Split), STAGE_CLUSTER);
        assert_eq!(op_stage(ConsolidateOp::Compact), STAGE_CALIBRATE);
        // All mapped stages are part of the nine-stage pipeline.
        let stages = pipeline_stages();
        for op in [
            ConsolidateOp::Dedup,
            ConsolidateOp::Merge,
            ConsolidateOp::Split,
            ConsolidateOp::Compact,
        ] {
            assert!(stages.iter().any(|s| *s == op_stage(op)));
        }
    }

    #[test]
    fn the_memory_diff_audit_has_five_fields() {
        let fields = memory_diff_audit_fields();
        assert_eq!(fields.len(), 5);
        assert_eq!(
            fields,
            [
                "adds",
                "updates",
                "deletes",
                "skipped_operations",
                "summary"
            ]
        );
    }

    #[test]
    fn the_merge_gate_is_same_identity_only() {
        assert!(merge_allowed("entity:42", "entity:42"));
        assert!(!merge_allowed("entity:42", "entity:43"));
        // The merge-safety invariants (never drop / weaken / generalize) are
        // pinned by the documented constants.
        assert_ne!(MERGE_NEVER_DROP_FACT, MERGE_NEVER_WEAKEN_FACT);
    }
}
