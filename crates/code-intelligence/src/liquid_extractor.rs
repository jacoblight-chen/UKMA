//! P1 (gap closure) — bespoke Liquid template extractor.
//!
//! Liquid has no tree-sitter grammar, so it cannot ride the generic CST
//! engine. This is a clean-room, regex/token-based extractor (D6 C-a: no
//! upstream code copied) that models the *template* surface of Liquid:
//!   - `{{ variable }}` / `{{ filter | arg }}` -> Variable symbols + call edges
//!     for the filters (a wrong edge is worse than a missing one: a filter is
//!     only an edge when it is a known built-in name);
//!   - `{% include "x" %}` / `{% render "x", ... %}` -> import edges to the
//!     included/rendered file;
//!   - `{% tag %}...{% endtag %}` pairs are recognised but not modelled as
//!     symbols (they are control flow, not declarations).
//!
//! Honest boundary (recorded per slice): Liquid is a template language, NOT an
//! imperative call graph. The only edges emitted are filter-usage (call) and
//! include/render (import). There is no static_exact commitment here (the
//! resolution engine's GC-D1/D2 honest boundary applies: this language is out
//! of scope for cross-module call resolution).

use crate::{
    CodeEdge, CodeEdgeKind, CodeError, CodeLocation, CodeResult, EdgeResolution, ParsedSource,
    Resolution, Symbol, SymbolKind,
};

/// Extract the Liquid template surface from `source`.
#[allow(clippy::useless_conversion)]
pub fn extract(path: &str, source: &str) -> CodeResult<ParsedSource> {
    if path.is_empty() {
        return Err(CodeError::InvalidArgument {
            field: "path".into(),
            reason: "must be non-empty".into(),
        });
    }
    let stem = file_stem(path);
    let lines: Vec<&str> = source.lines().collect();

    // The file module (line 1).
    let module_id = format!("sym:{stem}:sample");
    let mut symbols = vec![Symbol {
        id: module_id.clone(),
        name: stem.clone(),
        qualified_name: stem.clone(),
        kind: SymbolKind::Module,
        definition: CodeLocation {
            file_id: format!("file:{path}"),
            revision: "worktree".into(),
            line_start: 1,
            line_end: lines.len() as u32,
            qualified_name: None,
        },
        language: "liquid".into(),
        resolution: Resolution::Resolved,
        signature: None,
        visibility: None,
        evidence_ids: vec![format!("ev:{path}:1")],
    }];

    let mut edges = Vec::new();
    let mut diagnostics = Vec::new();

    // Built-in Liquid filters (a bounded, well-known set). A filter usage is a
    // call edge ONLY when the filter name is in this set (a wrong edge is
    // worse than a missing one).
    const FILTERS: &[&str] = &[
        "abs",
        "append",
        "capitalize",
        "ceil",
        "compact",
        "date",
        "default",
        "divided_by",
        "downcase",
        "first",
        "floor",
        "join",
        "last",
        "lstrip",
        "minus",
        "modulo",
        "newline_to_br",
        "plus",
        "remove",
        "replace",
        "reverse",
        "round",
        "rstrip",
        "size",
        "slice",
        "sort",
        "split",
        "strip",
        "strip_newlines",
        "times",
        "uniq",
        "upcase",
    ];

    let mut symbol_seq = 0usize;
    for (idx, line) in lines.iter().enumerate() {
        let line_no = (idx + 1) as u32;

        // {{ ... }} action expressions.
        for m in match_delimited(line, "{{", "}}") {
            let inner = m.trim();
            if inner.is_empty() {
                continue;
            }
            // Split on '|' into [variable, filter, args...]. The variable is a
            // dotted path (`user.name`); model the whole path as one variable
            // symbol (the template surface does not decompose member access).
            let parts: Vec<&str> = inner.split('|').collect();
            let var_name = parts[0].trim();
            if var_name.is_empty() || !is_dotted_identifier(var_name) {
                continue;
            }
            // The variable symbol.
            let qname = format!("{stem}::{var_name}");
            let id = format!("sym:{stem}:{qname}");
            if !symbols.iter().any(|s| s.id == id) {
                symbol_seq += 1;
                let _ = symbol_seq;
                symbols.push(Symbol {
                    id: id.clone(),
                    name: var_name.to_string(),
                    qualified_name: qname,
                    kind: SymbolKind::Variable,
                    definition: CodeLocation {
                        file_id: format!("file:{path}"),
                        revision: "worktree".into(),
                        line_start: line_no,
                        line_end: line_no,
                        qualified_name: None,
                    },
                    language: "liquid".into(),
                    resolution: Resolution::Resolved,
                    signature: None,
                    visibility: None,
                    evidence_ids: vec![format!("ev:{path}:{line_no}")],
                });
            }
            // Filter usage -> call edge (only for known built-ins).
            if let Some(filter) = parts.get(1).and_then(|s| s.split_whitespace().next()) {
                if FILTERS.contains(&filter) {
                    edges.push(CodeEdge {
                        source: id,
                        target: None,
                        kind: CodeEdgeKind::Calls,
                        resolution: EdgeResolution::Unresolved,
                        confidence: Some(0.5),
                        evidence_ids: vec![format!("ev:{path}:{line_no}:{filter}")],
                        import_path: None,
                    });
                }
            }
        }

        // {% include "x" %} / {% render "x", ... %} -> import edges.
        for m in match_delimited(line, "{%", "%}") {
            let inner = m.trim();
            let lower = inner.to_ascii_lowercase();
            if let Some(target) = quoted_specifier(inner) {
                if lower.starts_with("include") || lower.starts_with("render") {
                    edges.push(CodeEdge {
                        source: module_id.clone(),
                        target: None,
                        kind: CodeEdgeKind::Imports,
                        resolution: EdgeResolution::Unresolved,
                        confidence: None,
                        evidence_ids: vec![format!("ev:{path}:{line_no}")],
                        import_path: Some(target),
                    });
                }
            }
        }
    }

    // No input is "unparsable" in the hard sense; a file with no actions is
    // still a valid (empty) template. Diagnostics are empty for well-formed
    // input.
    let _ = &mut diagnostics;

    Ok(ParsedSource {
        language: "liquid".into(),
        content_hash: content_hash(source),
        parser_version: "liquid-bespoke-1.0/ts-0.25.10".into(),
        symbols,
        edges,
        diagnostics,
    })
}

/// Find all `open...close` delimited spans in `line`, returning the inner text.
fn match_delimited(line: &str, open: &str, close: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while let Some(o) = line[i..].find(open) {
        let o_abs = i + o + open.len();
        if let Some(c) = line[o_abs..].find(close) {
            let c_abs = o_abs + c;
            out.push(line[o_abs..c_abs].to_string());
            i = c_abs + close.len();
        } else {
            break;
        }
    }
    out
}

/// A quoted specifier (`"x"` or `'x'`) inside a tag body.
fn quoted_specifier(body: &str) -> Option<String> {
    for q in ['"', '\''] {
        if let Some(start) = body.find(q) {
            let rest = &body[start + 1..];
            if let Some(end) = rest.find(q) {
                let spec = rest[..end].trim();
                if !spec.is_empty() {
                    return Some(spec.to_string());
                }
            }
        }
    }
    None
}

/// A single Liquid identifier segment (letters/digits/underscore, not starting
/// with a digit).
fn is_identifier(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// A Liquid variable: a dotted path of identifier segments (`user.name`).
fn is_dotted_identifier(s: &str) -> bool {
    !s.is_empty() && s.split('.').all(is_identifier)
}

fn file_stem(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.rsplit('.').next().unwrap_or(name).to_string()
}

fn content_hash(source: &str) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(source.as_bytes());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn liquid_extracts_variables_and_filter_calls() {
        let src = r#"{{ user.name | capitalize }}
{% include "header" %}
{% render "footer", x: 1 %}
"#;
        let parsed = extract("src/sample.liquid", src).expect("parse ok");
        // The file module + the `user` variable.
        assert!(parsed.symbols.iter().any(|s| s.kind == SymbolKind::Module));
        assert!(
            parsed
                .symbols
                .iter()
                .any(|s| s.name == "user.name" && s.kind == SymbolKind::Variable),
            "expected the user.name variable (dotted path)"
        );
        // A filter call edge (capitalize is a known built-in).
        let calls = parsed
            .edges
            .iter()
            .filter(|e| e.kind == CodeEdgeKind::Calls)
            .count();
        assert_eq!(calls, 1, "one filter call edge");
        // Two import edges (include + render).
        let imports = parsed
            .edges
            .iter()
            .filter(|e| e.kind == CodeEdgeKind::Imports)
            .count();
        assert_eq!(imports, 2, "two import edges");
        // The import paths are captured.
        let paths: Vec<&str> = parsed
            .edges
            .iter()
            .filter_map(|e| e.import_path.as_deref())
            .collect();
        assert!(paths.contains(&"header"));
        assert!(paths.contains(&"footer"));
    }

    #[test]
    fn liquid_unknown_filter_is_not_an_edge() {
        let src = "{{ value | not_a_real_filter }}\n";
        let parsed = extract("src/x.liquid", src).expect("ok");
        let calls = parsed
            .edges
            .iter()
            .filter(|e| e.kind == CodeEdgeKind::Calls)
            .count();
        assert_eq!(calls, 0, "an unknown filter is not a call edge");
    }

    #[test]
    fn liquid_empty_template_is_valid() {
        let parsed = extract("src/empty.liquid", "<p>hello</p>\n").expect("ok");
        assert!(
            parsed.symbols.iter().any(|s| s.kind == SymbolKind::Module),
            "the file module is always present"
        );
        assert!(parsed.edges.is_empty());
    }

    #[test]
    fn liquid_symbols_validate() {
        let src = "{{ a | upcase }}\n";
        let parsed = extract("src/v.liquid", src).expect("ok");
        for s in &parsed.symbols {
            s.definition.validate().expect("span valid");
        }
    }
}
