//! P0 (gap closure) — language-agnostic resolution spec framework.
//!
//! The B5/A-r1 engine (resolution.rs) originally hard-coded Go and Rust as
//! separate matchers. This module generalizes the per-language "spec" into a
//! trait so that each of the 38 registry languages can declare:
//!   - its module/package model (how a written import path maps to a package dir),
//!   - its import binding syntax,
//!   - its qualified-name syntax + separator,
//!   - its visibility/export rules,
//!   - whether it is fully static (a miss is a miss, no generic fallback).
//!
//! The core evidence-rule machinery (confidence lines, negative gates,
//! uniqueness) stays in resolution.rs; the spec only supplies the *shape* of
//! references and how to map them to package directories. A language whose
//! dispatch is dynamic (lua, perl, r, bash, javascript-without-types) does NOT
//! implement a static spec and is honestly recorded as not statically
//! resolvable (GC-D1); a query/config language (sql, graphql, proto, ...) is
//! out of scope for call resolution (GC-D2).
//!
//! Design invariant preserved from the original engine: **a wrong edge is worse
//! than a missing one** — every matcher either commits to exactly one target at
//! confidence >= 0.9 (static_exact) or parks (None).

pub mod registry;

use crate::resolution::{ImportBinding, ResolutionContext, ResolvedBy, UnresolvedRef};

/// How a language's cross-module references are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefShape {
    /// `pkg.name` — a dot-separated qualifier (Go, Java, C#, Python dotted, ...).
    DotQualified,
    /// `a::b::name` — a `::`-separated module path (Rust, C++-like).
    ColonQualified,
    /// `x\y\Z` — a backslash-separated namespace (PHP, PowerShell).
    BackslashQualified,
    /// `X::Y#method` / `X::Y.method` — Ruby-style class/method.
    HashQualified,
}

/// The per-language resolution spec: the reference shape plus the mapping from
/// a written import/qualified path to a package directory, and the export gate.
pub trait LanguageSpec {
    /// The registry language id (matches the 38-language Track A registry).
    fn lang(&self) -> &'static str;
    /// The reference shape for cross-module calls.
    fn shape(&self) -> RefShape;
    /// Whether this language has a fully static dispatch model (a miss is a
    /// miss; no generic name fallback). Dynamic languages return false and are
    /// handled by the generic path (honest boundary, GC-D1).
    fn is_static(&self) -> bool;
    /// Split a written reference into (qualifier, name) per the language's
    /// separator. Returns None when the reference is not in this shape (e.g. a
    /// bare name for a dot-qualified language). Both slices borrow from
    /// `reference_name`.
    fn split_ref<'a>(&self, reference_name: &'a str) -> Option<(&'a str, &'a str)>;
    /// Map a written import path to a package directory, given the module/crate
    /// root. Returns None for stdlib/third-party (never binds to a project
    /// symbol).
    fn package_dir(&self, import_path: &str, root: &ModuleRoot) -> Option<String>;
    /// The base name of an import path (for inferring the local binding name
    /// when the import does not write one explicitly).
    fn base_name(&self, import_path: &str) -> String;
    /// The export/visibility gate: may a cross-module reference bind to this
    /// symbol? (Models `exported`/`public`/`pub`.)
    fn is_visible_export(&self, node: &crate::resolution::SymbolNode) -> bool;
    /// The resolved-by label for a cross-module (import/qualified) binding.
    fn cross_module_label(&self) -> ResolvedBy;
}

/// The module/crate root for a language (the equivalent of GoModule.module_dir
/// or RustCrate.crate_dir).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleRoot {
    /// The canonical module path (go.mod `module`, Cargo.toml name, package decl).
    pub module_path: String,
    /// The filesystem directory of the module root.
    pub module_dir: String,
}

impl ModuleRoot {
    /// Join a relative rest-path onto the module dir.
    pub fn join(&self, rest: &str) -> String {
        if rest.is_empty() {
            self.module_dir.clone()
        } else {
            format!("{}/{}", self.module_dir, rest)
        }
    }
}

// ---------------------------------------------------------------------------
// Shared matcher helpers (the evidence-rule machinery, spec-driven).
// ---------------------------------------------------------------------------

/// A cross-module call: the qualifier must resolve to an import binding (not
/// locally shadowed), and the target must be visible, non-method, in the exact
/// package directory, unique -> confidence 0.9 (static_exact).
pub fn resolve_cross_module(
    spec: &dyn LanguageSpec,
    ref_: &UnresolvedRef,
    ctx: &ResolutionContext,
) -> Option<crate::resolution::ResolvedRef> {
    let (qualifier, name) = spec.split_ref(&ref_.reference_name)?;
    if qualifier.is_empty() || name.is_empty() {
        return None;
    }
    // The receiver must be an import binding, not locally shadowed.
    let binding: &ImportBinding = ctx.import_by_local(qualifier)?;
    // The target must be visible, non-method, in the exact package directory.
    let candidates: Vec<&crate::resolution::SymbolNode> = ctx
        .symbols
        .iter()
        .filter(|n| {
            n.name == name
                && !n.is_method
                && spec.is_visible_export(n)
                && n.package_dir == binding.package_dir
        })
        .collect();
    // Uniqueness: exactly one (a wrong edge is worse than a missing one).
    let [target] = candidates.as_slice() else {
        return None;
    };
    Some(crate::resolution::ResolvedRef {
        target_node_id: target.id.clone(),
        confidence: 0.9,
        resolved_by: spec.cross_module_label(),
    })
}

/// A same-module bare name: a declaration in the same package directory,
/// unique -> confidence 0.9 'exact-match' (static_exact). Private items are
/// visible within the declaring module.
pub fn resolve_same_module_bare(
    ref_: &UnresolvedRef,
    ctx: &ResolutionContext,
) -> Option<crate::resolution::ResolvedRef> {
    let candidates: Vec<&crate::resolution::SymbolNode> = ctx
        .symbols
        .iter()
        .filter(|n| n.name == ref_.reference_name && n.package_dir == ref_.package_dir)
        .collect();
    let [target] = candidates.as_slice() else {
        return None;
    };
    Some(crate::resolution::ResolvedRef {
        target_node_id: target.id.clone(),
        confidence: 0.9,
        resolved_by: ResolvedBy::ExactMatch,
    })
}

/// An imported item (bare name bound via an import): the binding must exist
/// (not shadowed), the target visible + unique in the bound package ->
/// confidence 0.9 'import'.
pub fn resolve_imported_item(
    spec: &dyn LanguageSpec,
    ref_: &UnresolvedRef,
    ctx: &ResolutionContext,
) -> Option<crate::resolution::ResolvedRef> {
    if spec.split_ref(&ref_.reference_name).is_some() {
        return None; // a qualified ref is handled by resolve_cross_module
    }
    let binding: &ImportBinding = ctx.import_by_local(&ref_.reference_name)?;
    let candidates: Vec<&crate::resolution::SymbolNode> = ctx
        .symbols
        .iter()
        .filter(|n| {
            n.name == ref_.reference_name
                && !n.is_method
                && spec.is_visible_export(n)
                && n.package_dir == binding.package_dir
        })
        .collect();
    let [target] = candidates.as_slice() else {
        return None;
    };
    Some(crate::resolution::ResolvedRef {
        target_node_id: target.id.clone(),
        confidence: 0.9,
        resolved_by: ResolvedBy::Import,
    })
}

/// The per-ref pipeline for a static language: cross-module, then imported-item,
/// then same-module bare. A None result is parked (unresolved).
pub fn resolve_static(
    spec: &dyn LanguageSpec,
    ref_: &UnresolvedRef,
    ctx: &ResolutionContext,
) -> Option<crate::resolution::ResolvedRef> {
    if !spec.is_static() {
        return None; // dynamic language: no static commitment (honest boundary)
    }
    if let Some(r) = resolve_cross_module(spec, ref_, ctx) {
        return Some(r);
    }
    if let Some(r) = resolve_imported_item(spec, ref_, ctx) {
        return Some(r);
    }
    resolve_same_module_bare(ref_, ctx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resolution::{ReferenceKind, SymbolNode};

    /// A minimal dot-qualified spec used to exercise the shared machinery
    /// without depending on a specific language impl (P0.1 stub).
    #[derive(Default)]
    struct StubDotSpec;
    impl LanguageSpec for StubDotSpec {
        fn lang(&self) -> &'static str {
            "stub-dot"
        }
        fn shape(&self) -> RefShape {
            RefShape::DotQualified
        }
        fn is_static(&self) -> bool {
            true
        }
        fn split_ref<'a>(&self, s: &'a str) -> Option<(&'a str, &'a str)> {
            s.split_once('.')
        }
        fn package_dir(&self, p: &str, root: &ModuleRoot) -> Option<String> {
            if p == root.module_path {
                Some(root.module_dir.clone())
            } else {
                let rest = p.strip_prefix(&root.module_path)?.trim_start_matches('/');
                Some(root.join(rest))
            }
        }
        fn base_name(&self, p: &str) -> String {
            p.rsplit('/').next().unwrap_or(p).to_string()
        }
        fn is_visible_export(&self, n: &SymbolNode) -> bool {
            n.is_exported
        }
        fn cross_module_label(&self) -> ResolvedBy {
            ResolvedBy::Import
        }
    }

    fn sym(id: &str, name: &str, exported: bool, pkg: &str) -> SymbolNode {
        SymbolNode {
            id: id.to_string(),
            name: name.to_string(),
            qualified_name: format!("{pkg}.{name}"),
            is_exported: exported,
            is_method: false,
            file_path: format!("{pkg}/{name}.x"),
            package_dir: pkg.to_string(),
        }
    }

    #[test]
    fn stub_dot_spec_cross_module_is_static_exact() {
        let spec = StubDotSpec;
        let ctx = ResolutionContext {
            symbols: vec![sym("t", "FuncX", true, "other")],
            imports: vec![ImportBinding {
                local_name: "pkga".into(),
                package_name: "pkga".into(),
                source_path: "m/pkga".into(),
                package_dir: "other".into(),
            }],
            local_bindings: Vec::new(),
        };
        let ref_ = UnresolvedRef {
            from_node_id: "c".into(),
            reference_name: "pkga.FuncX".into(),
            reference_kind: ReferenceKind::Calls,
            line: 1,
            column: 1,
            file_path: "caller.x".into(),
            package_dir: "caller".into(),
            language: "stub-dot".into(),
        };
        let r = resolve_static(&spec, &ref_, &ctx).expect("cross-module resolves");
        assert_eq!(r.status(), crate::resolution::ResolutionStatus::StaticExact);
        assert_eq!(r.target_node_id, "t");
    }

    #[test]
    fn stub_dot_spec_unexported_rejected_and_ambiguity_parks() {
        let spec = StubDotSpec;
        // Unexported -> rejected.
        let ctx = ResolutionContext {
            symbols: vec![sym("h", "FuncX", false, "other")],
            imports: vec![ImportBinding {
                local_name: "pkga".into(),
                package_name: "pkga".into(),
                source_path: "m/pkga".into(),
                package_dir: "other".into(),
            }],
            local_bindings: Vec::new(),
        };
        let ref_ = UnresolvedRef {
            from_node_id: "c".into(),
            reference_name: "pkga.FuncX".into(),
            reference_kind: ReferenceKind::Calls,
            line: 1,
            column: 1,
            file_path: "caller.x".into(),
            package_dir: "caller".into(),
            language: "stub-dot".into(),
        };
        assert!(resolve_static(&spec, &ref_, &ctx).is_none());
        // Ambiguity -> parked.
        let ctx = ResolutionContext {
            symbols: vec![
                sym("a", "FuncX", true, "other"),
                sym("b", "FuncX", true, "other"),
            ],
            imports: vec![ImportBinding {
                local_name: "pkga".into(),
                package_name: "pkga".into(),
                source_path: "m/pkga".into(),
                package_dir: "other".into(),
            }],
            local_bindings: Vec::new(),
        };
        assert!(resolve_static(&spec, &ref_, &ctx).is_none());
    }

    #[test]
    fn module_root_join_works() {
        let root = ModuleRoot {
            module_path: "m".into(),
            module_dir: "root".into(),
        };
        assert_eq!(root.join(""), "root");
        assert_eq!(root.join("a/b"), "root/a/b");
    }
}
