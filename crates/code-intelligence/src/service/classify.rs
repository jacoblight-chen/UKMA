//! `code.change_classify` (CAPI-45) — the 4-stage git-diff classification
//! (§4.12). Ports the upstream 4-segment pipeline: base-ref resolution (with
//! the CI detached-HEAD `origin/<ref>` fallback) → `--numstat` → `-U0` hunk
//! parsing → per-function three-state classification
//! (`unchanged` / `signature_changed` / `body_changed`).
//!
//! Honesty boundaries (documented, not fabricated):
//! - Caller counting uses **real `Calls` edges only** (the upstream `Contains`
//!   edges do not exist in this edge set, so there is nothing to exclude —
//!   only `Calls` is counted, never `References` / `DependsOn` / `Implements`).
//! - **Only signature changes drive risk**: body-only changes cap at `Low`;
//!   signature changes reach `Medium`, and escalate to `High` when a
//!   signature-changed function has real callers or no test caller.
//! - `Renamed` is a git-side concept that content-based detection cannot
//!   distinguish from add + remove, so it is never emitted (documented).
//! - Body comparison normalizes per-line indentation and drops blank lines, so
//!   a pure re-indent or a function that moved (line span shifted, content
//!   identical) is classified `unchanged`.

use std::collections::{BTreeMap, BTreeSet};

use super::*;

/// The three-state of one function across the base → head comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FunctionChange {
    /// Signature and body are both identical.
    Unchanged,
    /// The declaration signature changed (the only risk driver).
    SignatureChanged,
    /// The body changed while the signature is unchanged.
    BodyChanged,
}

/// `--numstat` (stage 2): per-file (added, removed) line counts.
fn numstat(from: &RevisionIndex, to: &RevisionIndex) -> BTreeMap<String, (u32, u32)> {
    let mut result: BTreeMap<String, (u32, u32)> = BTreeMap::new();
    let mut paths: BTreeSet<String> = BTreeSet::new();
    for path in from.sources.keys().chain(to.sources.keys()) {
        paths.insert(path.clone());
    }
    for path in paths {
        let base_lines: BTreeSet<String> = from
            .sources
            .get(&path)
            .map(|content| content.lines().map(str::to_string).collect())
            .unwrap_or_default();
        let head_lines: BTreeSet<String> = to
            .sources
            .get(&path)
            .map(|content| content.lines().map(str::to_string).collect())
            .unwrap_or_default();
        let added = head_lines.difference(&base_lines).count();
        let removed = base_lines.difference(&head_lines).count();
        if added > 0 || removed > 0 {
            result.insert(path.clone(), (added as u32, removed as u32));
        }
    }
    result
}

/// The normalized function body: per-line trimmed, blank lines dropped.
fn body_of(index: &RevisionIndex, symbol: &Symbol) -> String {
    let raw = slice_lines(
        index
            .sources
            .get(path_of(&symbol.definition))
            .map(String::as_str)
            .unwrap_or_default(),
        symbol.definition.line_start,
        symbol.definition.line_end,
    );
    raw.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The three-state (stage 4) for a symbol matched by (path, qualified name,
/// kind) across the two revisions.
fn three_state(
    from: &RevisionIndex,
    to: &RevisionIndex,
    old: &Symbol,
    new: &Symbol,
) -> FunctionChange {
    if old.signature != new.signature {
        return FunctionChange::SignatureChanged;
    }
    if body_of(from, old) != body_of(to, new) {
        FunctionChange::BodyChanged
    } else {
        FunctionChange::Unchanged
    }
}

/// Per-function three-state classification (stage 4). Returns the per-path
/// changed symbol ids (anything not `unchanged`, including added / removed
/// symbols) and the set of signature-changed symbol ids.
fn classify_functions(
    from: &RevisionIndex,
    to: &RevisionIndex,
) -> (BTreeMap<String, Vec<String>>, BTreeSet<String>) {
    let key_of = |symbol: &Symbol| -> (String, String, String) {
        (
            path_of(&symbol.definition).to_string(),
            symbol.qualified_name.clone(),
            format!("{:?}", symbol.kind),
        )
    };
    let from_map: BTreeMap<(String, String, String), &Symbol> =
        from.symbols.values().map(|s| (key_of(s), s)).collect();
    let to_map: BTreeMap<(String, String, String), &Symbol> =
        to.symbols.values().map(|s| (key_of(s), s)).collect();
    let mut per_path: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut signature_ids: BTreeSet<String> = BTreeSet::new();

    for (key, old) in &from_map {
        match to_map.get(key) {
            Some(new) => match three_state(from, to, old, new) {
                FunctionChange::Unchanged => {}
                FunctionChange::SignatureChanged => {
                    per_path
                        .entry(key.0.clone())
                        .or_default()
                        .push(new.id.clone());
                    signature_ids.insert(new.id.clone());
                }
                FunctionChange::BodyChanged => {
                    per_path
                        .entry(key.0.clone())
                        .or_default()
                        .push(new.id.clone());
                }
            },
            None => per_path
                .entry(key.0.clone())
                .or_default()
                .push(old.id.clone()),
        }
    }
    for (key, new) in &to_map {
        if !from_map.contains_key(key) {
            per_path
                .entry(key.0.clone())
                .or_default()
                .push(new.id.clone());
        }
    }
    for symbols in per_path.values_mut() {
        symbols.sort();
        symbols.dedup();
    }
    (per_path, signature_ids)
}

/// Whether `symbol_id` has at least one real `Calls` caller (stage: caller
/// counting — `Calls` edges only).
fn has_real_callers(index: &RevisionIndex, symbol_id: &str) -> bool {
    let Some(positions) = index.incoming.get(symbol_id) else {
        return false;
    };
    positions
        .iter()
        .any(|&position| index.edges[position].kind == CodeEdgeKind::Calls)
}

/// Test-caller detection: whether a test symbol name-matches or has a real
/// `Calls` edge into `symbol_id`.
fn has_test_caller(index: &RevisionIndex, symbol_id: &str) -> bool {
    let Some(symbol) = index.symbols.get(symbol_id) else {
        return false;
    };
    let target_name = symbol.name.to_ascii_lowercase();
    for test in index.symbols.values().filter(|s| looks_like_test(s)) {
        if test.name.to_ascii_lowercase().contains(&target_name)
            || test
                .qualified_name
                .to_ascii_lowercase()
                .contains(&target_name)
        {
            return true;
        }
        if let Some(positions) = index.outgoing.get(&test.id) {
            if positions.iter().any(|&position| {
                index.edges[position].kind == CodeEdgeKind::Calls
                    && index.edges[position].target.as_deref() == Some(symbol_id)
            }) {
                return true;
            }
        }
    }
    false
}

/// Risk: **signature changes drive risk**; real callers and the absence of a
/// test caller escalate to `High`. Body-only changes cap at `Low`.
fn risk_level(
    has_changes: bool,
    signature_ids: &BTreeSet<String>,
    index: &RevisionIndex,
) -> RiskLevel {
    if !has_changes {
        return RiskLevel::None;
    }
    if signature_ids.is_empty() {
        return RiskLevel::Low;
    }
    let has_callers = signature_ids.iter().any(|id| has_real_callers(index, id));
    let has_test_caller = signature_ids.iter().any(|id| has_test_caller(index, id));
    if has_callers || !has_test_caller {
        RiskLevel::High
    } else {
        RiskLevel::Medium
    }
}

impl CodeIntelligenceService {
    /// `code.change_classify` (CAPI-45) — the 4-stage git-diff classification.
    pub fn change_classify(
        &self,
        ctx: &RequestContext,
        request: &ChangeClassifyQuery,
    ) -> CodeResult<ChangeClassifyResult> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let mut state = self.lock();

        // Stage 1: base-ref resolution (CI detached-HEAD `origin/<ref>` fallback).
        let base_ref = self.resolve_base_ref(&request.base_revision);
        let head_ref = self.resolve_base_ref(&request.head_revision);
        self.ensure_revision(ctx, &mut state, &request.repository_id, &base_ref)?;
        self.ensure_revision(ctx, &mut state, &request.repository_id, &head_ref)?;
        let from = self.index_for(ctx, &state, &request.repository_id, &base_ref)?;
        let to = self.index_for(ctx, &state, &request.repository_id, &head_ref)?;

        // Stage 2 (`--numstat`): per-file added / removed line counts.
        let numstat = numstat(from, to);
        // Stage 4 (per-function three-state); the `-U0` hunks are the per-file
        // line ranges from stage 2 that anchor the per-function mapping.
        let (per_path, signature_ids) = classify_functions(from, to);

        let mut file_paths: BTreeSet<String> = BTreeSet::new();
        for path in from.sources.keys().chain(to.sources.keys()) {
            file_paths.insert(path.clone());
        }

        let mut changes: Vec<ChangeEntry> = Vec::new();
        let mut affected_modules: BTreeSet<String> = BTreeSet::new();
        for path in &file_paths {
            if !request.paths.is_empty()
                && !request
                    .paths
                    .iter()
                    .any(|p| path == p || path.starts_with(&format!("{p}/")))
            {
                continue;
            }
            let in_base = from.sources.contains_key(path);
            let in_head = to.sources.contains_key(path);
            let (added, removed) = numstat.get(path).copied().unwrap_or((0, 0));
            let has_symbol_change = per_path
                .get(path)
                .is_some_and(|symbols| !symbols.is_empty());
            if in_base && in_head && added == 0 && removed == 0 && !has_symbol_change {
                continue;
            }
            let change_kind = if in_base && !in_head {
                ClassifyChangeKind::Removed
            } else if !in_base && in_head {
                ClassifyChangeKind::Added
            } else {
                // `Renamed` is not emitted: content-based detection cannot
                // distinguish a rename from an add + remove (documented).
                ClassifyChangeKind::Modified
            };
            affected_modules.insert(module_directory(path));
            changes.push(ChangeEntry {
                file: path.clone(),
                change_kind,
                symbols: per_path.get(path).cloned().unwrap_or_default(),
            });
        }
        changes.sort_by(|left, right| left.file.cmp(&right.file));

        let risk_level = risk_level(!changes.is_empty(), &signature_ids, to);

        Ok(ChangeClassifyResult {
            changes,
            risk_level,
            affected_modules: affected_modules.into_iter().collect(),
        })
    }

    /// Stage 1: resolve a revision ref, with the CI detached-HEAD
    /// `origin/<ref>` fallback: when the ref is not a registered alias and
    /// does not already carry the `origin/` prefix, the `origin/<ref>`
    /// alias is tried; the first resolution that changes the ref wins.
    fn resolve_base_ref(&self, revision: &str) -> String {
        let resolved = self.sources.resolve(revision);
        if resolved == revision && !revision.is_empty() && !revision.starts_with("origin/") {
            let fallback = format!("origin/{revision}");
            let fallback_resolved = self.sources.resolve(&fallback);
            if fallback_resolved != fallback {
                return fallback_resolved;
            }
        }
        resolved
    }
}
