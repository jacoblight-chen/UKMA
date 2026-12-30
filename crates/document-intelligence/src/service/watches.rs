//! Remote-resource watch registration and scheduled refresh (ADR-084).

use super::*;

impl DocumentService {
    /// `document.watch` — register a watch on a remote resource.
    ///
    /// Fail-closed: an empty url or a schedule below the floor is
    /// `WATCH_INVALID_TARGET`, and nothing is registered.
    pub fn register_watch(
        &self,
        ctx: &RequestContext,
        url: &str,
        source_ref: &str,
        schedule_seconds: u64,
    ) -> Result<WatchView> {
        self.authorizer.require_scope(ctx, SCOPE_INDEX)?;
        if url.trim().is_empty() {
            return Err(DocumentError::WatchInvalidTarget {
                reason: "url is empty".into(),
            });
        }
        if schedule_seconds < WATCH_SCHEDULE_FLOOR_SECONDS {
            return Err(DocumentError::WatchInvalidTarget {
                reason: format!(
                    "schedule is {schedule_seconds}s, the floor is {WATCH_SCHEDULE_FLOOR_SECONDS}s"
                ),
            });
        }
        if source_ref.trim().is_empty() {
            return Err(DocumentError::WatchInvalidTarget {
                reason: "source_ref is empty".into(),
            });
        }
        let now = (self.clock)();
        let mut state = self.lock();
        let watch_id = format!("watch-{}", state.next_sequence());
        let registration = WatchRegistration {
            watch_id: watch_id.clone(),
            scope: ctx.scope.clone(),
            url: url.to_string(),
            source_ref: source_ref.to_string(),
            schedule_seconds,
            next_due_at: now + schedule_seconds as i64,
            last_revision: None,
            stale: false,
        };
        state.watches.insert(watch_id.clone(), registration);
        Ok(state.view_of(&watch_id).expect("just inserted"))
    }

    /// `document.unwatch` — remove a registered watch.
    pub fn unwatch(&self, ctx: &RequestContext, watch_id: &str) -> Result<bool> {
        self.authorizer.require_scope(ctx, SCOPE_INDEX)?;
        let mut state = self.lock();
        let removed = state
            .watches
            .remove(watch_id)
            .filter(|watch| scope_eq(&watch.scope, &ctx.scope));
        if removed.is_none() {
            return Err(DocumentError::NotFound {
                resource: format!("watch {watch_id}"),
            });
        }
        Ok(true)
    }

    /// `document.watch_list` — the caller's watches, in registration order.
    pub fn list_watches(&self, ctx: &RequestContext) -> Result<Vec<WatchView>> {
        self.authorizer.require_scope(ctx, SCOPE_READ)?;
        let state = self.lock();
        Ok(state
            .watches
            .iter()
            .filter(|(_, watch)| scope_eq(&watch.scope, &ctx.scope))
            .filter_map(|(_, watch)| state.view_of(&watch.watch_id))
            .collect())
    }

    /// The ADR-084 refresh pass: re-read and re-parse every watch whose
    /// schedule is due. A per-watch failure is contained — it marks that watch
    /// `stale` and publishes `document.watch.stale`, and the pass still
    /// reports success for the rest.
    pub fn refresh_due_watches(&self, now: i64) -> Result<WatchRefreshReport> {
        let due: Vec<WatchRegistration> = {
            let state = self.lock();
            state
                .watches
                .values()
                .filter(|watch| watch.next_due_at <= now)
                .cloned()
                .collect()
        };
        if due.is_empty() {
            return Ok(WatchRefreshReport {
                summary: "no watches due".into(),
                touched: 0,
                checkpoint: Some(format!("watch_refresh:0@{now}")),
            });
        }
        let mut touched = 0u64;
        let mut failures = 0u64;
        for watch in due {
            let next_due_at = now + watch.schedule_seconds as i64;
            match self.refresh_one(&watch, next_due_at) {
                Ok(true) => touched += 1,
                Ok(false) => failures += 1,
                Err(_error) => {
                    // A read/parse failure is a per-watch stale mark, not a
                    // pass failure (ADR-084).
                    self.mark_stale(&watch, next_due_at)?;
                    failures += 1;
                }
            }
        }
        Ok(WatchRefreshReport {
            summary: format!("refreshed {touched} due watch(es), {failures} failed"),
            touched,
            checkpoint: Some(format!("watch_refresh:{touched}@{now}")),
        })
    }

    /// Re-read and re-parse one watch. Returns `Ok(true)` on a successful
    /// refresh, `Ok(false)` when the source is unavailable (a per-watch
    /// failure the caller marks stale), and `Err` for parse-level problems.
    fn refresh_one(&self, watch: &WatchRegistration, next_due_at: i64) -> Result<bool> {
        let source = DocumentSource {
            source_uri: watch.url.clone(),
            media_type: media_type_for_url(&watch.url),
            content_hash: "sha256:placeholder".to_string(),
            revision: "latest".to_string(),
            language_hint: None,
            artifact_ref: watch.source_ref.clone(),
        };
        let bytes = match self.sources.read(&source) {
            Ok(bytes) => bytes,
            // An unavailable source is the expected per-watch failure: the
            // remote is down or the artifact is gone. Stale, not an error.
            Err(DocumentError::SourceUnavailable { .. }) => {
                self.mark_stale(watch, next_due_at)?;
                return Ok(false);
            }
            Err(error) => return Err(error),
        };
        self.parser
            .parse(&source, &bytes, &ParseLimits::default())?;
        let revision = format!(
            "sha256:{}",
            Sha256::digest(&bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        );
        let mut state = self.lock();
        let entry = state
            .watches
            .get_mut(&watch.watch_id)
            .expect("watch exists for the pass");
        entry.last_revision = Some(revision.clone());
        entry.stale = false;
        entry.next_due_at = next_due_at;
        drop(state);
        if let Some(outbox) = self.outbox.lock().ok().and_then(|slot| slot.clone()) {
            let _ = outbox.enqueue(
                &watch.scope,
                OutboxEvent {
                    event_id: format!("watch:{}:{}", watch.watch_id, revision),
                    event_type: "document.watch.refreshed".into(),
                    event_version: 1,
                    aggregate_ref: watch.watch_id.clone(),
                    aggregate_revision: 1,
                    payload: serde_json::json!({
                        "watch_id": watch.watch_id,
                        "url": watch.url,
                        "source_ref": watch.source_ref,
                        "revision": revision,
                    }),
                    idempotency_key: None,
                },
            );
        }
        Ok(true)
    }

    /// Mark one watch stale and publish `document.watch.stale`.
    fn mark_stale(&self, watch: &WatchRegistration, next_due_at: i64) -> Result<()> {
        let mut state = self.lock();
        let entry = state
            .watches
            .get_mut(&watch.watch_id)
            .expect("watch exists for the pass");
        entry.stale = true;
        entry.next_due_at = next_due_at;
        drop(state);
        if let Some(outbox) = self.outbox.lock().ok().and_then(|slot| slot.clone()) {
            let _ = outbox.enqueue(
                &watch.scope,
                OutboxEvent {
                    event_id: format!("watch-stale:{}:{}", watch.watch_id, next_due_at),
                    event_type: "document.watch.stale".into(),
                    event_version: 1,
                    aggregate_ref: watch.watch_id.clone(),
                    aggregate_revision: 1,
                    payload: serde_json::json!({
                        "watch_id": watch.watch_id,
                        "url": watch.url,
                        "source_ref": watch.source_ref,
                    }),
                    idempotency_key: None,
                },
            );
        }
        Ok(())
    }

    // -- DAPI-01 -------------------------------------------------------------
}
#[cfg(test)]
mod clock_seam_tests {
    use super::*;
    use std::sync::atomic::{AtomicI64, Ordering};
    use ukma_contracts::Consistency;

    /// A service whose wall clock is a test fact, with a seeded source so a
    /// refresh can actually re-ingest.
    fn service(clock_value: i64) -> DocumentService {
        let store = Arc::new({
            let mut store = InMemoryDocuments::new();
            store.put_text("src-a", "# Hello\n\n- fact\n");
            store
        });
        let counter = Arc::new(AtomicI64::new(clock_value));
        DocumentService::new(Arc::new(crate::parsers::DocumentParsers::new()), store)
            .with_clock(move || counter.load(Ordering::SeqCst))
    }

    fn ctx() -> RequestContext {
        RequestContext {
            request_id: "req-clock".into(),
            trace_id: "trace-clock".into(),
            scope: ScopeRef {
                tenant_id: "tenant-a".into(),
                project_id: "proj-a".into(),
                repo_id: None,
                workspace_id: None,
                agent_id: None,
                session_id: None,
            },
            principal_id: "principal".into(),
            scopes: vec!["document:read".into(), "document:index".into()],
            deadline_at: None,
            consistency: Consistency::ReadYourWrites,
            required_generation: None,
            snapshot_id: None,
            idempotency_key: None,
            expected_etag: None,
            delegation_token: None,
        }
    }

    #[test]
    fn a_watch_is_due_when_the_injected_clock_reaches_its_schedule() {
        let service = service(0);
        let ctx = ctx();
        let registered = service
            .register_watch(&ctx, "https://example.com/sync", "src-a", 600)
            .expect("watch registration succeeds");
        assert_eq!(
            registered.schedule_seconds, 600,
            "the watch registered with the offered schedule"
        );
        let report = service
            .refresh_due_watches(1000)
            .expect("refresh pass runs");
        assert_eq!(report.touched, 1, "the watch due at 600 is touched at 1000");
        let after = service.list_watches(&ctx).expect("list watches");
        assert!(
            after[0].last_revision.is_some(),
            "the revision was recorded"
        );
        assert!(!after[0].stale, "the refresh succeeded");
        // The advanced schedule is a fact of the refresh clock: the watch is
        // now due at 1600, so a second pass at 1500 touches nothing.
        let second = service.refresh_due_watches(1500).expect("second pass runs");
        assert_eq!(second.touched, 0, "not yet due again at 1500");
    }

    #[test]
    fn a_not_yet_due_watch_is_untouched_by_the_refresh_pass() {
        let service = service(5_000);
        let ctx = ctx();
        service
            .register_watch(&ctx, "https://example.com/sync", "src-a", 600)
            .expect("watch registration succeeds");
        let report = service
            .refresh_due_watches(1000)
            .expect("refresh pass runs");
        assert_eq!(report.touched, 0, "nothing is due at 1000");
        assert!(
            report.summary.contains("no watches due"),
            "the pass reports the empty set"
        );
        let after = service.list_watches(&ctx).expect("list watches");
        assert!(after[0].last_revision.is_none(), "no refresh ran");
        assert!(!after[0].stale, "the watch was not marked stale");
    }

    #[test]
    fn the_default_clock_is_the_process_wall_clock() {
        // No `with_clock` offered: registration must still succeed and be due
        // in the future on the real clock.
        let store = Arc::new({
            let mut store = InMemoryDocuments::new();
            store.put_text("src-a", "# Hello\n");
            store
        });
        let service = DocumentService::new(Arc::new(crate::parsers::DocumentParsers::new()), store);
        let ctx = ctx();
        service
            .register_watch(&ctx, "https://example.com/sync", "src-a", 600)
            .expect("watch registration succeeds");
        let report = service
            .refresh_due_watches(1000)
            .expect("refresh pass runs");
        assert_eq!(
            report.touched, 0,
            "a real-clock watch (due ~now+600) is never due at 1000"
        );
    }
}

#[cfg(test)]
mod outbox_seam_tests {
    use super::*;
    use storage_ports::testing::InMemoryOutbox;
    use storage_ports::OutboxPort;
    use ukma_contracts::Consistency;

    fn service() -> DocumentService {
        let store = Arc::new({
            let mut store = InMemoryDocuments::new();
            store.put_text("src-a", "# Hello\n\n- fact\n");
            store
        });
        // A fixed clock (t=0) so a refresh at 1000 is deterministically due.
        DocumentService::new(Arc::new(crate::parsers::DocumentParsers::new()), store)
            .with_clock(|| 0)
    }

    fn ctx() -> RequestContext {
        RequestContext {
            request_id: "req-outbox".into(),
            trace_id: "trace-outbox".into(),
            scope: ScopeRef {
                tenant_id: "tenant-a".into(),
                project_id: "proj-a".into(),
                repo_id: None,
                workspace_id: None,
                agent_id: None,
                session_id: None,
            },
            principal_id: "principal".into(),
            scopes: vec!["document:read".into(), "document:index".into()],
            deadline_at: None,
            consistency: Consistency::ReadYourWrites,
            required_generation: None,
            snapshot_id: None,
            idempotency_key: None,
            expected_etag: None,
            delegation_token: None,
        }
    }

    /// Positive: the post-construction attach (the production seam) takes, and
    /// a later refresh publishes `document.watch.refreshed` through it.
    #[test]
    fn positive_post_construction_attach_publishes_watch_events() {
        let service = service();
        let outbox = Arc::new(InMemoryOutbox::new());
        let sink: Arc<dyn OutboxPort> = outbox.clone();
        assert!(service.attach_outbox(sink), "the first attach takes");
        let ctx = ctx();
        service
            .register_watch(&ctx, "https://example.com/sync", "src-a", 600)
            .expect("watch registration succeeds");
        let report = service
            .refresh_due_watches(1000)
            .expect("refresh pass runs");
        assert_eq!(report.touched, 1);
        // The event lands under the watch's scope for any consumer.
        let pending = outbox
            .pending(&ctx.scope, "domain-events", 10)
            .expect("pending reads");
        assert!(
            pending
                .iter()
                .any(|event| event.event_type == "document.watch.refreshed"),
            "the refreshed event was published through the attached sink"
        );
    }

    /// Negative: a second attach is refused — two sinks would split the event
    /// truth. The builder sink counts as attached too.
    #[test]
    fn negative_a_second_attach_is_refused() {
        let svc = service();
        let first: Arc<dyn OutboxPort> = Arc::new(InMemoryOutbox::new());
        let second: Arc<dyn OutboxPort> = Arc::new(InMemoryOutbox::new());
        assert!(svc.attach_outbox(Arc::clone(&first)));
        assert!(
            !svc.attach_outbox(second),
            "a second sink must be refused, not silently kept"
        );
        // The builder path is the same single-sink rule.
        let wired = service().with_outbox(first);
        assert!(
            !wired.attach_outbox(Arc::new(InMemoryOutbox::new())),
            "a builder sink blocks a later attach"
        );
    }

    /// Posture: without any sink the refresh still runs — it just publishes
    /// nowhere (the honest in-memory development profile).
    #[test]
    fn without_a_sink_the_refresh_still_runs() {
        let service = service();
        let ctx = ctx();
        service
            .register_watch(&ctx, "https://example.com/sync", "src-a", 600)
            .expect("watch registration succeeds");
        let report = service
            .refresh_due_watches(1000)
            .expect("refresh pass runs");
        assert_eq!(report.touched, 1, "the refresh is not gated on a sink");
    }
}
