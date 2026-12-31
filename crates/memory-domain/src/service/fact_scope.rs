//! Scope-bounded fact access (RM-B3).
//!
//! Every fact id carries its tenant/project (`fact:{tenant}:{project}:{n}`),
//! so a lookup that filters on that prefix answers "absent" for a fact of
//! another scope — the same answer as an id that does not exist. A child
//! module may read its parent's private names, so `ServiceState`,
//! `RequestContext` and `MemoryError` come in through `super::*`.

use super::*;

/// The id prefix every fact of one tenant/project carries.
pub(crate) fn fact_scope_marker(ctx: &RequestContext) -> String {
    format!("fact:{}:{}:", ctx.scope.tenant_id, ctx.scope.project_id)
}

/// A fact by id, scoped to the caller's tenant/project.
///
/// A fact of another scope is `NOT_FOUND` — never fetched, so no field of it
/// (subject, confidence, verification state) can leak through a verdict.
pub(crate) fn scoped_fact<'a>(
    state: &'a ServiceState,
    ctx: &RequestContext,
    id: &str,
) -> Result<&'a crate::facts::SemanticFact> {
    let marker = fact_scope_marker(ctx);
    state
        .facts
        .get(id)
        .filter(|fact| fact.id.starts_with(&marker))
        .ok_or_else(|| MemoryError::NotFound {
            resource: format!("fact {id}"),
        })
}

/// Every fact of the caller's scope (never another tenant's).
pub(crate) fn scoped_facts<'a>(
    state: &'a ServiceState,
    ctx: &RequestContext,
) -> Vec<&'a crate::facts::SemanticFact> {
    let marker = fact_scope_marker(ctx);
    state
        .facts
        .values()
        .filter(|fact| fact.id.starts_with(&marker))
        .collect()
}
