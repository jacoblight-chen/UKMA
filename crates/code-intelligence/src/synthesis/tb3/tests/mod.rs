//! `tb3` unit tests (OP-D4): the prelude (imports + the two helpers every case
//! uses) stays here; the cases live in `t1..tN`. The original module was one
//! `#[cfg(test)] mod tests` block inside the single `tb3.rs`.

use super::*;
use crate::{CodeLocation, Resolution, Symbol, SymbolKind};
use std::collections::BTreeMap;
fn symbol(id: &str, name: &str, language: &str) -> Symbol {
    Symbol {
        id: id.to_string(),
        name: name.to_string(),
        qualified_name: name.to_string(),
        kind: SymbolKind::Function,
        definition: CodeLocation {
            file_id: "f".to_string(),
            revision: "r".to_string(),
            line_start: 1,
            line_end: 1,
            qualified_name: None,
        },
        language: language.to_string(),
        resolution: Resolution::Resolved,
        signature: None,
        visibility: None,
        evidence_ids: vec![],
    }
}
fn run(
    synthesizer: &dyn LanguageSynthesizer,
    symbols: Vec<Symbol>,
    files: Vec<(&str, &str, &str)>,
) -> Vec<SynthesizedEdge> {
    let map: BTreeMap<String, Symbol> = symbols.into_iter().map(|s| (s.id.clone(), s)).collect();
    let files: Vec<(String, String, String)> = files
        .into_iter()
        .map(|(a, b, c)| (a.to_string(), b.to_string(), c.to_string()))
        .collect();
    let ctx = SynthesisContext {
        symbols: &map,
        files: &files,
    };
    synthesizer.synthesize(&ctx)
}

/// A symbol with explicit 1-based line span (the plain helpers use 1/1).
fn symbol_at(
    id: &str,
    name: &str,
    language: &str,
    kind: SymbolKind,
    file_id: &str,
    line_start: u32,
    line_end: u32,
) -> Symbol {
    let mut s = symbol_in(id, name, language, kind, file_id);
    s.definition.line_start = line_start;
    s.definition.line_end = line_end;
    s
}

fn symbol_in(id: &str, name: &str, language: &str, kind: SymbolKind, file_id: &str) -> Symbol {
    let mut s = symbol_kind(id, name, language, kind);
    s.definition.file_id = file_id.to_string();
    s
}

/// A symbol with an explicit kind (the plain `symbol` helper is Function).
fn symbol_kind(id: &str, name: &str, language: &str, kind: SymbolKind) -> Symbol {
    let mut s = symbol(id, name, language);
    s.kind = kind;
    s
}

#[allow(clippy::too_many_arguments)]
fn symk(
    id: &str,
    name: &str,
    language: &str,
    kind: SymbolKind,
    file: &str,
    start: u32,
    end: u32,
    signature: Option<&str>,
) -> Symbol {
    Symbol {
        id: id.to_string(),
        name: name.to_string(),
        qualified_name: format!("{file}::{name}"),
        kind,
        definition: CodeLocation {
            file_id: file.to_string(),
            revision: "r".to_string(),
            line_start: start,
            line_end: end,
            qualified_name: None,
        },
        language: language.to_string(),
        resolution: Resolution::Resolved,
        signature: signature.map(|s| s.to_string()),
        visibility: None,
        evidence_ids: vec![],
    }
}

fn with_qn(mut s: Symbol, qn: &str) -> Symbol {
    s.qualified_name = qn.to_string();
    s
}

fn with_sig(mut s: Symbol, sig: &str) -> Symbol {
    s.signature = Some(sig.to_string());
    s
}

// ---- W-3.1 batch 4: JS/TS state & store family ---------------------

mod t1;
mod t2;
mod t3;
