//! P3 (W-3.2) — bespoke Delphi form (.dfm) extractor.
//!
//! A DFM file is the textual object tree of a Delphi form:
//! `object Name: TType ... end` blocks, indented two spaces per level.
//! It is a declarative form layout, not an imperative program, so this
//! clean-room, regex/token-based extractor (D6 C-a: no upstream code
//! copied) models only the *form* surface:
//!   - the top-level `object Name: TType` -> Class symbol (the form itself);
//!   - a nested `object Name: TType` -> Other symbol (a component),
//!     qualified under its parent (`module.Form1.btnOk`);
//!   - `On<Event> = Handler` bindings are NOT modelled here: they are
//!     resolved against the global symbol map by the synthesis layer
//!     (`SfcTemplateSynthesizer`), because the handler lives in the
//!     unit (.pas) file, not in the form file.
//!
//! Honest boundary (recorded per slice): the component symbols are resolved
//! text declarations. The handler references are synthesis edges (never
//! `static_exact`).

use crate::{CodeError, CodeLocation, CodeResult, ParsedSource, Resolution, Symbol, SymbolKind};

/// Extract the Delphi form surface from `source`.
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

    // The file module (line 1..last).
    let module_id = format!("sym:{stem}:sample");
    let mut symbols = vec![Symbol {
        id: module_id,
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
        language: "dfm".into(),
        resolution: Resolution::Resolved,
        signature: None,
        visibility: None,
        evidence_ids: vec![format!("ev:{path}:1")],
    }];

    // Open object blocks, innermost last: (name, qualified_name, symbol_id).
    let mut stack: Vec<(String, String, String)> = Vec::new();

    for (idx, line) in lines.iter().enumerate() {
        let line_no = (idx + 1) as u32;
        let trimmed = line.trim_start();

        // `object Name: TType` (the type may carry a trailing `;`).
        if let Some(rest) = trimmed.strip_prefix("object ") {
            let mut parts = rest.splitn(2, ':');
            let name = parts.next().unwrap_or("").trim().trim_end_matches(';');
            let ty = parts.next().unwrap_or("").trim().trim_end_matches(';');
            if is_identifier(name) && is_identifier(ty) {
                let parent_qname = stack.last().map(|(_, q, _)| q.as_str());
                let qname = match parent_qname {
                    Some(parent) => format!("{parent}.{name}"),
                    None => format!("{stem}.{name}"),
                };
                let id = format!("sym:{stem}:{qname}");
                if !symbols.iter().any(|s| s.id == id) {
                    let kind = if parent_qname.is_some() {
                        SymbolKind::Other
                    } else {
                        SymbolKind::Class
                    };
                    symbols.push(Symbol {
                        id: id.clone(),
                        name: name.to_string(),
                        qualified_name: qname.clone(),
                        kind,
                        definition: CodeLocation {
                            file_id: format!("file:{path}"),
                            revision: "worktree".into(),
                            line_start: line_no,
                            line_end: line_no,
                            qualified_name: None,
                        },
                        language: "dfm".into(),
                        resolution: Resolution::Resolved,
                        signature: None,
                        visibility: None,
                        evidence_ids: vec![format!("ev:{path}:{line_no}:{name}")],
                    });
                    stack.push((name.to_string(), qname, id));
                }
            }
        }

        // A block close: the DFM object tree is LIFO.
        if trimmed == "end" && !stack.is_empty() {
            stack.pop();
        }
    }

    Ok(ParsedSource {
        language: "dfm".into(),
        content_hash: content_hash(source),
        parser_version: "dfm-bespoke-1.0/ts-0.25.10".into(),
        symbols,
        edges: Vec::new(),
        diagnostics: Vec::new(),
    })
}

/// A single Delphi identifier segment (letters/digits/underscore, not
/// starting with a digit).
fn is_identifier(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn file_stem(path: &str) -> String {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let name = name.split('.').next().unwrap_or(name);
    name.to_string()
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
    fn dfm_extracts_form_and_components() {
        let src = "object Form1: TForm1\n\
            \n  Left = 0\n\
            \n  Caption = 'Form1'\n\
            \n  object btnOk: TButton\n\
            \n    Left = 16\n\
            \n    OnClick = DoOk\n\
            \n  end\n\
            \n  object pnlDetail: TPanel\n\
            \n    object lblName: TLabel\n\
            \n      Caption = 'Name'\n\
            \n    end\n\
            \n  end\n\
            \n  OnCreate = FormCreate\n\
            \nend\n";
        let parsed = extract("forms/main.dfm", src).expect("parse ok");
        // The file module + the form (Class) + two components (Other).
        assert!(parsed.symbols.iter().any(|s| s.kind == SymbolKind::Module));
        assert!(
            parsed
                .symbols
                .iter()
                .any(|s| s.name == "Form1" && s.kind == SymbolKind::Class),
            "the top-level object is the form class"
        );
        assert!(
            parsed
                .symbols
                .iter()
                .any(|s| s.name == "btnOk" && s.kind == SymbolKind::Other),
            "a nested object is a component"
        );
        assert!(
            parsed
                .symbols
                .iter()
                .any(|s| s.name == "lblName" && s.kind == SymbolKind::Other),
            "a doubly-nested object is a component"
        );
        // The nested components are qualified under their parent.
        assert!(
            parsed
                .symbols
                .iter()
                .any(|s| s.qualified_name == "main.Form1.pnlDetail.lblName"),
            "component qname nests under its parent"
        );
        // The extractor itself emits no edges (the synthesis layer links the
        // On<Event> bindings — the handlers live in the unit file).
        assert!(parsed.edges.is_empty());
    }

    #[test]
    fn dfm_empty_form_is_valid() {
        let parsed = extract("forms/empty.dfm", "").expect("ok");
        assert!(
            parsed.symbols.iter().any(|s| s.kind == SymbolKind::Module),
            "the file module is always present"
        );
        assert_eq!(
            parsed.symbols.len(),
            1,
            "an empty form yields only the module"
        );
    }

    #[test]
    fn dfm_symbols_validate() {
        let src = "object Form1: TForm1\n  object btnOk: TButton\n  end\nend\n";
        let parsed = extract("forms/v.dfm", src).expect("ok");
        for s in &parsed.symbols {
            s.definition.validate().expect("span valid");
        }
    }

    #[test]
    fn dfm_rejects_empty_path() {
        assert!(extract("", "object F: TF\nend\n").is_err());
    }
}
