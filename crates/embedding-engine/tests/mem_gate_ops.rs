//! W-3.18 acceptance — memory-pressure degradation: four-state goldens
//! (normal / zero-byte probe / insufficient / bypass) plus the
//! `EMBED_LOW_MEM_MB = 1536` halved-batch rule for the embed loop.

use embedding_engine::{
    embed_batch_size, gate_decision, GateDecision, EMBED_LOW_MEM_BYTES, EMBED_LOW_MEM_MB,
    MODEL_MIN_FREE_BYTES,
};

fn with_model(halve: bool) -> GateDecision {
    GateDecision::WithModel { halve_batch: halve }
}

#[test]
fn the_normal_state_loads_the_model_with_a_full_batch() {
    // At or above 1536 MiB the model loads with the full batch.
    assert_eq!(gate_decision(EMBED_LOW_MEM_BYTES, false), with_model(false));
    assert_eq!(
        gate_decision(EMBED_LOW_MEM_BYTES * 16, false),
        with_model(false)
    );
    assert_eq!(
        embed_batch_size(64, gate_decision(EMBED_LOW_MEM_BYTES, false)),
        64
    );
}

#[test]
fn a_zero_byte_probe_is_proceed_detection_failed() {
    // A probe reporting zero free bytes cannot be trusted: detection fails,
    // even when the caller asked to skip the memory check.
    assert_eq!(
        gate_decision(0, false),
        GateDecision::ProceedDetectionFailed
    );
    assert_eq!(gate_decision(0, true), GateDecision::ProceedDetectionFailed);
}

#[test]
fn insufficient_memory_degrades_to_graph_only() {
    // Any positive amount below the ~1.5 GB gate degrades to graph-only.
    assert_eq!(gate_decision(1, false), GateDecision::GraphOnly);
    assert_eq!(
        gate_decision(MODEL_MIN_FREE_BYTES - 1, false),
        GateDecision::GraphOnly
    );
    // No batch is run in graph-only mode.
    assert_eq!(embed_batch_size(64, GateDecision::GraphOnly), 64);
}

#[test]
fn the_skip_env_var_is_the_bypass() {
    // `CODEGRAPH_SKIP_MEMORY_CHECK` (modelled here as `skip = true`) loads
    // the model even far under the gate.
    assert_eq!(gate_decision(1, true), with_model(true));
    // ...and at or above the low-mem threshold the batch is full.
    assert_eq!(gate_decision(EMBED_LOW_MEM_BYTES, true), with_model(false));
}

#[test]
fn below_1536mb_the_embed_batch_is_halved() {
    // The gate value (1.5 GB) is below 1536 MiB: the model loads, the
    // embed loop halves its batch.
    assert_eq!(gate_decision(MODEL_MIN_FREE_BYTES, false), with_model(true));
    assert_eq!(
        embed_batch_size(64, gate_decision(MODEL_MIN_FREE_BYTES, false)),
        32
    );
    // Just under the 1536 MiB threshold: halved.
    assert_eq!(
        gate_decision(EMBED_LOW_MEM_BYTES - 1, false),
        with_model(true)
    );
    // The halved batch is clamped to at least 1.
    assert_eq!(
        embed_batch_size(1, gate_decision(MODEL_MIN_FREE_BYTES, false)),
        1
    );
    // The low-mem threshold is 1536 MiB as the plan names it.
    assert_eq!(EMBED_LOW_MEM_MB * 1024 * 1024, EMBED_LOW_MEM_BYTES);
}
