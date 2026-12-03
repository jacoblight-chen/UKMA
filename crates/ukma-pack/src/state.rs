//! Bridge between the pack container and the canonical memory state.
//!
//! `PersistedState` is already the serialized shape of everything canonical
//! (ADR-021, ADR-070), so a pack is that document flattened into one entry per
//! record. Flattening is what makes `skip | overwrite | rename` meaningful: the
//! policy is decided per record, not per pack.

use std::collections::BTreeMap;

use memory_domain::persistence::PersistedState;
use serde_json::Value;

use crate::{import_into, ConflictPolicy, ImportReport, PackEntry, PackError, PackSink, Result};

/// Every group a pack may carry, in a stable order.
pub const CANONICAL_GROUPS: [&str; 22] = [
    "items",
    "facts",
    "procedures",
    "blocks",
    "evicted",
    "pages",
    "scopes",
    "turns",
    "quarantines",
    "pipelines",
    "idempotency",
    "trace_links",
    "stale_traces",
    "sessions",
    "extractions",
    "extraction_requests",
    "summaries",
    "skills",
    "rules",
    "privacy",
    "privacy_enabled",
    "meta",
];

/// The groups this build can actually round-trip.
pub fn group_names() -> &'static [&'static str] {
    &CANONICAL_GROUPS
}

/// Read one canonical map by its pack name.
///
/// `stale_traces`, `privacy`, `privacy_enabled` and `meta` are not maps and are
/// handled by the sink directly; they return `None` here.
pub fn group<'a>(state: &'a PersistedState, name: &str) -> Option<&'a BTreeMap<String, Value>> {
    Some(match name {
        "items" => &state.items,
        "facts" => &state.facts,
        "procedures" => &state.procedures,
        "blocks" => &state.blocks,
        "evicted" => &state.evicted,
        "pages" => &state.pages,
        "scopes" => &state.scope_records,
        "turns" => &state.turns,
        "quarantines" => &state.quarantines,
        "pipelines" => &state.pipelines,
        "idempotency" => &state.idempotency,
        "trace_links" => &state.trace_links,
        "sessions" => &state.sessions,
        "extractions" => &state.extractions,
        "extraction_requests" => &state.extraction_requests,
        "summaries" => &state.summaries,
        "skills" => &state.skills,
        "rules" => &state.rules,
        _ => return None,
    })
}

/// Write one canonical map by its pack name.
pub fn group_mut<'a>(
    state: &'a mut PersistedState,
    name: &str,
) -> Option<&'a mut BTreeMap<String, Value>> {
    Some(match name {
        "items" => &mut state.items,
        "facts" => &mut state.facts,
        "procedures" => &mut state.procedures,
        "blocks" => &mut state.blocks,
        "evicted" => &mut state.evicted,
        "pages" => &mut state.pages,
        "scopes" => &mut state.scope_records,
        "turns" => &mut state.turns,
        "quarantines" => &mut state.quarantines,
        "pipelines" => &mut state.pipelines,
        "idempotency" => &mut state.idempotency,
        "trace_links" => &mut state.trace_links,
        "sessions" => &mut state.sessions,
        "extractions" => &mut state.extractions,
        "extraction_requests" => &mut state.extraction_requests,
        "summaries" => &mut state.summaries,
        "skills" => &mut state.skills,
        "rules" => &mut state.rules,
        _ => return None,
    })
}

/// Flatten canonical state into pack entries, ordered by `(group, id)`.
///
/// Order is part of the format: it decides the resume cursor and the digest.
pub fn entries_of(state: &PersistedState) -> Vec<PackEntry> {
    let mut entries: Vec<PackEntry> = Vec::new();
    for name in CANONICAL_GROUPS {
        if let Some(map) = group(state, name) {
            for (id, value) in map {
                entries.push(PackEntry::new(name, id.clone(), value.clone()));
            }
        }
    }
    for trace_id in &state.stale_traces {
        entries.push(PackEntry::new(
            "stale_traces",
            trace_id.clone(),
            Value::Bool(true),
        ));
    }
    if let Some(privacy) = &state.privacy {
        entries.push(PackEntry::new("privacy", "catalog", privacy.clone()));
    }
    entries.push(PackEntry::new(
        "privacy_enabled",
        "flag",
        Value::Bool(state.privacy_enabled),
    ));
    entries.push(PackEntry::new(
        "meta",
        "sequence",
        Value::from(state.sequence),
    ));
    entries.push(PackEntry::new(
        "meta",
        "generation",
        Value::from(state.generation),
    ));
    entries
}

/// Apply verified pack entries onto a state.
///
/// The state is merged, not replaced: `skip` keeps what is there, `overwrite`
/// replaces record by record, `rename` lands the pack's copy beside it.
pub fn apply_entries(
    state: &mut PersistedState,
    entries: &[PackEntry],
    policy: ConflictPolicy,
    resume_after: Option<&str>,
    pack_id: &str,
) -> Result<ImportReport> {
    validate_groups(entries)?;
    let mut sink = StateSink { state };
    Ok(import_into(
        entries,
        &mut sink,
        policy,
        resume_after,
        pack_id,
    ))
}

struct StateSink<'a> {
    state: &'a mut PersistedState,
}

impl PackSink for StateSink<'_> {
    fn contains(&self, group_name: &str, id: &str) -> bool {
        match group_name {
            "stale_traces" => self.state.stale_traces.contains(id),
            "privacy" => self.state.privacy.is_some(),
            other => group(self.state, other)
                .map(|map| map.contains_key(id))
                .unwrap_or(false),
        }
    }

    fn put(&mut self, group_name: &str, id: &str, value: Value) {
        match group_name {
            "privacy" => self.state.privacy = Some(value),
            "privacy_enabled" => self.state.privacy_enabled = value.as_bool().unwrap_or(false),
            "stale_traces" => {
                self.state.stale_traces.insert(id.to_string());
            }
            "meta" => {
                let number = value.as_u64().unwrap_or_default();
                match id {
                    "sequence" => self.state.sequence = number,
                    "generation" => self.state.generation = number,
                    _ => {}
                }
            }
            other => {
                if let Some(map) = group_mut(self.state, other) {
                    map.insert(id.to_string(), value);
                }
            }
        }
    }
}

/// Reject an entry list that names a group this build does not know.
///
/// Called before writing: an unknown group means the pack came from a newer
/// producer, and importing the part it recognises would silently lose the rest.
pub fn validate_groups(entries: &[PackEntry]) -> Result<()> {
    for entry in entries {
        if !CANONICAL_GROUPS.contains(&entry.group.as_str()) {
            return Err(PackError::FormatUnsupported(format!(
                "pack carries unknown group `{}`",
                entry.group
            )));
        }
    }
    Ok(())
}
