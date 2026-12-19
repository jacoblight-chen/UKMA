//! ukma-bot — Phase 10 S10-S06 (ADR-082, ADR-076, ADR-072, ADR-065).
//!
//! A chat harness + an agent-evolution loop — **not** an autonomous
//! multi-step agent (INV-13): each turn is exactly one context assembly
//! plus one LLM call through the intelligence-core LLM port.
//!
//! The bot is a client of the published envelope (ADR-076): it dispatches
//! `api_version` / `operation` / `context` / `input` through the same
//! gateway the CLI, the MCP server and the REST server use, and it
//! composes only existing memory/code operations — it adds no new public
//! operations.
//!
//! Offline (the LLM provider reports itself unavailable), chat degrades to
//! a retrieval-only reply with an explicit marker — never a silent
//! degrade. Every reply and every evolution report carries the mandatory
//! disclosure block (the `tools/memory-eval` form) that names the reader
//! model (its id) or its absence, and what is and is not measured.
//!
//! The ADR-082 evolution chain (every step is an existing published
//! operation; nothing is promoted without a review decision):
//!
//! ```text
//! memory.session_commit
//!   -> extraction through the LLM port (memory-extraction ReactExtractor)
//!   -> memory.extract            (inert proposals, reviewable, ADR-065)
//!   -> memory.review_extraction  (accept -> promote; revertible, memory.forget)
//!   -> memory.register_procedure_candidate
//!   -> memory.record_procedure_outcome  (trials while candidate, S27.2)
//!   -> memory.review_procedure          (Activate; the consolidation gate)
//!   -> memory.skill_register + memory.rule_compile (ADR-072 artefact chain)
//! ```

pub mod bot;
pub mod evolution;

pub use bot::{
    Bot, BotError, BotReply, ChatOptions, CodeContextSpec, CodeStatus, EnvelopeClient, Turn, Via,
};
pub use evolution::{evolve, EvolutionReport, EvolveOptions, ProcedureSpec, Review};
