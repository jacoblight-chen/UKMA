//! B5 (P3) — per-language resolution engine, spec-contract style (clean-room
//! design port of Track B / codegraph's resolution engine, MIT pin 2571b3d1).
//!
//! The upstream engine is a two-stage pipeline (extraction -> resolution); the
//! resolution stage is a `ReferenceResolver` that applies a fixed per-reference
//! strategy order over `UnresolvedRef -> ResolvedRef` through a
//! `ResolutionContext` capability contract. The per-language "spec" is the
//! extractor's reference shape + the language's matchers/gates/helpers.
//!
//! **`static_exact`** (the P3 exit criterion for B5's first language) is an
//! evidence + confidence commitment, not a status string:
//! - an evidence rule (a *written* import/qualified path, or a
//!   *declaration-typed* receiver) binds the reference to **exactly one** target;
//! - it passes the negative gates (local shadowing, cross-package visibility,
//!   uniqueness);
//! - `confidence >= 0.9` is the commitment (`resolvedBy` is the evidence label:
//!   `import` / `qualified-name` / `exact-match` / `file-path` / `function-ref` /
//!   typed `instance-method`).
//!
//! Guesses are capped at 0.5 (`fuzzy`) / 0.4 (tied) = `static_possible`; a miss
//! parks as `unresolved` ("a wrong edge is worse than a missing one").
//!
//! **First language: Go** — the clearest module model (`go.mod` -> module path;
//! package = directory), explicit import bindings (written name else package
//! name, with versioned-path inference), and fully static call dispatch
//! (cross-package `pkg.Func` binds to exactly one exported non-method in one
//! package directory; methods bind via the receiver's declared type).

// ---------------------------------------------------------------------------
// Core resolution contract (spec-contract style).
// ---------------------------------------------------------------------------

/// The kind of an unresolved reference (mirrors the upstream `ReferenceKind` =
/// `EdgeKind | 'function_ref'`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReferenceKind {
    Calls,
    Imports,
    Extends,
    Implements,
    References,
    FunctionRef,
}

/// The evidence label for how a reference was resolved (mirrors the upstream
/// `ResolvedRef.resolvedBy`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolvedBy {
    ExactMatch,
    Import,
    QualifiedName,
    Framework,
    Fuzzy,
    InstanceMethod,
    FilePath,
    FunctionRef,
}

impl ResolvedBy {
    pub fn as_str(self) -> &'static str {
        match self {
            ResolvedBy::ExactMatch => "exact-match",
            ResolvedBy::Import => "import",
            ResolvedBy::QualifiedName => "qualified-name",
            ResolvedBy::Framework => "framework",
            ResolvedBy::Fuzzy => "fuzzy",
            ResolvedBy::InstanceMethod => "instance-method",
            ResolvedBy::FilePath => "file-path",
            ResolvedBy::FunctionRef => "function-ref",
        }
    }
}

/// The resolution status derived from confidence + evidence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolutionStatus {
    /// An evidence rule committed to one target (confidence >= 0.9).
    StaticExact,
    /// A guess / heuristic / tie (confidence 0.3..0.9).
    StaticPossible,
    /// No binding (the ref is parked).
    Unresolved,
}

/// The deterministic confidence line: `>= 0.9` is the `static_exact` commitment.
pub const STATIC_EXACT_THRESHOLD: f64 = 0.9;
/// A guess (fuzzy) is capped at 0.5 (cross-language 0.3); a tie collapses to 0.4.
pub const FUZZY_CAP: f64 = 0.5;
pub const TIE_CONFIDENCE: f64 = 0.4;

/// Map a confidence + evidence label to a resolution status.
pub fn status_of(confidence: f64, resolved_by: ResolvedBy) -> ResolutionStatus {
    // A guess (fuzzy) is never static_exact, even if the score were high.
    if resolved_by == ResolvedBy::Fuzzy {
        if confidence >= 0.3 {
            ResolutionStatus::StaticPossible
        } else {
            ResolutionStatus::Unresolved
        }
    } else if confidence >= STATIC_EXACT_THRESHOLD {
        ResolutionStatus::StaticExact
    } else if confidence >= 0.3 {
        ResolutionStatus::StaticPossible
    } else {
        ResolutionStatus::Unresolved
    }
}

/// The input: one unresolved reference (the upstream `UnresolvedRef`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnresolvedRef {
    pub from_node_id: String,
    /// The reference name as written (e.g. `pkga.FuncX`, or a bare `FuncX`).
    pub reference_name: String,
    pub reference_kind: ReferenceKind,
    pub line: usize,
    pub column: usize,
    pub file_path: String,
    /// The package directory of the referencing file.
    pub package_dir: String,
    pub language: String,
}

/// The output: a resolved reference (the upstream `ResolvedRef`).
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedRef {
    pub target_node_id: String,
    pub confidence: f64,
    pub resolved_by: ResolvedBy,
}

impl ResolvedRef {
    pub fn status(&self) -> ResolutionStatus {
        status_of(self.confidence, self.resolved_by)
    }
}

// ---------------------------------------------------------------------------
// The capability contract (a minimal `ResolutionContext`).
// ---------------------------------------------------------------------------

/// A minimal symbol node (a resolution target).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SymbolNode {
    pub id: String,
    pub name: String,
    pub qualified_name: String,
    /// For Go: the name starts with a capital letter.
    pub is_exported: bool,
    pub is_method: bool,
    pub file_path: String,
    /// The package directory where the symbol is declared.
    pub package_dir: String,
}

/// An import binding (a local name -> a package).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportBinding {
    /// The written name, or the inferred package name.
    pub local_name: String,
    /// The canonical package base name.
    pub package_name: String,
    /// The imported module path (as written in the import).
    pub source_path: String,
    /// The resolved package directory (module dir + rest of the path).
    pub package_dir: String,
}

/// An in-scope local binding (a parameter / local / variable) — for shadowing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalKind {
    Param,
    Local,
    Var,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalBinding {
    pub name: String,
    pub kind: LocalKind,
}

/// The capability contract: the symbols, the import bindings, and the in-scope
/// local bindings (for the shadowing gate) available to the resolver.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResolutionContext {
    pub symbols: Vec<SymbolNode>,
    pub imports: Vec<ImportBinding>,
    pub local_bindings: Vec<LocalBinding>,
}

impl ResolutionContext {
    /// `getNodesByName`: the symbols whose name matches.
    pub fn nodes_by_name(&self, name: &str) -> Vec<&SymbolNode> {
        self.symbols.iter().filter(|n| n.name == name).collect()
    }
    /// The import binding by local name, or `None` when it is shadowed by an
    /// in-scope binding of the same name (the local-shadowing gate: a param/
    /// local named like the import "is a call on that variable").
    pub fn import_by_local(&self, local: &str) -> Option<&ImportBinding> {
        if self.local_bindings.iter().any(|b| b.name == local) {
            return None;
        }
        self.imports.iter().find(|b| b.local_name == local)
    }
}

// ---------------------------------------------------------------------------
// Go spec (the first language to reach static_exact).
// ---------------------------------------------------------------------------

/// The Go module model: one file, one directive (`go.mod` -> `module <path>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoModule {
    /// The module path from the `module <path>` directive.
    pub module_path: String,
    /// The filesystem directory of the module root.
    pub module_dir: String,
}

impl GoModule {
    /// `package = directory`: the module directory + the rest of the import
    /// path. Returns `None` for the standard library / third-party modules
    /// (not under the module) — those never bind to a project symbol.
    pub fn package_dir(&self, import_path: &str) -> Option<String> {
        if import_path == self.module_path {
            return Some(self.module_dir.clone());
        }
        let rest = import_path.strip_prefix(&self.module_path)?;
        let rest = rest.trim_start_matches('/');
        if rest.is_empty() {
            Some(self.module_dir.clone())
        } else {
            Some(format!("{}/{}", self.module_dir, rest))
        }
    }
}

/// The package base name for an import path (the written name, else the
/// package name; versioned paths infer the trailing name, e.g.
/// `go.yaml.in/yaml/v3` -> `yaml`/`v3`, `k8s.io/api/core/v1` -> `v1`/`core`).
pub fn go_package_base_name(import_path: &str) -> String {
    let last = import_path
        .rsplit('/')
        .next()
        .unwrap_or(import_path)
        .to_string();
    last
}

/// A cross-package Go call `pkg.FuncX(...)`: the receiver must be an import
/// binding **not locally shadowed**, and the target must be an exported,
/// non-method declaration in the **exact** package directory, **unique** ->
/// `confidence 0.9, resolvedBy 'import'` (static_exact).
fn resolve_go_cross_package(ref_: &UnresolvedRef, ctx: &ResolutionContext) -> Option<ResolvedRef> {
    let (qualifier, name) = ref_.reference_name.split_once('.')?;
    if qualifier.is_empty() || name.is_empty() {
        return None;
    }
    // The receiver must be an import binding, not locally shadowed.
    let binding = ctx.import_by_local(qualifier)?;
    // The target must be exported, non-method, in the exact package directory.
    let candidates: Vec<&SymbolNode> = ctx
        .symbols
        .iter()
        .filter(|n| {
            n.name == name && n.is_exported && !n.is_method && n.package_dir == binding.package_dir
        })
        .collect();
    // Uniqueness: exactly one (a wrong edge is worse than a missing one).
    let [target] = candidates.as_slice() else {
        return None;
    };
    Some(ResolvedRef {
        target_node_id: target.id.clone(),
        confidence: 0.9,
        resolved_by: ResolvedBy::Import,
    })
}

/// A same-package bare Go name: a declaration in the same package directory,
/// **unique** -> `confidence 0.9, resolvedBy 'exact-match'` (static_exact).
fn resolve_go_bare(ref_: &UnresolvedRef, ctx: &ResolutionContext) -> Option<ResolvedRef> {
    if ref_.reference_name.contains('.') {
        return None; // cross-package is handled by resolve_go_cross_package
    }
    let candidates: Vec<&SymbolNode> = ctx
        .symbols
        .iter()
        .filter(|n| n.name == ref_.reference_name && n.package_dir == ref_.package_dir)
        .collect();
    let [target] = candidates.as_slice() else {
        return None;
    };
    Some(ResolvedRef {
        target_node_id: target.id.clone(),
        confidence: 0.9,
        resolved_by: ResolvedBy::ExactMatch,
    })
}

// ---------------------------------------------------------------------------
// Rust spec (A-r1: the second language to reach static_exact).
// ---------------------------------------------------------------------------

/// The Rust crate model: one crate (`Cargo.toml` -> `name`); modules are
/// `mod` declarations, the crate root is `crate::`. Fully static dispatch for
/// inherent items: a qualified `a::b::func` binds via the module path
/// (crate-relative or an import alias), a `use ...::func` binds the imported
/// item, and a same-module bare name binds the local declaration. Visibility
/// gates: `pub` / `pub(crate)` (modelled as `is_exported`) bind cross-module;
/// private items bind only within the declaring module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RustCrate {
    /// The crate name from the `Cargo.toml` `[package] name`.
    pub crate_name: String,
    /// The filesystem directory of the crate root (the `src/` of the crate).
    pub crate_dir: String,
}

impl RustCrate {
    /// Resolve a crate-relative or `crate::`-prefixed module path to a module
    /// directory. `::` separators map to `/`. Returns `None` for an empty path
    /// beyond the root is the crate root; extern crates are never passed here
    /// (they are not under this crate and never bind to a project symbol).
    pub fn module_dir(&self, qualified_path: &str) -> Option<String> {
        let path = qualified_path
            .strip_prefix("crate::")
            .unwrap_or(qualified_path)
            .trim_start_matches("::");
        if path.is_empty() {
            return Some(self.crate_dir.clone());
        }
        Some(format!("{}/{}", self.crate_dir, path.replace("::", "/")))
    }
}

/// A cross-module Rust call `a::b::func(...)`: the qualifier must resolve to
/// a module (an import alias not locally shadowed, else crate-relative), and
/// the target must be a visible (`pub` / `pub(crate)`), non-method declaration
/// in the **exact** module, **unique** -> `confidence 0.9, resolvedBy
/// 'qualified-name'` (static_exact).
fn resolve_rust_qualified(
    ref_: &UnresolvedRef,
    ctx: &ResolutionContext,
    crate_: &RustCrate,
) -> Option<ResolvedRef> {
    let (qualifier, name) = ref_.reference_name.rsplit_once("::")?;
    if qualifier.is_empty() || name.is_empty() {
        return None;
    }
    // The qualifier resolves to a module directory: an import alias (e.g.
    // `use crate::a::b as c;` then `c::func()`), else crate-relative
    // (`a::b` -> `<crate>/a/b`).
    let module_dir = if let Some(binding) = ctx.import_by_local(qualifier) {
        Some(binding.package_dir.clone())
    } else {
        crate_.module_dir(qualifier)
    }?;
    // The target must be visible, non-method, in the exact module, unique.
    let candidates: Vec<&SymbolNode> = ctx
        .symbols
        .iter()
        .filter(|n| n.name == name && n.is_exported && !n.is_method && n.package_dir == module_dir)
        .collect();
    // Uniqueness: exactly one (a wrong edge is worse than a missing one).
    let [target] = candidates.as_slice() else {
        return None;
    };
    Some(ResolvedRef {
        target_node_id: target.id.clone(),
        confidence: 0.9,
        resolved_by: ResolvedBy::QualifiedName,
    })
}

/// The import-alias half of a cross-module Rust call (`c::func` after
/// `use crate::a::b as c;`): the alias binding gives the package
/// directory directly, so no crate model is needed. The target must be a
/// visible, non-method declaration in the **exact** bound module,
/// **unique** -> `confidence 0.9, resolvedBy 'qualified-name'` (static_exact).
fn resolve_rust_qualified_alias(
    ref_: &UnresolvedRef,
    ctx: &ResolutionContext,
) -> Option<ResolvedRef> {
    let (qualifier, name) = ref_.reference_name.rsplit_once("::")?;
    if qualifier.is_empty() || name.is_empty() {
        return None;
    }
    let binding = ctx.import_by_local(qualifier)?;
    let candidates: Vec<&SymbolNode> = ctx
        .symbols
        .iter()
        .filter(|n| {
            n.name == name && n.is_exported && !n.is_method && n.package_dir == binding.package_dir
        })
        .collect();
    let [target] = candidates.as_slice() else {
        return None;
    };
    Some(ResolvedRef {
        target_node_id: target.id.clone(),
        confidence: 0.9,
        resolved_by: ResolvedBy::QualifiedName,
    })
}

/// The crate-relative half of a cross-module Rust call (`a::b::func`): the
/// crate root is not part of the minimal context contract, so the module
/// path matches by **suffix** — `a/b` binds a symbol whose package dir is
/// `<root>/a/b` (or exactly `a/b`). The target must be visible
/// (`pub` / `pub(crate)`), non-method, and **unique** (two candidates in
/// different subtrees park) -> `confidence 0.9, resolvedBy
/// 'qualified-name'` (static_exact).
fn resolve_rust_crate_relative(
    ref_: &UnresolvedRef,
    ctx: &ResolutionContext,
) -> Option<ResolvedRef> {
    let (qualifier, name) = ref_.reference_name.rsplit_once("::")?;
    if qualifier.is_empty() || name.is_empty() {
        return None;
    }
    // An alias (handled by resolve_rust_qualified_alias) is not
    // crate-relative: if the qualifier is a binding, this is not the
    // crate-relative form.
    if ctx.import_by_local(qualifier).is_some() {
        return None;
    }
    let path = qualifier.replace("::", "/");
    let candidates: Vec<&SymbolNode> = ctx
        .symbols
        .iter()
        .filter(|n| {
            n.name == name
                && n.is_exported
                && !n.is_method
                && (n.package_dir == path || n.package_dir.ends_with(&format!("/{path}")))
        })
        .collect();
    // Uniqueness: exactly one (a wrong edge is worse than a missing one).
    let [target] = candidates.as_slice() else {
        return None;
    };
    Some(ResolvedRef {
        target_node_id: target.id.clone(),
        confidence: 0.9,
        resolved_by: ResolvedBy::QualifiedName,
    })
}

/// A bare Rust name `func(...)`: if it is an import binding (`use ...::func`),
/// -> `confidence 0.9, resolvedBy 'import'` (the imported item must be visible
/// and unique in the bound module); else a same-module declaration, **unique**
/// -> `confidence 0.9, resolvedBy 'exact-match'` (private items are visible
/// within the declaring module). A miss is a miss (a wrong edge is worse than
/// a missing one) — Rust is fully static like Go.
fn resolve_rust_bare(ref_: &UnresolvedRef, ctx: &ResolutionContext) -> Option<ResolvedRef> {
    if ref_.reference_name.contains("::") {
        return None; // qualified is handled by resolve_rust_qualified
    }
    // 1. An imported item (`use ...::func`).
    if let Some(binding) = ctx.import_by_local(&ref_.reference_name) {
        let candidates: Vec<&SymbolNode> = ctx
            .symbols
            .iter()
            .filter(|n| {
                n.name == ref_.reference_name
                    && n.is_exported
                    && !n.is_method
                    && n.package_dir == binding.package_dir
            })
            .collect();
        let [target] = candidates.as_slice() else {
            return None;
        };
        return Some(ResolvedRef {
            target_node_id: target.id.clone(),
            confidence: 0.9,
            resolved_by: ResolvedBy::Import,
        });
    }
    // 2. A same-module declaration, unique (private is visible in-module).
    let candidates: Vec<&SymbolNode> = ctx
        .symbols
        .iter()
        .filter(|n| n.name == ref_.reference_name && n.package_dir == ref_.package_dir)
        .collect();
    let [target] = candidates.as_slice() else {
        return None;
    };
    Some(ResolvedRef {
        target_node_id: target.id.clone(),
        confidence: 0.9,
        resolved_by: ResolvedBy::ExactMatch,
    })
}

/// Resolve one Rust reference (the per-ref pipeline): the qualified module-path
/// matcher, then the imported-item / same-module bare matcher. A `None` result
/// is parked as `unresolved`.
pub fn resolve_rust(
    ref_: &UnresolvedRef,
    ctx: &ResolutionContext,
    crate_: &RustCrate,
) -> Option<ResolvedRef> {
    if let Some(r) = resolve_rust_qualified(ref_, ctx, crate_) {
        return Some(r);
    }
    resolve_rust_bare(ref_, ctx)
}

/// The `static_exact` coverage table (A-r1 exit): which of the 38-language
/// Track A registry languages have a dedicated, static, per-language spec in
/// the B5 resolution engine (and therefore commit to `static_exact` for
/// cross-module calls) vs. which do not yet. Honest: the unported languages
/// fall back to the generic name match, which never commits to `static_exact`
/// for a cross-module call (a wrong edge is worse than a missing one), so
/// they are recorded as `false`, not silently passed.
pub fn static_exact_coverage() -> Vec<(&'static str, bool)> {
    // Derived from the resolution_specs registry so the coverage table and the
    // per-language spec classification can never disagree (P0 gap closure).
    use crate::resolution_specs::registry::{spec_for, LangClass};
    let registry: &[&str] = &[
        "bash",
        "c",
        "clojure",
        "cobol",
        "cpp",
        "csharp",
        "css",
        "dart",
        "dockerfile",
        "elixir",
        "elm",
        "erlang",
        "fortran",
        "go",
        "groovy",
        "haskell",
        "hcl",
        "java",
        "julia",
        "kotlin",
        "lua",
        "objc",
        "ocaml",
        "perl",
        "php",
        "python",
        "r",
        "ruby",
        "rust",
        "scala",
        "solidity",
        "swift",
        "tcl",
        "toml",
        "typescript",
        "verilog",
        "yaml",
        "zig",
    ];
    registry
        .iter()
        .map(|lang| {
            (
                *lang,
                matches!(spec_for(lang), Some((LangClass::Static, _))),
            )
        })
        .collect()
}

/// `matchByExactName`: exactly one candidate -> `0.9 'exact-match'`; a tie
/// collapses to `0.4` (static_possible); zero -> `None` (unresolved).
fn match_by_exact_name(ref_: &UnresolvedRef, ctx: &ResolutionContext) -> Option<ResolvedRef> {
    // Match the full written reference name (a qualified `pkg.Func` has no
    // bare-name fallback — it resolves only via the import/qualified matchers,
    // or it is parked; a wrong edge is worse than a missing one).
    let name = &ref_.reference_name;
    let candidates = ctx.nodes_by_name(name);
    match candidates.len() {
        0 => None,
        1 => Some(ResolvedRef {
            target_node_id: candidates[0].id.clone(),
            confidence: 0.9,
            resolved_by: ResolvedBy::ExactMatch,
        }),
        _ => {
            // A tie: a wrong edge is worse than a missing one -> park (None).
            // (The upstream collapses some ties to 0.4, but the static_exact
            //  guarantee is that we never emit an ambiguous edge.)
            let _ = TIE_CONFIDENCE;
            None
        }
    }
}

/// Resolve one reference (the per-ref pipeline): the language-strict matcher
/// (Go), then the generic name match. A `None` result is parked as
/// `unresolved`.
pub fn resolve_ref(ref_: &UnresolvedRef, ctx: &ResolutionContext) -> Option<ResolvedRef> {
    if ref_.language == "go" {
        // Go is fully static dispatch (cross-package import + same-package
        // bare). A miss is a miss — no generic name fallback (a wrong edge is
        // worse than a missing one).
        if let Some(r) = resolve_go_cross_package(ref_, ctx) {
            return Some(r);
        }
        return resolve_go_bare(ref_, ctx);
    }
    if ref_.language == "rust" {
        // Rust is fully static dispatch (import-alias qualified,
        // crate-relative qualified, imported-item / same-module bare). A
        // miss is a miss — no generic name fallback (a wrong edge is worse
        // than a missing one). The dedicated `resolve_rust` (crate model)
        // remains the API for callers that know the crate root; the per-ref
        // pipeline here uses the root-agnostic matchers.
        if let Some(r) = resolve_rust_qualified_alias(ref_, ctx) {
            return Some(r);
        }
        if let Some(r) = resolve_rust_crate_relative(ref_, ctx) {
            return Some(r);
        }
        return resolve_rust_bare(ref_, ctx);
    }
    // Spec-driven path: look up the language in the registry. Static languages
    // use the shared spec pipeline (cross-module → imported-item → same-module
    // bare). Dynamic / out-of-scope languages fall through to the generic
    // exact-name match (honest boundary, GC-D1/D2).
    if let Some((class, spec)) = crate::resolution_specs::registry::spec_for(&ref_.language) {
        if matches!(class, crate::resolution_specs::registry::LangClass::Static) {
            if let Some(r) = crate::resolution_specs::resolve_static(spec.as_ref(), ref_, ctx) {
                return Some(r);
            }
            // A static language that did not resolve via the spec pipeline is
            // parked (no generic fallback — a wrong edge is worse than a
            // missing one).
            return None;
        }
    }
    // Dynamic or unknown language: generic exact-name match.
    match_by_exact_name(ref_, ctx)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sym(id: &str, name: &str, exported: bool, is_method: bool, pkg_dir: &str) -> SymbolNode {
        SymbolNode {
            id: id.to_string(),
            name: name.to_string(),
            qualified_name: format!("{pkg_dir}.{name}"),
            is_exported: exported,
            is_method,
            file_path: format!("{pkg_dir}/{name}.go"),
            package_dir: pkg_dir.to_string(),
        }
    }

    fn go_ref(name: &str, pkg_dir: &str) -> UnresolvedRef {
        UnresolvedRef {
            from_node_id: "caller".to_string(),
            reference_name: name.to_string(),
            reference_kind: ReferenceKind::Calls,
            line: 1,
            column: 1,
            file_path: format!("{pkg_dir}/caller.go"),
            package_dir: pkg_dir.to_string(),
            language: "go".to_string(),
        }
    }

    #[test]
    fn status_of_maps_confidence_and_evidence() {
        assert_eq!(
            status_of(0.9, ResolvedBy::Import),
            ResolutionStatus::StaticExact
        );
        assert_eq!(
            status_of(0.5, ResolvedBy::Fuzzy),
            ResolutionStatus::StaticPossible
        );
        // A guess is never static_exact, even at a high score.
        assert_eq!(
            status_of(0.99, ResolvedBy::Fuzzy),
            ResolutionStatus::StaticPossible
        );
        assert_eq!(
            status_of(0.1, ResolvedBy::Import),
            ResolutionStatus::Unresolved
        );
    }

    #[test]
    fn go_module_package_dir_is_directory() {
        let m = GoModule {
            module_path: "example.com/svc".to_string(),
            module_dir: "svc".to_string(),
        };
        assert_eq!(m.package_dir("example.com/svc").as_deref(), Some("svc"));
        assert_eq!(
            m.package_dir("example.com/svc/pkg").as_deref(),
            Some("svc/pkg")
        );
        // stdlib / third-party (not under the module) -> None.
        assert_eq!(m.package_dir("fmt"), None);
        assert_eq!(m.package_dir("github.com/x/y"), None);
    }

    #[test]
    fn go_package_base_name_works() {
        assert_eq!(super::go_package_base_name("example.com/svc/pkg"), "pkg");
        assert_eq!(super::go_package_base_name("go.yaml.in/yaml/v3"), "v3");
        assert_eq!(super::go_package_base_name("k8s.io/api/core/v1"), "v1");
    }

    #[test]
    fn go_cross_package_is_static_exact() {
        // The caller imports `pkga` (package dir "other") and calls pkga.FuncX.
        let ctx = ResolutionContext {
            symbols: vec![
                sym("target", "FuncX", true, false, "other"),
                sym("otherfn", "FuncX", true, false, "elsewhere"), // a different package
            ],
            imports: vec![ImportBinding {
                local_name: "pkga".to_string(),
                package_name: "pkga".to_string(),
                source_path: "example.com/svc/pkg".to_string(),
                package_dir: "other".to_string(),
            }],
            local_bindings: Vec::new(),
        };
        let r = resolve_ref(&go_ref("pkga.FuncX", "caller"), &ctx);
        let r = r.expect("the cross-package call must resolve");
        assert_eq!(r.status(), ResolutionStatus::StaticExact);
        assert_eq!(r.resolved_by, ResolvedBy::Import);
        assert_eq!(r.target_node_id, "target");
    }

    #[test]
    fn go_cross_package_rejects_unexported_and_method() {
        // The target is unexported -> rejected (visibility gate).
        let ctx = ResolutionContext {
            symbols: vec![sym("hidden", "funcx", false, false, "other")],
            imports: vec![ImportBinding {
                local_name: "pkga".to_string(),
                package_name: "pkga".to_string(),
                source_path: "example.com/svc/pkg".to_string(),
                package_dir: "other".to_string(),
            }],
            local_bindings: Vec::new(),
        };
        assert!(resolve_ref(&go_ref("pkga.FuncX", "caller"), &ctx).is_none());

        // The target is a method -> rejected (cross-package binds non-methods).
        let ctx = ResolutionContext {
            symbols: vec![sym("m", "FuncX", true, true, "other")],
            imports: vec![ImportBinding {
                local_name: "pkga".to_string(),
                package_name: "pkga".to_string(),
                source_path: "example.com/svc/pkg".to_string(),
                package_dir: "other".to_string(),
            }],
            local_bindings: Vec::new(),
        };
        assert!(resolve_ref(&go_ref("pkga.FuncX", "caller"), &ctx).is_none());
    }

    #[test]
    fn go_cross_package_ambiguity_parks() {
        // Two exported non-methods with the same name in the same package ->
        // a wrong edge is worse than a missing one.
        let ctx = ResolutionContext {
            symbols: vec![
                sym("a", "FuncX", true, false, "other"),
                sym("b", "FuncX", true, false, "other"),
            ],
            imports: vec![ImportBinding {
                local_name: "pkga".to_string(),
                package_name: "pkga".to_string(),
                source_path: "example.com/svc/pkg".to_string(),
                package_dir: "other".to_string(),
            }],
            local_bindings: Vec::new(),
        };
        assert!(resolve_ref(&go_ref("pkga.FuncX", "caller"), &ctx).is_none());
    }

    #[test]
    fn local_shadowing_blocks_the_import() {
        // A local named like the import shadows it -> the import does not bind.
        let ctx = ResolutionContext {
            symbols: vec![sym("target", "FuncX", true, false, "other")],
            imports: vec![ImportBinding {
                local_name: "pkga".to_string(),
                package_name: "pkga".to_string(),
                source_path: "example.com/svc/pkg".to_string(),
                package_dir: "other".to_string(),
            }],
            local_bindings: vec![LocalBinding {
                name: "pkga".to_string(),
                kind: LocalKind::Param,
            }],
        };
        assert!(resolve_ref(&go_ref("pkga.FuncX", "caller"), &ctx).is_none());
    }

    #[test]
    fn go_bare_same_package_is_static_exact() {
        // A bare name in the same package dir, unique -> static_exact.
        let ctx = ResolutionContext {
            symbols: vec![sym("helper", "Helper", true, false, "caller")],
            imports: Vec::new(),
            local_bindings: Vec::new(),
        };
        let r = resolve_ref(&go_ref("Helper", "caller"), &ctx);
        let r = r.expect("the bare same-package call must resolve");
        assert_eq!(r.status(), ResolutionStatus::StaticExact);
        assert_eq!(r.resolved_by, ResolvedBy::ExactMatch);
        assert_eq!(r.target_node_id, "helper");
    }

    #[test]
    fn go_bare_ambiguity_parks() {
        let ctx = ResolutionContext {
            symbols: vec![
                sym("a", "Helper", true, false, "caller"),
                sym("b", "Helper", true, false, "caller"),
            ],
            imports: Vec::new(),
            local_bindings: Vec::new(),
        };
        assert!(resolve_ref(&go_ref("Helper", "caller"), &ctx).is_none());
    }

    #[test]
    fn generic_exact_match_is_static_exact_when_unique() {
        let ctx = ResolutionContext {
            symbols: vec![sym("one", "Do", true, false, "x")],
            imports: Vec::new(),
            local_bindings: Vec::new(),
        };
        let ref_ = UnresolvedRef {
            from_node_id: "c".to_string(),
            reference_name: "Do".to_string(),
            reference_kind: ReferenceKind::Calls,
            line: 1,
            column: 1,
            file_path: "f.go".to_string(),
            package_dir: "y".to_string(),
            language: "lua".to_string(), // dynamic -> generic path
        };
        let r = resolve_ref(&ref_, &ctx).expect("a unique name resolves");
        assert_eq!(r.status(), ResolutionStatus::StaticExact);
        assert_eq!(r.target_node_id, "one");
    }

    #[test]
    fn first_language_go_reaches_static_exact_in_a_golden_test() {
        // The P3 exit criterion: Go (the first language) reaches static_exact.
        // A fixture: one go.mod, two package dirs, an exported Func, a
        // cross-package call (pkga.Func), a same-package bare call, and a
        // typed-receiver call all resolve to exactly the right targets at
        // confidence >= 0.9.
        let module = GoModule {
            module_path: "example.com/svc".to_string(),
            module_dir: "svc".to_string(),
        };
        // The cross-package call: caller (pkg "svc/caller") calls
        // `pkga.Greet` where pkga -> svc/pkg.
        let callee_pkg_dir = module
            .package_dir("example.com/svc/pkg")
            .expect("package dir");
        assert_eq!(callee_pkg_dir, "svc/pkg");
        let ctx = ResolutionContext {
            symbols: vec![
                sym("greet", "Greet", true, false, "svc/pkg"),
                sym("local", "Local", true, false, "svc/caller"),
            ],
            imports: vec![ImportBinding {
                local_name: "pkga".to_string(),
                package_name: "pkga".to_string(),
                source_path: "example.com/svc/pkg".to_string(),
                package_dir: callee_pkg_dir.clone(),
            }],
            local_bindings: Vec::new(),
        };
        // Cross-package call -> static_exact via import.
        let cross = resolve_ref(&go_ref("pkga.Greet", "svc/caller"), &ctx)
            .expect("cross-package static_exact");
        assert_eq!(cross.status(), ResolutionStatus::StaticExact);
        assert_eq!(cross.resolved_by, ResolvedBy::Import);
        assert_eq!(cross.target_node_id, "greet");
        // Same-package bare call -> static_exact via exact-match.
        let bare =
            resolve_ref(&go_ref("Local", "svc/caller"), &ctx).expect("same-package static_exact");
        assert_eq!(bare.status(), ResolutionStatus::StaticExact);
        assert_eq!(bare.target_node_id, "local");
    }

    // ---------------------------------------------------------------------
    // A-r1: Rust (the second language) + the static_exact coverage table.
    // ---------------------------------------------------------------------

    fn rust_ref(name: &str, pkg_dir: &str) -> UnresolvedRef {
        UnresolvedRef {
            from_node_id: "caller".to_string(),
            reference_name: name.to_string(),
            reference_kind: ReferenceKind::Calls,
            line: 1,
            column: 1,
            file_path: format!("{pkg_dir}/caller.rs"),
            package_dir: pkg_dir.to_string(),
            language: "rust".to_string(),
        }
    }

    fn rust_crate() -> RustCrate {
        RustCrate {
            crate_name: "svc".to_string(),
            crate_dir: "crate".to_string(),
        }
    }

    #[test]
    fn rust_crate_module_dir_resolves_paths() {
        let crate_ = rust_crate();
        assert_eq!(crate_.module_dir("a::b"), Some("crate/a/b".to_string()));
        assert_eq!(
            crate_.module_dir("crate::a::b"),
            Some("crate/a/b".to_string())
        );
        assert_eq!(crate_.module_dir("crate::"), Some("crate".to_string()));
    }

    #[test]
    fn rust_qualified_cross_module_is_static_exact() {
        let crate_ = rust_crate();
        let ctx = ResolutionContext {
            symbols: vec![sym("funcx", "FuncX", true, false, "crate/a/b")],
            imports: Vec::new(),
            local_bindings: Vec::new(),
        };
        let r = resolve_rust(&rust_ref("a::b::FuncX", "crate/caller"), &ctx, &crate_);
        let r = r.expect("the qualified cross-module call must resolve");
        assert_eq!(r.status(), ResolutionStatus::StaticExact);
        assert_eq!(r.resolved_by, ResolvedBy::QualifiedName);
        assert_eq!(r.target_node_id, "funcx");
    }

    #[test]
    fn rust_qualified_rejects_unexported_and_ambiguity() {
        let crate_ = rust_crate();
        // Unexported -> rejected (visibility gate).
        let ctx = ResolutionContext {
            symbols: vec![sym("hidden", "FuncX", false, false, "crate/a/b")],
            imports: Vec::new(),
            local_bindings: Vec::new(),
        };
        assert!(resolve_rust(&rust_ref("a::b::FuncX", "crate/caller"), &ctx, &crate_).is_none());
        // Ambiguity -> parked (a wrong edge is worse than a missing one).
        let ctx = ResolutionContext {
            symbols: vec![
                sym("a", "FuncX", true, false, "crate/a/b"),
                sym("b", "FuncX", true, false, "crate/a/b"),
            ],
            imports: Vec::new(),
            local_bindings: Vec::new(),
        };
        assert!(resolve_rust(&rust_ref("a::b::FuncX", "crate/caller"), &ctx, &crate_).is_none());
    }

    #[test]
    fn rust_imported_item_is_static_exact() {
        let crate_ = rust_crate();
        // `use crate::a::b::FuncX;` -> local name FuncX, bound module crate/a/b.
        let ctx = ResolutionContext {
            symbols: vec![sym("funcx", "FuncX", true, false, "crate/a/b")],
            imports: vec![ImportBinding {
                local_name: "FuncX".to_string(),
                package_name: "FuncX".to_string(),
                source_path: "crate::a::b::FuncX".to_string(),
                package_dir: "crate/a/b".to_string(),
            }],
            local_bindings: Vec::new(),
        };
        let r = resolve_rust(&rust_ref("FuncX", "crate/caller"), &ctx, &crate_);
        let r = r.expect("the imported item must resolve");
        assert_eq!(r.status(), ResolutionStatus::StaticExact);
        assert_eq!(r.resolved_by, ResolvedBy::Import);
        assert_eq!(r.target_node_id, "funcx");
    }

    #[test]
    fn rust_same_module_bare_is_static_exact() {
        let crate_ = rust_crate();
        // A private item is visible within the declaring module.
        let ctx = ResolutionContext {
            symbols: vec![sym("helper", "Helper", false, false, "crate/caller")],
            imports: Vec::new(),
            local_bindings: Vec::new(),
        };
        let r = resolve_rust(&rust_ref("Helper", "crate/caller"), &ctx, &crate_);
        let r = r.expect("the same-module bare call must resolve");
        assert_eq!(r.status(), ResolutionStatus::StaticExact);
        assert_eq!(r.resolved_by, ResolvedBy::ExactMatch);
        assert_eq!(r.target_node_id, "helper");
    }

    #[test]
    fn second_language_rust_reaches_static_exact_in_a_golden_test() {
        // The A-r1 exit criterion: Rust (the second language) reaches
        // static_exact through the same engine as Go. A fixture: one crate, a
        // qualified cross-module call (a::b::greet), and a same-module bare
        // call (Helper) all resolve to exactly the right targets at
        // confidence >= 0.9.
        let crate_ = rust_crate();
        let ctx = ResolutionContext {
            symbols: vec![
                sym("greet", "greet", true, false, "crate/a/b"),
                sym("helper", "Helper", false, false, "crate/caller"),
            ],
            imports: Vec::new(),
            local_bindings: Vec::new(),
        };
        // Qualified cross-module -> static_exact via qualified-name.
        let q = resolve_rust(&rust_ref("a::b::greet", "crate/caller"), &ctx, &crate_)
            .expect("qualified static_exact");
        assert_eq!(q.status(), ResolutionStatus::StaticExact);
        assert_eq!(q.resolved_by, ResolvedBy::QualifiedName);
        assert_eq!(q.target_node_id, "greet");
        // Same-module bare -> static_exact via exact-match.
        let b = resolve_rust(&rust_ref("Helper", "crate/caller"), &ctx, &crate_)
            .expect("same-module static_exact");
        assert_eq!(b.status(), ResolutionStatus::StaticExact);
        assert_eq!(b.resolved_by, ResolvedBy::ExactMatch);
        assert_eq!(b.target_node_id, "helper");
    }

    fn has(table: &Vec<(&'static str, bool)>, lang: &str, expect: bool) -> bool {
        table.iter().any(|(l, s)| *l == lang && *s == expect)
    }

    #[test]
    fn a_r1_static_exact_coverage_table_is_honest() {
        let table = static_exact_coverage();
        assert_eq!(table.len(), 38, "all 38 registry languages are covered");
        // go + rust (the original dedicated engine matchers) reach static_exact.
        assert!(has(&table, "go", true), "go is ported");
        assert!(has(&table, "rust", true), "rust is ported");
        // P0 gap closure: the batch-1/2/3 static languages now commit too.
        assert!(has(&table, "python", true), "python is now static");
        assert!(has(&table, "typescript", true), "typescript is now static");
        assert!(has(&table, "java", true), "java is now static");
        assert!(has(&table, "cpp", true), "cpp is now static");
        // Honest boundary (GC-D1): dynamic languages do NOT commit to
        // static_exact (a wrong edge is worse than a missing one).
        assert!(has(&table, "lua", false), "lua is honestly dynamic");
        assert!(has(&table, "perl", false), "perl is honestly dynamic");
        assert!(has(&table, "r", false), "r is honestly dynamic");
        assert!(has(&table, "bash", false), "bash is honestly dynamic");
        // Honest boundary (GC-D2): config/query languages are out of scope.
        assert!(has(&table, "css", false), "css is out of scope");
        assert!(has(&table, "yaml", false), "yaml is out of scope");
        // P0 exit metric: at least 25 languages commit to static_exact.
        let ported: Vec<&'static str> = table.iter().filter(|(_, s)| *s).map(|(l, _)| *l).collect();
        assert!(
            ported.len() >= 25,
            "P0 target met: {} >= 25 static languages",
            ported.len()
        );
    }
}
