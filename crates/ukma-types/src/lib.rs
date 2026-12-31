//! ukma-types — Shared domain-neutral value types (Ref, Span, Evidence, Hash, Page, Job, ValidityVector)
//! plus the one lock-recovery policy the workspace shares ([`lock`]).
//!
//! **STATUS: deliberately small.** No domain behaviour is implemented here, and
//! this is a *documented decision* rather than an open gap: the crate hosts
//! exactly one domain-neutral value type (`Page<T>`) and one behaviour — the
//! poisoned-lock policy (OP-A1, `crates/ukma-types/src/lock.rs`) — and the
//! same-named value types stay in their owning domain crates for the reasons
//! below.
//!
//! **Why the same-named value types are not unified here (deliberate, 2025):**
//! an audit of the `Ref` / `Evidence` / `Page<T>` / `Span` / `ValidityVector`
//! definitions across the domain crates showed they are **intentional
//! layering, not accidental duplication**:
//! - the *wire-contract* form lives in `ukma-contracts` (e.g. `phase2::
//!   ValidityVector` is a 3-field wire shape), while the *domain* forms carry
//!   richer, domain-specific fields (e.g. `traceability-engine::domain::
//!   ValidityVector` is 7-field; `memory-domain::Ref.kind` is a typed
//!   `MemoryKind` whereas `traceability-engine::Ref.kind` is a `String`);
//! - the `Ref` / `Evidence` pairs carry **different field sets and different
//!   wire renames** (`MemoryEvidence` vs `TraceabilityEvidence`) — unifying
//!   them would change the wire contract (the `ukma-contract-check` gate);
//! - the `Page<T>` / `Span` *struct shapes* are identical, but their methods
//!   (`of()`, `validate()`, `new()`) are bound to each domain's own
//!   request/error types, and the `Eq` derive diverges (2 of 4 domains), and
//!   the `schemars` derive is gated behind the per-crate `schema` feature —
//!   moving them here would require `schemars` as an optional dep plus
//!   feature-forwarding in every consuming crate.
//!
//! A "wrong edge is worse than a missing one": unifying those domain-bound
//! types would break the wire contract or invert crate dependency direction for
//! modest benefit, so they intentionally remain in their owning crates. This
//! crate hosts the one type that genuinely *is* domain-neutral — [`Page`] —
//! shared by code-intelligence, document-intelligence, memory-domain and
//! traceability-engine; their cursor/limit page builders stay local because
//! the orphan rule forbids inherent methods on a foreign type. This is
//! reported, not silently degraded (ADR-022, ADR-038).
//!
//! Normative source: `docs/UKMA_v0.2.0_Full_Spec.md` §5, §31.3.
//!
//! Constraints that apply to this crate from day one:
//! - MUST NOT depend on any database SDK or vendor backend crate (ADR-021).
//! - MUST NOT define a second public API registry or error enum (ADR-034, ADR-035).
//! - Capability gaps MUST be reported, never silently degraded (ADR-022, ADR-038).

use serde::{Deserialize, Serialize};

pub mod lock;

// Canonical shared definition: the four domain crates (code-intelligence,
// document-intelligence, memory-domain, traceability-engine) re-export this
// type, so the public paths (e.g. `memory_domain::domain::views::Page`) are
// unchanged. The `of()`-style page builders are domain-bound — each validates
// against its own `PageRequest` and fails with its own error type — and
// therefore live locally in each crate (the orphan rule forbids inherent
// methods on a foreign type). The wire schema inlines this type per parent
// operation, so the field doc text below is part of the wire contract
// (regenerate with `cargo run -p ukma-wire-schema`).
/// One page of results.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Page<T> {
    /// Items.
    pub items: Vec<T>,
    /// Cursor for the next page.
    pub next_cursor: Option<String>,
}
