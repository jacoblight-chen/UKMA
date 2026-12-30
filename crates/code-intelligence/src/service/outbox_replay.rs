//! The `kill -9` outbox replay consumer (the production consumer of
//! [`CodeGraphStore::outbox_pending`]).
//!
//! Split out of `analysis.rs` so the replay policy has a home of its own: the
//! analysis module owns parse/restore/persist, this module owns the boot replay
//! of revisions a crash left pending in the durable outbox.

use super::*;

/// The report of one [`CodeIntelligenceService::replay_pending_outbox`] pass:
/// what the `kill -9` outbox set held and what the replay did with it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OutboxReplayReport {
    /// Revisions replayed into the live graph and acked.
    pub replayed: u64,
    /// Well-formed but stale (historical) revisions: acked, not projected.
    pub skipped_stale: u64,
    /// Hard mismatches (schema / fingerprint / scope): **not** acked, so the
    /// next pass retries them (at-least-once).
    pub refused: u64,
}

impl CodeIntelligenceService {
    /// Replay the `kill -9` outbox set — the production consumer of
    /// [`CodeGraphStore::outbox_pending`].
    ///
    /// [`Self::persist_revision`] appends each revision to the durable outbox
    /// and acks it; a `kill -9` between the append and the ack leaves the
    /// revision pending. This is the replay consumer that `persist_revision`'s
    /// contract promises: it loads the pending entries for `scope`, restores
    /// each well-formed one into the live in-memory graph (the same schema /
    /// fingerprint / scope gates `try_restore` applies), and acks it. A
    /// revision that is well-formed but stale (historical) is acked without
    /// being projected; a hard mismatch (schema / fingerprint / scope) is
    /// **not** acked, so the next pass retries it (at-least-once).
    ///
    /// Hosts that wire a durable [`CodeGraphStore`] call this once at boot, so
    /// a crash leftover is projected without waiting for the next matching
    /// analysis. Without a store there is nothing to replay (the in-process
    /// shape), and the report is zero.
    pub fn replay_pending_outbox(
        &self,
        ctx: &RequestContext,
        scope: &ScopeRef,
    ) -> CodeResult<OutboxReplayReport> {
        self.authorizer.require_scope(ctx, SCOPE_INDEX)?;
        let Some(store) = &self.graph_store else {
            return Ok(OutboxReplayReport::default());
        };
        let pending = store.outbox_pending(scope)?;
        let mut report = OutboxReplayReport::default();
        for payload in &pending {
            if payload.stale {
                // Historical record: ack so the pending set stays clean; it is
                // not projected (the next matching analysis re-parses it).
                store.outbox_ack(scope, &payload.revision_id)?;
                report.skipped_stale += 1;
                continue;
            }
            let index = match Self::restore_index_from_payload(ctx, payload) {
                Ok(index) => index,
                Err(_) => {
                    // A hard mismatch: leave it pending for the next pass.
                    report.refused += 1;
                    continue;
                }
            };
            let nodes = index.symbols.len() as u64;
            let edges = index.edges.len() as u64;
            let key = RevisionKey::new(scope, &payload.repository_id, &payload.revision_id);
            let label = key.label();
            let revision_id = payload.revision_id.clone();
            {
                let mut state = self.lock();
                state.revisions.insert(label, index);
                // Only seed `latest` when empty: a replayed historical revision
                // must never overwrite a newer one the live graph already holds.
                state
                    .latest
                    .entry(repository_latest_key(scope, &payload.repository_id))
                    .or_insert(revision_id);
                state.restored_revisions += 1;
                state.restored_nodes += nodes;
                state.restored_edges += edges;
            }
            store.outbox_ack(scope, &payload.revision_id)?;
            report.replayed += 1;
        }
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::{InMemoryCodeGraphStore, PERSISTED_REVISION_SCHEMA};
    use crate::UnportedParser;
    use ukma_contracts::{Consistency, RequestContext};

    fn port() -> Arc<dyn CodeGraphStore> {
        Arc::new(InMemoryCodeGraphStore::new())
    }

    fn service_with(store: &Arc<dyn CodeGraphStore>) -> CodeIntelligenceService {
        CodeIntelligenceService::new(
            Arc::new(UnportedParser::new()),
            Arc::new(InMemorySources::new()),
        )
        .with_graph_store(Arc::clone(store))
    }

    fn self_scope(tenant: &str) -> ScopeRef {
        ScopeRef {
            tenant_id: tenant.into(),
            project_id: "project-s03".into(),
            repo_id: None,
            workspace_id: None,
            agent_id: None,
            session_id: None,
        }
    }

    fn ctx(scope: ScopeRef, scopes: Vec<String>) -> RequestContext {
        RequestContext {
            request_id: "req-replay".into(),
            trace_id: "trace-replay".into(),
            scope,
            principal_id: "tester".into(),
            scopes,
            deadline_at: None,
            consistency: Consistency::ReadYourWrites,
            required_generation: None,
            snapshot_id: None,
            idempotency_key: None,
            expected_etag: None,
            delegation_token: None,
        }
    }

    fn minimal_payload(scope: ScopeRef) -> crate::persistence::PersistedCodeRevision {
        crate::persistence::PersistedCodeRevision {
            schema: PERSISTED_REVISION_SCHEMA,
            scope,
            repository_id: "repo-1".to_string(),
            revision_id: "cafe1234".to_string(),
            generation: "gen-test".to_string(),
            fingerprint: String::new(),
            stale: false,
            manifest: CodeAnalysisManifest {
                repository_id: "repo-1".to_string(),
                commit_sha: "cafe1234".to_string(),
                parser_profile: "default".to_string(),
                indexed_files: 1,
                skipped_files: 0,
                diagnostics: Vec::new(),
                graph_generation: "gen-test".to_string(),
            },
            symbols: Vec::new(),
            edges: Vec::new(),
            routes: Vec::new(),
            synthesized: Vec::new(),
            synthesis_elapsed_ms: 0,
            synthesis_deferred: 0,
            sources: BTreeMap::new(),
        }
        .with_fingerprint()
    }

    /// Positive: a `kill -9` leftover (saved + appended, never acked) is
    /// replayed into the live graph and acked — the production consumer of
    /// `outbox_pending`.
    #[test]
    fn positive_replay_pending_outbox_restores_a_crash_leftover() {
        let store = port();
        let service = service_with(&store);
        let scope = self_scope("tenant-s03");
        let mut payload = minimal_payload(scope.clone());
        payload
            .sources
            .insert("src/lib.rs".to_string(), "fn alpha() {}\n".to_string());
        let payload = payload.with_fingerprint();
        let lease = store.claim_writer(&scope, "unit").expect("lease");
        store
            .save_revision(&scope, &lease, &payload, None)
            .expect("saved");
        // The crash: appended to the outbox but never acked.
        store.outbox_append(&scope, &payload).expect("appended");
        assert_eq!(store.outbox_pending(&scope).expect("pending").len(), 1);

        let report = service
            .replay_pending_outbox(&ctx(scope.clone(), vec!["code:index".into()]), &scope)
            .expect("replay");
        assert_eq!(report.replayed, 1);
        assert_eq!(report.refused, 0);
        assert_eq!(report.skipped_stale, 0);
        // The leftover is acked: the pending set is clean.
        assert!(store.outbox_pending(&scope).expect("pending").is_empty());
        // The live graph now carries the restored revision.
        let view = service
            .graph_status(
                &ctx(scope, vec!["code:read".into()]),
                &GraphStatusQuery::default(),
            )
            .expect("status");
        assert_eq!(
            view.in_memory_revisions, 1,
            "the replay projected the revision into the live graph"
        );
        assert_eq!(view.outbox_pending, 0);
    }

    /// Negative: a payload whose fingerprint does not match its content is a
    /// hard mismatch — it is **not** acked, so the next pass retries it.
    #[test]
    fn negative_replay_refuses_a_fingerprint_mismatch_and_keeps_it_pending() {
        let store = port();
        let service = service_with(&store);
        let scope = self_scope("tenant-s03");
        // Fingerprint over empty sources, then mutate the content: the stored
        // fingerprint no longer matches.
        let payload = minimal_payload(scope.clone());
        let mut payload = payload;
        payload
            .sources
            .insert("src/lib.rs".to_string(), "fn beta() {}\n".to_string());
        store.outbox_append(&scope, &payload).expect("appended");

        let report = service
            .replay_pending_outbox(&ctx(scope.clone(), vec!["code:index".into()]), &scope)
            .expect("replay");
        assert_eq!(report.refused, 1, "the mismatch is refused, not replayed");
        assert_eq!(report.replayed, 0);
        assert_eq!(
            store.outbox_pending(&scope).expect("pending").len(),
            1,
            "a refused entry stays pending for the next pass"
        );
    }

    /// Positive: a well-formed but stale (historical) revision is acked
    /// without being projected into the live graph.
    #[test]
    fn positive_replay_skips_a_stale_revision() {
        let store = port();
        let service = service_with(&store);
        let scope = self_scope("tenant-s03");
        let mut payload = minimal_payload(scope.clone());
        payload.stale = true;
        let payload = payload.with_fingerprint();
        store.outbox_append(&scope, &payload).expect("appended");

        let report = service
            .replay_pending_outbox(&ctx(scope.clone(), vec!["code:index".into()]), &scope)
            .expect("replay");
        assert_eq!(report.skipped_stale, 1);
        assert_eq!(report.replayed, 0);
        assert!(
            store.outbox_pending(&scope).expect("pending").is_empty(),
            "the stale entry is acked (not projected)"
        );
    }

    /// Authorization: replay is an index-maintenance operation — a caller
    /// without `code:index` is refused.
    #[test]
    fn authorization_replay_requires_the_index_scope() {
        let store = port();
        let service = service_with(&store);
        let scope = self_scope("tenant-s03");
        let error = service
            .replay_pending_outbox(
                &ctx(scope, vec!["code:read".into()]),
                &self_scope("tenant-s03"),
            )
            .expect_err("refused");
        assert_eq!(error.code(), "FORBIDDEN");
    }
}
