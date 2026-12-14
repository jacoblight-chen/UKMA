//! W-3.12 goldens — edge unique-identity index + unresolved-refs lifecycle.
//!
//! Honest boundary: the current parse-path extractors emit `CodeEdge`s without
//! line / col, so a positional edge-identity dedup on the *stored* edge path is
//! not possible without a schema change (not allowed under SCHEMA_CLOSED).
//! These goldens exercise the public API: the `EdgeIdentityIndex` (keyed by
//! `(source, target, kind, line, col)` — a two pass mints no duplicate, and two
//! edges differing only in position are distinct) and the `UnresolvedRefLifecycle`
//! (`Pending → Resolved / Failed`, with a `name_tail` retry), wired together by
//! `resolve_with_lifecycle` at the resolution layer where references carry
//! `line` / `col`. No edge-identity / unresolved-refs op is registered in the
//! frozen 291-op registry (SCHEMA_CLOSED), so this is a service-layer feature.

use code_intelligence::resolution::{
    ImportBinding, ReferenceKind, ResolutionContext, SymbolNode, UnresolvedRef,
};
use code_intelligence::{
    name_tail, resolve_with_lifecycle, EdgeIdentity, EdgeIdentityIndex, UnresolvedRefLifecycle,
    UnresolvedRefState,
};

/// A `ResolutionContext` with one exported Go function and its import binding.
fn go_ctx() -> ResolutionContext {
    ResolutionContext {
        symbols: vec![SymbolNode {
            id: "pkg::FuncX".to_string(),
            name: "FuncX".to_string(),
            qualified_name: "pkg::FuncX".to_string(),
            is_exported: true,
            is_method: false,
            file_path: "pkg/funcx.go".to_string(),
            package_dir: "pkg".to_string(),
        }],
        imports: vec![ImportBinding {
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

fn ident(source: &str, target: &str, kind: &str, line: usize, col: usize) -> EdgeIdentity {
    EdgeIdentity::new(source, target, kind, line, col)
}

#[test]
fn two_pass_scan_mints_no_duplicate_edges() {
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
        assert!(
            !index.mint(identity),
            "a second pass must not mint a duplicate"
        );
    }
    assert_eq!(index.len(), 3);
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
fn the_lifecycle_is_three_state() {
    let mut lifecycle = UnresolvedRefLifecycle::new();
    let pending_key = lifecycle.track("n1", "pkg.P", 1, 0);
    assert_eq!(
        lifecycle.state_of(&pending_key),
        Some(&UnresolvedRefState::Pending)
    );
    lifecycle.mark_resolved(&pending_key, "target-p");
    assert_eq!(
        lifecycle.state_of(&pending_key),
        Some(&UnresolvedRefState::Resolved {
            target: "target-p".to_string()
        })
    );
    let failed_key = lifecycle.track("n2", "pkg.Q", 2, 0);
    lifecycle.mark_failed(&failed_key);
    assert_eq!(
        lifecycle.state_of(&failed_key),
        Some(&UnresolvedRefState::Failed)
    );
    assert_eq!(lifecycle.counts(), (0, 1, 1));
}

#[test]
fn a_name_tail_retry_resets_to_pending_with_the_tail_name() {
    let mut lifecycle = UnresolvedRefLifecycle::new();
    let key = lifecycle.track("n1", "pkg.FuncX", 1, 0);
    let tail = lifecycle
        .name_tail_retry(&key)
        .expect("a qualified name has a tail");
    assert_eq!(tail, "FuncX");
    assert_eq!(lifecycle.state_of(&key), Some(&UnresolvedRefState::Pending));
    // A bare name has nothing to retry.
    let bare_key = lifecycle.track("n2", "Bare", 2, 0);
    assert!(lifecycle.name_tail_retry(&bare_key).is_none());
    // A resolved reference does not retry.
    let resolved_key = lifecycle.track("n3", "pkg.R", 3, 0);
    lifecycle.mark_resolved(&resolved_key, "target-r");
    assert!(lifecycle.name_tail_retry(&resolved_key).is_none());
}

#[test]
fn name_tail_strips_the_qualified_name() {
    assert_eq!(name_tail("pkg.FuncX"), Some("FuncX"));
    assert_eq!(name_tail("a::b::C"), Some("C"));
    assert_eq!(name_tail("Bare"), None);
    assert_eq!(name_tail("pkg."), None, "an empty tail is not a retry");
}

#[test]
fn resolve_with_lifecycle_drives_the_lifecycle_and_the_index() {
    let ctx = go_ctx();
    let mut lifecycle = UnresolvedRefLifecycle::new();
    let mut identity = EdgeIdentityIndex::new();
    // `pkg.FuncX` resolves (the import binding is not shadowed and the target is
    // a unique exported non-method in the package dir).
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
    // `unknown.FuncX` misses (no import binding for `unknown`); the tail `FuncX`
    // is a bare name with no import binding → parked as Failed.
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
}
