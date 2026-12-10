//! intelligence-core — Shared core orchestration across Graph/Retrieval/Indexing/Embedding/Context ports.
//!
//! Normative source: `docs/UKMA_v0.2.0_Full_Spec.md` §3, §7.
//!
//! Constraints that apply to this crate from day one:
//! - MUST NOT depend on any database SDK or vendor backend crate (ADR-021).
//! - MUST NOT define a second public API registry or error enum (ADR-034, ADR-035).
//! - Capability gaps MUST be reported, never silently degraded (ADR-022, ADR-038).
//!
//! This crate is **port-only** (ADR-065): it carries cross-domain traits and
//! utilities and must not depend on a domain crate. Memory extraction lives in
//! `memory-extraction`, which is layered above `memory-domain` and depends on
//! this crate for the `LlmProvider` port.

pub mod agent_hook;
pub mod llm_provider;
pub mod structured_log;
pub mod vlm_provider;
