//! W-3.12: edge unique-identity index + unresolved-refs lifecycle.
//!
//! Two pure, deterministic mechanisms for the resolution / edge-minting path:
//!
//! 1. **`EdgeIdentityIndex`** — a unique-identity index keyed by
//!    `(source, target, kind, line, col)`. Minting the same identity twice
//!    (e.g. two passes over the same reference) does not mint a duplicate
//!    edge: `mint` returns `false` and the index is unchanged. The line / col
//!    are part of the identity *on purpose*: two distinct reference sites with
//!    the same `(source, target, kind)` but different positions are distinct
//!    edges and must not be collapsed.
//!
//! 2. **`UnresolvedRefLifecycle`** — a three-state lifecycle for an unresolved
//!    reference: `Pending → Resolved / Failed`, plus a `name_tail` retry: a
//!    qualified name that fails to resolve (`pkg.FuncX`) is retried with just
//!    the tail (`FuncX`) before the reference is parked as `Failed`.
//!
//! [`resolve_with_lifecycle`] wires the two together at the resolution layer,
//! where [`UnresolvedRef`] carries `line` / `col` (so the identity is
//! unambiguous — no two reference sites are ever collapsed).
//!
//! Honest boundary: the current parse-path extractors emit `CodeEdge`s *without*
//! line / col, so a positional edge-identity dedup on the *stored* edge path
//! is not possible without a schema change (not allowed under SCHEMA_CLOSED).
//! These mechanisms operate where the position is available (the resolution
//! layer); no edge-identity / unresolved-refs op is registered in the frozen
//! 291-op registry (SCHEMA_CLOSED), so this is a service-layer feature, not an
//! operation.

use std::collections::BTreeMap;
use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::resolution::{ReferenceKind, ResolutionContext, ResolvedRef, UnresolvedRef};

/// The unique identity of one edge: `(source, target, kind, line, col)`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct EdgeIdentity {
    /// The source symbol id.
    pub source: String,
    /// The target symbol id.
    pub target: String,
    /// The edge kind label (e.g. `calls`, `imports`).
    pub kind: String,
    /// The 1-based line of the reference site.
    pub line: usize,
    /// The 0-based column of the reference site.
    pub col: usize,
}

impl EdgeIdentity {
    /// Construct an identity.
    pub fn new(
        source: impl Into<String>,
        target: impl Into<String>,
        kind: impl Into<String>,
        line: usize,
        col: usize,
    ) -> Self {
        Self {
            source: source.into(),
            target: target.into(),
            kind: kind.into(),
            line,
            col,
        }
    }
}

/// A unique-identity index over edges. Minting an identity already present is a
/// no-op (returns `false`); minting a new identity is recorded (returns `true`).
#[derive(Debug, Clone, Default)]
pub struct EdgeIdentityIndex {
    set: BTreeSet<EdgeIdentity>,
}

impl EdgeIdentityIndex {
    /// Construct an empty index.
    pub fn new() -> Self {
        Self::default()
    }

    /// Mint an edge identity. Returns `true` when newly added, `false` when it
    /// was already present (a duplicate — not minted again).
    pub fn mint(&mut self, identity: &EdgeIdentity) -> bool {
        self.set.insert(identity.clone())
    }

    /// Whether an identity is present.
    pub fn contains(&self, identity: &EdgeIdentity) -> bool {
        self.set.contains(identity)
    }

    /// The number of unique identities.
    pub fn len(&self) -> usize {
        self.set.len()
    }

    /// Whether the index is empty.
    pub fn is_empty(&self) -> bool {
        self.set.is_empty()
    }

    /// Iterate the unique identities in deterministic (sorted) order.
    pub fn iter(&self) -> impl Iterator<Item = &EdgeIdentity> {
        self.set.iter()
    }
}

/// The three-state lifecycle of an unresolved reference.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum UnresolvedRefState {
    /// Waiting to be resolved.
    Pending,
    /// Bound to a target.
    Resolved {
        /// The target symbol id.
        target: String,
    },
    /// Could not be resolved (parked).
    Failed,
}

/// One unresolved reference tracked by the lifecycle.
#[derive(Debug, Clone)]
pub struct UnresolvedRefRecord {
    /// The current name (after a `name_tail` retry this is the tail).
    pub name: String,
    /// The name as written (the stable key component).
    pub original_name: String,
    /// The 1-based line of the reference site.
    pub line: usize,
    /// The 0-based column of the reference site.
    pub col: usize,
    /// The current state.
    pub state: UnresolvedRefState,
    /// The number of `name_tail` retries performed.
    pub retries: u32,
}

/// The stable key of a tracked reference.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct UnresolvedRefKey {
    /// The 1-based line.
    pub line: usize,
    /// The 0-based column.
    pub col: usize,
    /// The name as written.
    pub original_name: String,
}

/// The three-state lifecycle + `name_tail` retry for unresolved references.
#[derive(Debug, Clone, Default)]
pub struct UnresolvedRefLifecycle {
    records: BTreeMap<UnresolvedRefKey, UnresolvedRefRecord>,
}

/// The tail of a qualified name: the segment after the last `.` or `::`.
/// `None` for a bare name (nothing to retry).
pub fn name_tail(name: &str) -> Option<&str> {
    let dot = name.rfind('.');
    let colon = name.rfind("::");
    let (idx, len) = match (dot, colon) {
        (Some(d), Some(c)) if d >= c => (d, 1),
        (Some(_), Some(c)) => (c, 2),
        (Some(d), None) => (d, 1),
        (None, Some(c)) => (c, 2),
        (None, None) => return None,
    };
    let tail = &name[idx + len..];
    if tail.is_empty() {
        None
    } else {
        Some(tail)
    }
}

impl UnresolvedRefLifecycle {
    /// Construct an empty lifecycle.
    pub fn new() -> Self {
        Self::default()
    }

    fn key(line: usize, col: usize, original_name: &str) -> UnresolvedRefKey {
        UnresolvedRefKey {
            line,
            col,
            original_name: original_name.to_string(),
        }
    }

    /// Track a reference (idempotent): create it `Pending` if absent. Returns the
    /// stable key.
    pub fn track(
        &mut self,
        _from_node_id: &str,
        name: &str,
        line: usize,
        col: usize,
    ) -> UnresolvedRefKey {
        let key = Self::key(line, col, name);
        self.records
            .entry(key.clone())
            .or_insert(UnresolvedRefRecord {
                name: name.to_string(),
                original_name: name.to_string(),
                line,
                col,
                state: UnresolvedRefState::Pending,
                retries: 0,
            });
        key
    }

    /// Mark a tracked reference as resolved to `target`.
    pub fn mark_resolved(&mut self, key: &UnresolvedRefKey, target: &str) {
        if let Some(record) = self.records.get_mut(key) {
            record.state = UnresolvedRefState::Resolved {
                target: target.to_string(),
            };
        }
    }

    /// Mark a tracked reference as failed (parked).
    pub fn mark_failed(&mut self, key: &UnresolvedRefKey) {
        if let Some(record) = self.records.get_mut(key) {
            record.state = UnresolvedRefState::Failed;
        }
    }

    /// Read a tracked reference's state.
    pub fn state_of(&self, key: &UnresolvedRefKey) -> Option<&UnresolvedRefState> {
        self.records.get(key).map(|record| &record.state)
    }

    /// Attempt a `name_tail` retry: for a non-resolved reference whose name is
    /// qualified, reset it to `Pending` with the tail name, increment the retry
    /// count, and return the new (tail) name to re-resolve with. `None` when the
    /// reference is resolved or the name is bare (nothing to retry).
    pub fn name_tail_retry(&mut self, key: &UnresolvedRefKey) -> Option<String> {
        let record = self.records.get_mut(key)?;
        if matches!(record.state, UnresolvedRefState::Resolved { .. }) {
            return None;
        }
        let current = record.name.clone();
        let tail = name_tail(&current)?;
        record.name = tail.to_string();
        record.state = UnresolvedRefState::Pending;
        record.retries += 1;
        Some(tail.to_string())
    }

    /// The (pending, resolved, failed) counts.
    pub fn counts(&self) -> (usize, usize, usize) {
        let mut pending = 0;
        let mut resolved = 0;
        let mut failed = 0;
        for record in self.records.values() {
            match record.state {
                UnresolvedRefState::Pending => pending += 1,
                UnresolvedRefState::Resolved { .. } => resolved += 1,
                UnresolvedRefState::Failed => failed += 1,
            }
        }
        (pending, resolved, failed)
    }
}

/// Drive the lifecycle + identity index over a set of unresolved references: for
/// each reference, track it, resolve it (falling back to a `name_tail` retry on
/// a miss), mark it `Resolved` (minting the edge identity) or `Failed`. Returns
/// each reference's key and resolution outcome. Deterministic.
pub fn resolve_with_lifecycle(
    refs: &[UnresolvedRef],
    ctx: &ResolutionContext,
    lifecycle: &mut UnresolvedRefLifecycle,
    identity: &mut EdgeIdentityIndex,
) -> Vec<(UnresolvedRefKey, Option<ResolvedRef>)> {
    refs.iter()
        .map(|ref_| {
            let key = lifecycle.track(
                &ref_.from_node_id,
                &ref_.reference_name,
                ref_.line,
                ref_.column,
            );
            let mut resolved = crate::resolution::resolve_ref(ref_, ctx);
            if resolved.is_none() {
                if let Some(tail) = lifecycle.name_tail_retry(&key) {
                    let retry = UnresolvedRef {
                        reference_name: tail,
                        ..ref_.clone()
                    };
                    resolved = crate::resolution::resolve_ref(&retry, ctx);
                }
            }
            match &resolved {
                Some(outcome) => {
                    lifecycle.mark_resolved(&key, &outcome.target_node_id);
                    identity.mint(&EdgeIdentity::new(
                        &ref_.from_node_id,
                        &outcome.target_node_id,
                        kind_label(ref_.reference_kind),
                        ref_.line,
                        ref_.column,
                    ));
                }
                None => lifecycle.mark_failed(&key),
            }
            (key, resolved)
        })
        .collect()
}

/// The edge-kind label for a [`ReferenceKind`].
pub fn kind_label(kind: ReferenceKind) -> &'static str {
    match kind {
        ReferenceKind::Calls => "calls",
        ReferenceKind::Imports => "imports",
        ReferenceKind::Extends => "extends",
        ReferenceKind::Implements => "implements",
        ReferenceKind::References => "references",
        ReferenceKind::FunctionRef => "function_ref",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ident(source: &str, target: &str, kind: &str, line: usize, col: usize) -> EdgeIdentity {
        EdgeIdentity::new(source, target, kind, line, col)
    }

    #[test]
    fn two_pass_does_not_mint_duplicate_edges() {
        let mut index = EdgeIdentityIndex::new();
        let batch = [
            ident("a", "b", "calls", 10, 1),
            ident("a", "c", "imports", 11, 0),
            ident("d", "b", "calls", 12, 5),
        ];
        // First pass: all new.
        for identity in &batch {
            assert!(index.mint(identity));
        }
        assert_eq!(index.len(), 3);
        // Second pass: the same identities are duplicates — none minted again.
        for identity in &batch {
            assert!(!index.mint(identity));
        }
        assert_eq!(index.len(), 3, "a second pass must not mint duplicates");
        assert!(index.contains(&batch[0]));
    }

    #[test]
    fn two_edges_differing_only_in_position_are_distinct() {
        let mut index = EdgeIdentityIndex::new();
        // Same (source, target, kind), different line/col → two distinct edges.
        assert!(index.mint(&ident("a", "b", "calls", 10, 1)));
        assert!(index.mint(&ident("a", "b", "calls", 11, 1)));
        assert_eq!(index.len(), 2, "distinct positions must not be collapsed");
    }

    #[test]
    fn name_tail_strips_the_qualified_name() {
        assert_eq!(name_tail("pkg.FuncX"), Some("FuncX"));
        assert_eq!(name_tail("a::b::C"), Some("C"));
        assert_eq!(
            name_tail("x\\y\\Z"),
            None,
            "a backslash is not a retry separator"
        );
        assert_eq!(name_tail("Bare"), None);
        assert_eq!(name_tail("pkg."), None, "an empty tail is not a retry");
    }

    #[test]
    fn the_lifecycle_is_three_state() {
        let mut lifecycle = UnresolvedRefLifecycle::new();
        let pending_key = lifecycle.track("n1", "pkg.P", 1, 0);
        assert_eq!(
            lifecycle.state_of(&pending_key),
            Some(&UnresolvedRefState::Pending)
        );
        // Resolved.
        lifecycle.mark_resolved(&pending_key, "target-p");
        assert_eq!(
            lifecycle.state_of(&pending_key),
            Some(&UnresolvedRefState::Resolved {
                target: "target-p".to_string()
            })
        );
        // Failed.
        let failed_key = lifecycle.track("n2", "pkg.Q", 2, 0);
        lifecycle.mark_failed(&failed_key);
        assert_eq!(
            lifecycle.state_of(&failed_key),
            Some(&UnresolvedRefState::Failed)
        );
        let (pending, resolved, failed) = lifecycle.counts();
        assert_eq!((pending, resolved, failed), (0, 1, 1));
    }

    #[test]
    fn a_name_tail_retry_resets_to_pending_with_the_tail_name() {
        let mut lifecycle = UnresolvedRefLifecycle::new();
        let key = lifecycle.track("n1", "pkg.FuncX", 1, 0);
        // A qualified name retries to the tail.
        let tail = lifecycle
            .name_tail_retry(&key)
            .expect("a qualified name has a tail");
        assert_eq!(tail, "FuncX");
        assert_eq!(lifecycle.state_of(&key), Some(&UnresolvedRefState::Pending));
        let record = &lifecycle.records[&key];
        assert_eq!(record.name, "FuncX");
        assert_eq!(record.retries, 1);
        // A bare name has nothing to retry.
        let bare_key = lifecycle.track("n2", "Bare", 2, 0);
        assert!(lifecycle.name_tail_retry(&bare_key).is_none());
        // A resolved reference does not retry.
        let resolved_key = lifecycle.track("n3", "pkg.R", 3, 0);
        lifecycle.mark_resolved(&resolved_key, "target-r");
        assert!(lifecycle.name_tail_retry(&resolved_key).is_none());
    }

    fn go_ctx() -> ResolutionContext {
        ResolutionContext {
            symbols: vec![crate::resolution::SymbolNode {
                id: "pkg::FuncX".to_string(),
                name: "FuncX".to_string(),
                qualified_name: "pkg::FuncX".to_string(),
                is_exported: true,
                is_method: false,
                file_path: "pkg/funcx.go".to_string(),
                package_dir: "pkg".to_string(),
            }],
            imports: vec![crate::resolution::ImportBinding {
                local_name: "pkg".to_string(),
                package_name: "pkg".to_string(),
                source_path: "mod/pkg".to_string(),
                package_dir: "pkg".to_string(),
            }],
            local_bindings: Vec::new(),
        }
    }

    fn go_ref(name: &str) -> UnresolvedRef {
        UnresolvedRef {
            from_node_id: "caller".to_string(),
            reference_name: name.to_string(),
            reference_kind: ReferenceKind::Calls,
            line: 1,
            column: 0,
            file_path: "main.go".to_string(),
            package_dir: ".".to_string(),
            language: "go".to_string(),
        }
    }

    #[test]
    fn resolve_with_lifecycle_drives_the_lifecycle_and_the_index() {
        let ctx = go_ctx();
        let mut lifecycle = UnresolvedRefLifecycle::new();
        let mut identity = EdgeIdentityIndex::new();
        // `pkg.FuncX` resolves (the import binding is not shadowed and the
        // target is a unique exported non-method in the package dir).
        let outcome =
            resolve_with_lifecycle(&[go_ref("pkg.FuncX")], &ctx, &mut lifecycle, &mut identity);
        assert_eq!(outcome.len(), 1);
        assert!(outcome[0].1.is_some(), "the qualified name resolves");
        assert_eq!(
            lifecycle.state_of(&outcome[0].0),
            Some(&UnresolvedRefState::Resolved {
                target: "pkg::FuncX".to_string()
            })
        );
        assert_eq!(identity.len(), 1, "one edge identity is minted");
        // A second pass over the same reference mints no duplicate.
        let _ = resolve_with_lifecycle(&[go_ref("pkg.FuncX")], &ctx, &mut lifecycle, &mut identity);
        assert_eq!(
            identity.len(),
            1,
            "a second pass must not mint a duplicate edge"
        );
    }

    #[test]
    fn a_qualified_name_falls_back_to_the_tail_before_parking() {
        let ctx = go_ctx();
        let mut lifecycle = UnresolvedRefLifecycle::new();
        let mut identity = EdgeIdentityIndex::new();
        // `unknown.FuncX` misses (no import binding for `unknown`); the tail
        // `FuncX` is a bare name with no import binding → parked as Failed.
        let outcome = resolve_with_lifecycle(
            &[go_ref("unknown.FuncX")],
            &ctx,
            &mut lifecycle,
            &mut identity,
        );
        assert_eq!(outcome.len(), 1);
        assert!(outcome[0].1.is_none());
        assert_eq!(
            lifecycle.state_of(&outcome[0].0),
            Some(&UnresolvedRefState::Failed)
        );
        assert_eq!(identity.len(), 0, "a parked reference mints no edge");
        // The retry was attempted (retries = 1) and the name is now the tail.
        let record = &lifecycle.records[&outcome[0].0];
        assert_eq!(record.retries, 1);
        assert_eq!(record.name, "FuncX");
    }
}
