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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn state_with() -> PersistedState {
        let mut state = PersistedState::default();
        state.items.insert("b".into(), json!({ "id": "b" }));
        state.items.insert("a".into(), json!({ "id": "a" }));
        state.facts.insert("f-1".into(), json!({ "id": "f-1" }));
        state.stale_traces.insert("trace-1".into());
        state.privacy = Some(json!({ "enabled": true }));
        state.privacy_enabled = true;
        state.sequence = 5;
        state.generation = 3;
        state
    }

    #[test]
    fn validate_groups_accepts_canonical_names_and_refuses_the_rest() {
        let known = vec![PackEntry::new("items", "a", json!(1))];
        validate_groups(&known).expect("canonical group is known");

        let unknown = vec![PackEntry::new("blobs", "a", json!(1))];
        let error = validate_groups(&unknown)
            .expect_err("an unknown group must be refused before any write");
        assert_eq!(error.code(), "PACK_FORMAT_UNSUPPORTED");
    }

    #[test]
    fn non_map_groups_are_not_maps_and_writes_land_in_the_right_place() {
        let state = state_with();
        assert!(group(&state, "stale_traces").is_none());
        assert!(group(&state, "privacy").is_none());
        assert!(group(&state, "privacy_enabled").is_none());
        assert!(group(&state, "meta").is_none());
        assert!(group(&state, "blobs").is_none());
        assert!(group(&state, "items").is_some());
        assert!(group_mut(&mut state_with(), "nope").is_none());

        let mut state = PersistedState::default();
        group_mut(&mut state, "facts")
            .expect("facts map")
            .insert("f-9".into(), json!({ "id": "f-9" }));
        assert!(state.facts.contains_key("f-9"));
        assert!(
            state.items.is_empty(),
            "the write must not leak into other maps"
        );
    }

    #[test]
    fn entries_of_flattens_in_stable_group_and_id_order() {
        let entries = entries_of(&state_with());
        // Groups walk CANONICAL_GROUPS (items before facts), ids sort within
        // a group, and the scalars land last in a fixed order.
        let positions: Vec<String> = entries
            .iter()
            .map(|entry| format!("{}/{}", entry.group, entry.id))
            .collect();
        assert_eq!(
            positions,
            vec![
                "items/a",
                "items/b",
                "facts/f-1",
                "stale_traces/trace-1",
                "privacy/catalog",
                "privacy_enabled/flag",
                "meta/sequence",
                "meta/generation"
            ]
        );
        let by = |g: &str, id: &str| {
            entries
                .iter()
                .find(|entry| entry.group == g && entry.id == id)
                .expect("present")
        };
        assert_eq!(
            by("stale_traces", "trace-1").value,
            Value::Bool(true),
            "a stale trace flattens to a marker, not a record"
        );
        assert_eq!(by("meta", "sequence").value, Value::from(5));
        assert_eq!(by("meta", "generation").value, Value::from(3));
        assert!(
            entries.iter().all(|entry| entry.verify()),
            "every entry carries its own digest"
        );
    }

    #[test]
    fn the_sink_ignores_unknown_meta_ids_and_tolerates_a_non_bool_flag() {
        let mut state = PersistedState {
            sequence: 7,
            generation: 4,
            ..Default::default()
        };
        let entries = vec![
            PackEntry::new("meta", "no-such-scalar", json!(9)),
            PackEntry::new("privacy_enabled", "flag", json!("not-a-bool")),
        ];
        let report = apply_entries(&mut state, &entries, ConflictPolicy::Overwrite, None, "p")
            .expect("apply");
        assert_eq!(report.overwritten, 2);
        assert_eq!(state.sequence, 7, "an unknown meta id changes nothing");
        assert_eq!(state.generation, 4);
        assert!(
            !state.privacy_enabled,
            "a non-bool flag lands as false, not a panic"
        );
    }
}
