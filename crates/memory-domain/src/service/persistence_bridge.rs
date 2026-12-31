//! The `ServiceState` <-> `PersistedState` bridge, split out of
//! `service/mod.rs` (the domain's file-size ceiling).
//!
//! A child module may read its parent's private names, so nothing here is
//! more public than it was before.

use super::*;

impl MemoryService {
    pub(super) fn state_to_persisted(
        &self,
        state: &ServiceState,
    ) -> crate::persistence::PersistedState {
        use crate::persistence::PersistedState;
        fn map<T: Serialize>(values: &BTreeMap<String, T>) -> BTreeMap<String, serde_json::Value> {
            values
                .iter()
                .filter_map(|(id, value)| serde_json::to_value(value).ok().map(|v| (id.clone(), v)))
                .collect()
        }
        PersistedState {
            items: map(&state.items),
            facts: map(&state.facts),
            procedures: map(&state.procedures),
            blocks: map(&state.blocks),
            evicted: map(&state.evicted),
            pages: map(&state.pages),
            scope_records: map(&state.scopes),
            turns: map(&state.turns),
            quarantines: map(&state.quarantines),
            pipelines: map(&state.pipelines),
            idempotency: map(&state.idempotency),
            review_receipts: map(&state.review_receipts),
            trace_links: map(&state.trace_links),
            stale_traces: state.stale_trace_links.clone(),
            sequence: state.sequence,
            generation: state.generation,
            sessions: map(&state.sessions),
            extractions: map(&state.extractions),
            extraction_requests: map(&state.extraction_requests),
            summaries: map(&state.summaries),
            skills: map(&state.skills),
            rules: map(&state.rules),
            skill_audit_log: map(&state.skill_audit_log),
            gateway_keys: map(&state.gateway_keys),
            key_sequence: state.key_sequence,
            privacy: serde_json::to_value(&state.privacy).ok(),
            privacy_enabled: state.privacy_enabled,
            privacy_config: serde_json::to_value(&state.privacy_config).ok(),
            // Then rest of the canonical state (2026-12-31 inventory): these
            // used to be dropped on every restart.
            remembered: map(&state.remembered),
            acl: map(&state.acl),
            namespaces: map(&state.namespaces),
            peer_grants: map(&state.peer_grants),
            imports: map(&state.imports),
            abstract_jobs: map(&state.abstract_jobs),
            live_servers: map(&state.live_servers),
            live_nodes: map(&state.live_nodes),
            live_mounts: map(&state.live_mounts),
            gateway_upstreams: map(&state.gateway_upstreams),
            gateway_profiles: map(&state.gateway_profiles),
            upstream_usage: map(&state.upstream_usage),
            snapshot_projects: map(&state.snapshot_projects),
            recall_policy: serde_json::to_value(&state.recall_policy).ok(),
            session_auto_commit_policy: serde_json::to_value(&state.session_auto_commit_policy)
                .ok(),
            gateway_catalog: serde_json::to_value(&state.gateway_catalog).ok(),
            gateway_privacy_config: serde_json::to_value(&state.gateway_privacy_config).ok(),
            gateway_context_window: state.gateway_context_window,
            gateway_context_etag: Some(state.gateway_context_etag.clone())
                .filter(|etag| !etag.is_empty()),
            gateway_handovers: state
                .gateway_handovers
                .iter()
                .filter_map(|note| serde_json::to_value(note).ok())
                .collect(),
        }
    }

    pub(super) fn persisted_to_state(
        &self,
        persisted: &crate::persistence::PersistedState,
        state: &mut ServiceState,
    ) {
        fn restore<T: serde::de::DeserializeOwned>(
            values: &BTreeMap<String, serde_json::Value>,
            target: &mut BTreeMap<String, T>,
        ) {
            // Replace, never merge: a snapshot describes a whole scope, so a
            // record the snapshot does not mention must not survive it.
            target.clear();
            for (id, value) in values {
                if let Ok(decoded) = serde_json::from_value(value.clone()) {
                    target.insert(id.clone(), decoded);
                }
            }
        }
        state.sequence = persisted.sequence;
        state.generation = persisted.generation;
        state.stale_trace_links = persisted.stale_traces.clone();
        restore(&persisted.items, &mut state.items);
        restore(&persisted.facts, &mut state.facts);
        restore(&persisted.procedures, &mut state.procedures);
        restore(&persisted.blocks, &mut state.blocks);
        restore(&persisted.evicted, &mut state.evicted);
        restore(&persisted.pages, &mut state.pages);
        restore(&persisted.scope_records, &mut state.scopes);
        restore(&persisted.turns, &mut state.turns);
        restore(&persisted.quarantines, &mut state.quarantines);
        restore(&persisted.pipelines, &mut state.pipelines);
        restore(&persisted.idempotency, &mut state.idempotency);
        restore(&persisted.review_receipts, &mut state.review_receipts);
        restore(&persisted.trace_links, &mut state.trace_links);
        restore(&persisted.sessions, &mut state.sessions);
        restore(&persisted.extractions, &mut state.extractions);
        restore(
            &persisted.extraction_requests,
            &mut state.extraction_requests,
        );
        restore(&persisted.summaries, &mut state.summaries);
        restore(&persisted.skills, &mut state.skills);
        restore(&persisted.rules, &mut state.rules);
        restore(&persisted.skill_audit_log, &mut state.skill_audit_log);
        restore(&persisted.gateway_keys, &mut state.gateway_keys);
        state.key_sequence = persisted.key_sequence;
        state.privacy = match &persisted.privacy {
            Some(privacy) => serde_json::from_value(privacy.clone()).unwrap_or_default(),
            None => ukma_privacy::Catalog::default(),
        };
        state.privacy_enabled = persisted.privacy_enabled;
        state.privacy_config = persisted
            .privacy_config
            .as_ref()
            .and_then(|config| serde_json::from_value(config.clone()).ok())
            .unwrap_or_default();
        // The rest of the canonical state (2026-12-31 inventory): every map is
        // replaced wholesale, every scalar falls back to its default when the
        // snapshot predates the field.
        restore(&persisted.remembered, &mut state.remembered);
        restore(&persisted.acl, &mut state.acl);
        restore(&persisted.namespaces, &mut state.namespaces);
        restore(&persisted.peer_grants, &mut state.peer_grants);
        restore(&persisted.imports, &mut state.imports);
        restore(&persisted.abstract_jobs, &mut state.abstract_jobs);
        restore(&persisted.live_servers, &mut state.live_servers);
        restore(&persisted.live_nodes, &mut state.live_nodes);
        restore(&persisted.live_mounts, &mut state.live_mounts);
        restore(&persisted.gateway_upstreams, &mut state.gateway_upstreams);
        restore(&persisted.gateway_profiles, &mut state.gateway_profiles);
        restore(&persisted.upstream_usage, &mut state.upstream_usage);
        restore(&persisted.snapshot_projects, &mut state.snapshot_projects);
        state.recall_policy = persisted
            .recall_policy
            .as_ref()
            .and_then(|value| serde_json::from_value(value.clone()).ok())
            .unwrap_or_default();
        state.session_auto_commit_policy = persisted
            .session_auto_commit_policy
            .as_ref()
            .and_then(|value| serde_json::from_value(value.clone()).ok())
            .unwrap_or_default();
        state.gateway_catalog = persisted
            .gateway_catalog
            .as_ref()
            .and_then(|value| serde_json::from_value(value.clone()).ok())
            .unwrap_or_default();
        state.gateway_privacy_config = persisted
            .gateway_privacy_config
            .as_ref()
            .and_then(|value| serde_json::from_value(value.clone()).ok())
            .unwrap_or_default();
        state.gateway_context_window = persisted.gateway_context_window;
        state.gateway_context_etag = persisted.gateway_context_etag.clone().unwrap_or_default();
        state.gateway_handovers = persisted
            .gateway_handovers
            .iter()
            .filter_map(|note| serde_json::from_value(note.clone()).ok())
            .collect();
        // Derived projection: rebuilt from canonical data on the next search.
        state.index = crate::index::MemoryIndex::new();
        state.index_stale = true;
        // Derived projection: rebuilt from canonical data on the next find.
        state.skill_index = crate::skill::SkillFindIndex::default();
        state.skill_index_stale = true;
        // Derived projection: rebuilt from canonical data on the next search.
        state.rule_index = crate::skill::RuleSearchIndex::default();
        state.rule_index_stale = true;
    }
}
