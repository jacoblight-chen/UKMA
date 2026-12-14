//! ukma-bench — the reproducible workload harness (FM-010) plus the P7
//! benchmark acceptance policies (LoCoMo / tau2 / RAG).
//!
//! The workload harness (the `ukma-bench` binary) measures what the
//! deployment does through the public API. The acceptance modules
//! (W-7.1 / W-7.2 / W-7.3) pin the benchmark acceptance contracts —
//! the pipeline order, the *recorded* per-framework / per-suite
//! baselines, the default harness parameters, and the metric set —
//! with an honest boundary: a full run requires a live LLM provider
//! and the published dataset (external, non-deterministic), so the
//! harness + the recorded baseline is the deliverable, not a live run.

pub mod locomo_acceptance;
pub mod rag_acceptance;
pub mod tau2_acceptance;
