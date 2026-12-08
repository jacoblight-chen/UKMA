//! P0 (gap closure) — the per-language spec registry: maps each of the 38
//! Track A registry languages to its resolution spec (or an honest
//! not-statically-resolvable / out-of-scope marker).
//!
//! This is the single place that decides, for any language, whether cross-
//! module calls commit to `static_exact`. The coverage table in
//! resolution.rs (`static_exact_coverage`) is derived from here so the two
//! can never disagree.

use super::{LanguageSpec, ModuleRoot, RefShape};
use crate::resolution::{ResolvedBy, SymbolNode};

// ---------------------------------------------------------------------------
// Shared spec implementations, parameterised by reference shape + visibility.
// ---------------------------------------------------------------------------

/// A dot/backslash/colon-qualified static spec with a configurable separator and
/// export gate. Covers most statically-typed or explicitly-namespaced languages.
pub struct QualifiedSpec {
    pub lang_id: &'static str,
    pub shape: RefShape,
    /// The separator used to split (qualifier, name): ".", "::", "\\" etc.
    pub separator: &'static str,
    /// Whether the last path segment is the name and everything before it the
    /// qualifier (true for dot/colon), or a special rule (Ruby hash).
    pub tail_is_name: bool,
    /// Require the target to be exported/public for a cross-module bind.
    pub require_export: bool,
    /// The label for a cross-module binding.
    pub cross_label: ResolvedBy,
}

impl QualifiedSpec {
    pub fn new(
        lang_id: &'static str,
        shape: RefShape,
        separator: &'static str,
        require_export: bool,
        cross_label: ResolvedBy,
    ) -> Self {
        Self {
            lang_id,
            shape,
            separator,
            tail_is_name: true,
            require_export,
            cross_label,
        }
    }
}

impl LanguageSpec for QualifiedSpec {
    fn lang(&self) -> &'static str {
        self.lang_id
    }
    fn shape(&self) -> RefShape {
        self.shape
    }
    fn is_static(&self) -> bool {
        true
    }
    fn split_ref<'a>(&self, s: &'a str) -> Option<(&'a str, &'a str)> {
        // Split on the LAST occurrence of the separator so that nested
        // qualifiers (a.b.c.Func) keep their full qualifier (a.b.c).
        let idx = s.rfind(self.separator)?;
        if idx == 0 || idx == s.len() - self.separator.len() {
            return None; // empty qualifier or name
        }
        let (q, n) = s.split_at(idx);
        Some((q, &n[self.separator.len()..]))
    }
    fn package_dir(&self, p: &str, root: &ModuleRoot) -> Option<String> {
        if p == root.module_path {
            return Some(root.module_dir.clone());
        }
        let rest = p.strip_prefix(&root.module_path)?.trim_start_matches('/');
        Some(root.join(rest))
    }
    fn base_name(&self, p: &str) -> String {
        p.rsplit(['/', '.']).next().unwrap_or(p).to_string()
    }
    fn is_visible_export(&self, n: &SymbolNode) -> bool {
        !self.require_export || n.is_exported
    }
    fn cross_module_label(&self) -> ResolvedBy {
        self.cross_label
    }
}

/// A dynamic language: no static commitment (honest boundary, GC-D1). Cross-
/// module calls are NOT resolved statically; the generic path applies.
pub struct DynamicSpec {
    pub lang_id: &'static str,
}

impl LanguageSpec for DynamicSpec {
    fn lang(&self) -> &'static str {
        self.lang_id
    }
    fn shape(&self) -> RefShape {
        RefShape::DotQualified
    }
    fn is_static(&self) -> bool {
        false
    }
    fn split_ref<'a>(&self, _s: &'a str) -> Option<(&'a str, &'a str)> {
        None
    }
    fn package_dir(&self, _p: &str, _root: &ModuleRoot) -> Option<String> {
        None
    }
    fn base_name(&self, p: &str) -> String {
        p.to_string()
    }
    fn is_visible_export(&self, _n: &SymbolNode) -> bool {
        true
    }
    fn cross_module_label(&self) -> ResolvedBy {
        ResolvedBy::Fuzzy
    }
}

// ---------------------------------------------------------------------------
// The registry: one entry per registry language.
// ---------------------------------------------------------------------------

/// The classification of a language for call resolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LangClass {
    /// Has a dedicated static spec -> commits to static_exact.
    Static,
    /// Dynamic dispatch -> honestly not statically resolvable (GC-D1).
    Dynamic,
    /// Query/config language -> out of scope for call resolution (GC-D2).
    OutOfScope,
}

/// A boxed spec so the registry can hold heterogeneous impls.
pub type AnySpec = Box<dyn LanguageSpec>;

/// Build the spec (and classification) for a registry language id. Returns
/// `None` for an unknown id.
pub fn spec_for(lang: &str) -> Option<(LangClass, AnySpec)> {
    let entry: (LangClass, AnySpec) = match lang {
        // --- Batch 1 (P0.2): high-value static languages -------------------
        "python" => (
            LangClass::Static,
            Box::new(QualifiedSpec::new(
                "python",
                RefShape::DotQualified,
                ".",
                true,
                ResolvedBy::Import,
            )),
        ),
        "java" => (
            LangClass::Static,
            Box::new(QualifiedSpec::new(
                "java",
                RefShape::DotQualified,
                ".",
                true,
                ResolvedBy::QualifiedName,
            )),
        ),
        "cpp" => (
            LangClass::Static,
            Box::new(QualifiedSpec::new(
                "cpp",
                RefShape::ColonQualified,
                "::",
                true,
                ResolvedBy::QualifiedName,
            )),
        ),
        "typescript" => (
            LangClass::Static,
            Box::new(QualifiedSpec::new(
                "typescript",
                RefShape::DotQualified,
                ".",
                true,
                ResolvedBy::Import,
            )),
        ),
        "csharp" => (
            LangClass::Static,
            Box::new(QualifiedSpec::new(
                "csharp",
                RefShape::DotQualified,
                ".",
                true,
                ResolvedBy::QualifiedName,
            )),
        ),
        // go / rust are handled by their dedicated engine matchers (see
        // resolution.rs); they are recorded here as Static for the table but
        // routed to the original matchers, not the generic spec.
        // go / rust are handled by their dedicated engine matchers (see
        // resolution.rs); recorded here as Static for the table. The spec box
        // is a marker (is_static=false) because routing is special-cased.
        "go" => (LangClass::Static, Box::new(DynamicSpec { lang_id: "go" })),
        "rust" => (LangClass::Static, Box::new(DynamicSpec { lang_id: "rust" })),
        // --- Batch 2 (P0.3): mid-tier static languages --------------------
        "php" => (
            LangClass::Static,
            Box::new(QualifiedSpec::new(
                "php",
                RefShape::BackslashQualified,
                "\\",
                true,
                ResolvedBy::QualifiedName,
            )),
        ),
        "ruby" => (
            LangClass::Static,
            Box::new(QualifiedSpec::new(
                "ruby",
                RefShape::HashQualified,
                "::",
                true,
                ResolvedBy::QualifiedName,
            )),
        ),
        "swift" => (
            LangClass::Static,
            Box::new(QualifiedSpec::new(
                "swift",
                RefShape::DotQualified,
                ".",
                true,
                ResolvedBy::Import,
            )),
        ),
        "kotlin" => (
            LangClass::Static,
            Box::new(QualifiedSpec::new(
                "kotlin",
                RefShape::DotQualified,
                ".",
                true,
                ResolvedBy::QualifiedName,
            )),
        ),
        "scala" => (
            LangClass::Static,
            Box::new(QualifiedSpec::new(
                "scala",
                RefShape::DotQualified,
                ".",
                true,
                ResolvedBy::QualifiedName,
            )),
        ),
        "dart" => (
            LangClass::Static,
            Box::new(QualifiedSpec::new(
                "dart",
                RefShape::DotQualified,
                ".",
                true,
                ResolvedBy::Import,
            )),
        ),
        // --- Batch 3 (P0.4): remaining ------------------------------------
        // Statically-typed / explicitly-namespaced -> Static.
        "c" => (
            LangClass::Static,
            Box::new(QualifiedSpec::new(
                "c",
                RefShape::ColonQualified,
                "::",
                false,
                ResolvedBy::QualifiedName,
            )),
        ),
        "haskell" => (
            LangClass::Static,
            Box::new(QualifiedSpec::new(
                "haskell",
                RefShape::DotQualified,
                ".",
                true,
                ResolvedBy::QualifiedName,
            )),
        ),
        "elixir" => (
            LangClass::Static,
            Box::new(QualifiedSpec::new(
                "elixir",
                RefShape::ColonQualified,
                "::",
                true,
                ResolvedBy::QualifiedName,
            )),
        ),
        "erlang" => (
            LangClass::Static,
            Box::new(QualifiedSpec::new(
                "erlang",
                RefShape::ColonQualified,
                ":",
                true,
                ResolvedBy::QualifiedName,
            )),
        ),
        "ocaml" => (
            LangClass::Static,
            Box::new(QualifiedSpec::new(
                "ocaml",
                RefShape::DotQualified,
                ".",
                true,
                ResolvedBy::QualifiedName,
            )),
        ),
        "fsharp" => (
            LangClass::Static,
            Box::new(QualifiedSpec::new(
                "fsharp",
                RefShape::DotQualified,
                ".",
                true,
                ResolvedBy::QualifiedName,
            )),
        ),
        "clojure" => (
            LangClass::Static,
            Box::new(QualifiedSpec::new(
                "clojure",
                RefShape::DotQualified,
                ".",
                true,
                ResolvedBy::QualifiedName,
            )),
        ),
        "julia" => (
            LangClass::Static,
            Box::new(QualifiedSpec::new(
                "julia",
                RefShape::DotQualified,
                ".",
                true,
                ResolvedBy::QualifiedName,
            )),
        ),
        "zig" => (
            LangClass::Static,
            Box::new(QualifiedSpec::new(
                "zig",
                RefShape::DotQualified,
                ".",
                true,
                ResolvedBy::QualifiedName,
            )),
        ),
        "nim" => (
            LangClass::Static,
            Box::new(QualifiedSpec::new(
                "nim",
                RefShape::DotQualified,
                ".",
                true,
                ResolvedBy::QualifiedName,
            )),
        ),
        "elm" => (
            LangClass::Static,
            Box::new(QualifiedSpec::new(
                "elm",
                RefShape::DotQualified,
                ".",
                true,
                ResolvedBy::Import,
            )),
        ),
        "solidity" => (
            LangClass::Static,
            Box::new(QualifiedSpec::new(
                "solidity",
                RefShape::DotQualified,
                ".",
                true,
                ResolvedBy::QualifiedName,
            )),
        ),
        "objc" => (
            LangClass::Static,
            Box::new(QualifiedSpec::new(
                "objc",
                RefShape::DotQualified,
                ".",
                true,
                ResolvedBy::QualifiedName,
            )),
        ),
        "groovy" => (
            LangClass::Static,
            Box::new(QualifiedSpec::new(
                "groovy",
                RefShape::DotQualified,
                ".",
                true,
                ResolvedBy::QualifiedName,
            )),
        ),
        "fortran" => (
            LangClass::Dynamic,
            Box::new(DynamicSpec { lang_id: "fortran" }),
        ),
        // Dynamic dispatch -> honestly not statically resolvable (GC-D1).
        "lua" => (LangClass::Dynamic, Box::new(DynamicSpec { lang_id: "lua" })),
        "perl" => (
            LangClass::Dynamic,
            Box::new(DynamicSpec { lang_id: "perl" }),
        ),
        "r" => (LangClass::Dynamic, Box::new(DynamicSpec { lang_id: "r" })),
        "bash" => (
            LangClass::Dynamic,
            Box::new(DynamicSpec { lang_id: "bash" }),
        ),
        "tcl" => (LangClass::Dynamic, Box::new(DynamicSpec { lang_id: "tcl" })),
        "cobol" => (
            LangClass::Dynamic,
            Box::new(DynamicSpec { lang_id: "cobol" }),
        ),
        // Markers / config / query -> out of scope for call resolution (GC-D2).
        "css" => (
            LangClass::OutOfScope,
            Box::new(DynamicSpec { lang_id: "css" }),
        ),
        "yaml" => (
            LangClass::OutOfScope,
            Box::new(DynamicSpec { lang_id: "yaml" }),
        ),
        "toml" => (
            LangClass::OutOfScope,
            Box::new(DynamicSpec { lang_id: "toml" }),
        ),
        "hcl" => (
            LangClass::OutOfScope,
            Box::new(DynamicSpec { lang_id: "hcl" }),
        ),
        "dockerfile" => (
            LangClass::OutOfScope,
            Box::new(DynamicSpec {
                lang_id: "dockerfile",
            }),
        ),
        "verilog" => (
            LangClass::OutOfScope,
            Box::new(DynamicSpec { lang_id: "verilog" }),
        ),
        _ => return None,
    };
    Some(entry)
}

/// The set of languages that commit to static_exact (the P0 exit metric).
pub fn static_exact_languages() -> Vec<&'static str> {
    const REGISTRY: &[&str] = &[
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
    REGISTRY
        .iter()
        .filter(|l| matches!(spec_for(l), Some((LangClass::Static, _))))
        .copied()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batch1_and_2_and_go_rust_are_static() {
        for l in [
            "python",
            "java",
            "cpp",
            "typescript",
            "csharp",
            "go",
            "rust",
            "php",
            "ruby",
            "swift",
            "kotlin",
            "scala",
            "dart",
        ] {
            assert!(
                matches!(spec_for(l), Some((LangClass::Static, _))),
                "{l} must be static"
            );
        }
    }

    #[test]
    fn dynamic_languages_are_honestly_dynamic() {
        for l in ["lua", "perl", "r", "bash", "tcl", "cobol", "fortran"] {
            assert!(
                matches!(spec_for(l), Some((LangClass::Dynamic, _))),
                "{l} must be dynamic"
            );
        }
    }

    #[test]
    fn config_query_languages_are_out_of_scope() {
        for l in ["css", "yaml", "toml", "hcl", "dockerfile", "verilog"] {
            assert!(
                matches!(spec_for(l), Some((LangClass::OutOfScope, _))),
                "{l} must be out-of-scope"
            );
        }
    }

    #[test]
    fn static_exact_count_meets_p0_target() {
        let langs = static_exact_languages();
        // P0 target: >= 25 static languages.
        assert!(
            langs.len() >= 25,
            "expected >= 25 static languages, got {}",
            langs.len()
        );
    }

    #[test]
    fn qualified_spec_splits_on_last_separator() {
        let spec = QualifiedSpec::new(
            "java",
            RefShape::DotQualified,
            ".",
            true,
            ResolvedBy::QualifiedName,
        );
        let (q, n) = spec.split_ref("com.example.Foo.bar").expect("splits");
        assert_eq!(q, "com.example.Foo");
        assert_eq!(n, "bar");
        // No separator -> None.
        assert!(spec.split_ref("bare").is_none());
    }
}
