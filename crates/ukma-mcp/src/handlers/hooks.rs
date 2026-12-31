//! Agent-log ingestion binding (`register_hooks`).
//!
//! The `hooks` domain exposes `hooks.ingest_source` (HOOK-01): ingest an
//! agent host's log through one of the eight host adapters
//! (`claude_code` / `codex` / `cursor` / `hermes` / `mimo` / `openclaw` /
//! `opencode` / `workbuddy`), resuming from one of two cursor bases
//! (a `JsonlLogSource` byte-offset cursor, or a read-only `SqliteLogSource`
//! `(time, id)` cursor). The read is gated by the gateway authorization
//! chain (the `hook:write` scope) and never bypasses it.
//!
//! The eight-host adapter set, the two cursor semantics, the chunk /
//! read-limit constants, the five-lifecycle-point mapping, and the
//! authorization-chain refusal are the pure policy in
//! `ukma_hooks::gateway_ingest`. This binding is that policy driving a
//! live read — not a second copy of it.
//!
//! The development profile holds the host log sources in-process; the state
//! does not survive a restart — stated plainly, not hidden.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use crate::context::OpContext;
use crate::error::GatewayError;
use crate::gateway::{decode, encode, Gateway, GatewayOutcome};
use memory_domain::domain::{
    CursorBase as WireCursorBase, HookIngestSource, HookIngestSourceResult, IngestHost,
};
use serde_json::Value;
use ukma_hooks::gateway_ingest::{
    jsonl_resume_offset, map_event_to_lifecycle, CursorBase, DEFAULT_READ_LIMIT, INGEST_HOSTS,
};

/// The read payload: `(read count, next cursor, mapped lifecycle points)`.
pub type ReadBatch = (u64, Option<String>, Vec<Option<&'static str>>);

/// One event in a host log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogEvent {
    /// The event name (mapped onto a lifecycle point by the pure policy).
    pub name: String,
    /// The `(time, id)` cursor fields (for the `SqliteLogSource` base).
    pub time: i64,
    pub id: i64,
    /// The byte length (for the `JsonlLogSource` byte-offset base).
    pub byte_len: u64,
}

/// One host log source (in-process; development profile).
#[derive(Debug, Clone)]
pub struct LogSource {
    /// The host adapter that reads this source (one of the eight).
    pub host: &'static str,
    /// The cursor base this source resumes from.
    pub cursor_base: CursorBase,
    /// The events, in log order.
    pub events: Vec<LogEvent>,
}

/// The in-process host log source store (development profile: the state does
/// not survive a restart — stated plainly, not hidden).
#[derive(Debug, Default)]
pub struct IngestSourceStore {
    inner: Mutex<Inner>,
}

#[derive(Debug, Default)]
struct Inner {
    /// The sources, keyed by reference.
    sources: BTreeMap<String, LogSource>,
    /// Per-source ingest version (bumped by every successful ingest): the
    /// optimistic-concurrency token of `hooks.ingest_source`.
    versions: BTreeMap<String, u64>,
    /// Idempotent replay: key -> (request identity, stored result).
    idempotency: HashMap<String, (String, Value)>,
}

impl IngestSourceStore {
    /// Seed a host log source (development profile: the caller supplies the
    /// host's log; in production the eight host adapters supply it).
    pub fn seed(
        &self,
        source_ref: &str,
        host: &'static str,
        cursor_base: CursorBase,
        events: Vec<LogEvent>,
    ) {
        let mut inner = ukma_types::lock::lock_recover(&self.inner);
        inner.sources.insert(
            source_ref.to_string(),
            LogSource {
                host,
                cursor_base,
                events,
            },
        );
    }

    /// The etag of one source: its ingest version, so a caller holding the
    /// previous etag is refused with `ETAG_MISMATCH` when the source moved on.
    /// Returned to the caller as `observed_revision` on every successful
    /// ingest, so the next call can send it as `expected_etag`.
    pub fn etag(&self, source_ref: &str) -> String {
        let inner = ukma_types::lock::lock_recover(&self.inner);
        let version = inner.versions.get(source_ref).copied().unwrap_or(0);
        format!("ingest:{source_ref}:{version}")
    }

    /// Record one successful ingest (bumps the source's version).
    pub fn record_ingest(&self, source_ref: &str) {
        let mut inner = ukma_types::lock::lock_recover(&self.inner);
        *inner.versions.entry(source_ref.to_string()).or_insert(0) += 1;
    }

    /// Idempotency gate: `Ok(Some(result))` replays the stored result for a
    /// re-used key with the same request identity; `Err(IDEMPOTENCY_CONFLICT)`
    /// is the same key with a different request.
    pub fn idempotency_check(
        &self,
        key: &str,
        request_identity: &str,
    ) -> Result<Option<Value>, GatewayError> {
        if key.is_empty() {
            return Ok(None);
        }
        let inner = ukma_types::lock::lock_recover(&self.inner);
        match inner.idempotency.get(key) {
            Some((stored_identity, stored_result)) => {
                if stored_identity == request_identity {
                    Ok(Some(stored_result.clone()))
                } else {
                    Err(GatewayError::new(
                        "IDEMPOTENCY_CONFLICT",
                        "the idempotency key was already used with a different request",
                        false,
                    ))
                }
            }
            None => Ok(None),
        }
    }

    /// Record a first-time idempotency key's result.
    pub fn idempotency_store(&self, key: &str, request_identity: &str, result: Value) {
        if key.is_empty() {
            return;
        }
        let mut inner = ukma_types::lock::lock_recover(&self.inner);
        inner
            .idempotency
            .insert(key.to_string(), (request_identity.to_string(), result));
    }

    /// Read one batch from the source, resuming from the cursor. The cursor
    /// semantics are the pure policy's: the `JsonlLogSource` byte-offset
    /// cursor resumes at the last-seen offset (no re-ingest of already-seen
    /// bytes); the `SqliteLogSource` `(time, id)` cursor is read-only and
    /// resumes strictly after the last-seen pair. Each read event is mapped
    /// onto the five lifecycle points by the pure policy; an unknown event is
    /// reported (as `None`), never silently dropped. Returns
    /// `(read_count, new_cursor, mapped_points)`.
    pub fn read_batch(
        &self,
        source_ref: &str,
        cursor_base: CursorBase,
        cursor: Option<&str>,
        read_limit: Option<u64>,
    ) -> Result<ReadBatch, GatewayError> {
        let inner = ukma_types::lock::lock_recover(&self.inner);
        let source = inner.sources.get(source_ref).ok_or_else(|| {
            GatewayError::new(
                "SOURCE_UNAVAILABLE",
                format!("the log source {source_ref} is not readable"),
                false,
            )
        })?;
        if source.cursor_base != cursor_base {
            return Err(GatewayError::new(
                "CURSOR_EXPIRED",
                format!("the cursor base does not match the {source_ref} source"),
                false,
            ));
        }
        let limit = read_limit.unwrap_or(DEFAULT_READ_LIMIT as u64);
        let mut read_count = 0u64;
        let mut new_cursor = cursor.map(str::to_string);
        let mut mapped: Vec<Option<&'static str>> = Vec::new();

        match cursor_base {
            CursorBase::JsonlLogSource => {
                // Byte-offset resume: a resumed read starts at the last-seen
                // offset and never re-ingests already-seen bytes.
                let resume = jsonl_resume_offset(cursor.map(parse_u64).unwrap_or(0));
                let mut offset = 0u64;
                let mut last_end = None;
                for event in &source.events {
                    let start = offset;
                    offset += event.byte_len;
                    if start >= resume && read_count < limit {
                        mapped.push(map_event_to_lifecycle(&event.name));
                        read_count += 1;
                        last_end = Some(offset);
                    }
                }
                if read_count > 0 {
                    new_cursor = last_end.map(|end| end.to_string());
                }
            }
            CursorBase::SqliteLogSource => {
                // The `(time, id)` cursor is read-only: a resumed read takes
                // the events strictly after the last-seen pair, and never
                // writes back to the source.
                let cursor_pair: Option<(i64, i64)> = cursor.map(parse_time_id);
                let mut last: Option<(i64, i64)> = None;
                for event in &source.events {
                    if read_count >= limit {
                        break;
                    }
                    if let Some((cursor_time, cursor_id)) = cursor_pair {
                        if (event.time, event.id) <= (cursor_time, cursor_id) {
                            continue;
                        }
                    }
                    mapped.push(map_event_to_lifecycle(&event.name));
                    read_count += 1;
                    last = Some((event.time, event.id));
                }
                if read_count > 0 {
                    if let Some((time, id)) = last {
                        new_cursor = Some(format!("{time},{id}"));
                    }
                }
            }
        }

        Ok((read_count, new_cursor, mapped))
    }
}

/// The wire host enum's token (aligned with the pure policy's `INGEST_HOSTS`).
fn ingest_host_token(host: &IngestHost) -> &'static str {
    match host {
        IngestHost::ClaudeCode => "claude_code",
        IngestHost::Codex => "codex",
        IngestHost::Cursor => "cursor",
        IngestHost::Hermes => "hermes",
        IngestHost::Mimo => "mimo",
        IngestHost::Openclaw => "openclaw",
        IngestHost::Opencode => "opencode",
        IngestHost::Workbuddy => "workbuddy",
    }
}

/// The wire cursor base's policy counterpart.
fn policy_cursor_base(base: &WireCursorBase) -> CursorBase {
    match base {
        WireCursorBase::JsonlByteOffset => CursorBase::JsonlLogSource,
        WireCursorBase::SqliteTimeId => CursorBase::SqliteLogSource,
    }
}

fn parse_u64(text: &str) -> u64 {
    text.trim().parse::<u64>().unwrap_or(0)
}

fn parse_time_id(text: &str) -> (i64, i64) {
    let (time, id) = text
        .trim()
        .split_once(',')
        .map(|(a, b)| (a.trim(), b.trim()))
        .unwrap_or((text.trim(), "0"));
    (
        time.parse::<i64>().unwrap_or(0),
        id.parse::<i64>().unwrap_or(0),
    )
}

/// Register the `hooks` domain surface (`hooks.ingest_source`, HOOK-01).
pub(crate) fn register_hooks(
    gateway: &mut Gateway,
    store: &Arc<IngestSourceStore>,
) -> Result<(), String> {
    let ingest = Arc::clone(store);
    gateway.register(
        "hooks.ingest_source",
        Arc::new(move |ctx: &OpContext, input: &Value| {
            // The gateway authorization chain: the `hook:write` scope
            // (the `authorized_scope` precondition; a missing scope is
            // refused, never bypassed).
            ctx.require(&["hook:write"])?;
            let request: HookIngestSource = decode(input)?;
            // Precondition: the host is one of the eight adapters (the pure
            // policy's `INGEST_HOSTS` set is the authoritative list).
            let host_token = ingest_host_token(&request.host);
            if !INGEST_HOSTS.contains(&host_token) {
                return Err(GatewayError::new(
                    "INVALID_ARGUMENT",
                    "the host is not one of the eight ingestion adapters",
                    false,
                ));
            }
            let request_identity = serde_json::to_string(&request).unwrap_or_default();
            let key = ctx.scoped_idempotency_key();
            // `concurrency: expected_etag` (upsert_versioned): the caller's
            // etag must name the source's current version. A stale etag is
            // ETAG_MISMATCH — the source was ingested by someone else since.
            if let Some(expected) = &ctx.expected_etag {
                let current = ingest.etag(&request.source_ref);
                if expected != &current {
                    return Err(GatewayError::new(
                        "ETAG_MISMATCH",
                        format!(
                            "expected etag `{expected}` does not match the source's current etag `{current}`"
                        ),
                        false,
                    ));
                }
            }
            if let Some(replay) = ingest.idempotency_check(&key, &request_identity)? {
                return Ok(GatewayOutcome::data(replay));
            }
            // Precondition: `source_readable` (the store refuses a source it
            // cannot read with `SOURCE_UNAVAILABLE`).
            let (read_count, new_cursor, _mapped) = ingest.read_batch(
                &request.source_ref,
                policy_cursor_base(&request.cursor_base),
                request.cursor.as_deref(),
                request.read_limit,
            )?;
            let result = HookIngestSourceResult {
                source_ref: request.source_ref.clone(),
                ingested: read_count > 0,
                read_count,
                new_cursor,
            };
            let data = encode(&result)?;
            ingest.idempotency_store(&key, &request_identity, data.clone());
            if result.ingested {
                ingest.record_ingest(&request.source_ref);
            }
            // The new etag travels back as `observed_revision`, so the next
            // call can present it as `expected_etag`.
            Ok(GatewayOutcome {
                observed_revision: Some(ingest.etag(&request.source_ref)),
                ..GatewayOutcome::data(data)
            })
        }),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::OpContext;
    use crate::gateway::Gateway;
    use ukma_contracts::{Consistency, RequestContext, ScopeRef};

    fn ctx(scopes: Vec<String>) -> RequestContext {
        RequestContext {
            request_id: "req-h01".into(),
            trace_id: "trace-h01".into(),
            scope: ScopeRef {
                tenant_id: "tenant-a".into(),
                project_id: "project-b".into(),
                repo_id: None,
                workspace_id: None,
                agent_id: None,
                session_id: None,
            },
            principal_id: "principal".into(),
            scopes,
            deadline_at: None,
            consistency: Consistency::Eventual,
            required_generation: None,
            snapshot_id: None,
            idempotency_key: None,
            expected_etag: None,
            delegation_token: None,
        }
    }

    /// Seed the store and return a gateway wired to it.
    fn wired(store: &Arc<IngestSourceStore>) -> Gateway {
        let mut gateway = Gateway::new();
        register_hooks(&mut gateway, store).expect("the hooks surface registers");
        gateway
    }

    fn ingest_request(
        host: IngestHost,
        source_ref: &str,
        cursor_base: WireCursorBase,
        cursor: Option<&str>,
    ) -> Value {
        let request = HookIngestSource {
            host,
            source_ref: source_ref.to_string(),
            cursor_base,
            cursor: cursor.map(str::to_string),
            read_limit: None,
        };
        serde_json::to_value(&request).unwrap()
    }

    fn call(
        store: &IngestSourceStore,
        gateway: &Gateway,
        granted: Vec<String>,
        idempotency_key: &str,
        input: &Value,
    ) -> Result<GatewayOutcome, GatewayError> {
        let mut request = ctx(granted);
        request.idempotency_key = Some(idempotency_key.into());
        // The etag the caller holds: the source's current version.
        request.expected_etag = Some(
            store.etag(
                input
                    .get("source_ref")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
            ),
        );
        let op_ctx = OpContext::from_request(&request, request.scopes.clone());
        gateway.call("hooks.ingest_source", &op_ctx, input)
    }

    fn ev(name: &str, time: i64, id: i64, byte_len: u64) -> LogEvent {
        LogEvent {
            name: name.to_string(),
            time,
            id,
            byte_len,
        }
    }

    /// A source seeded with the eight adapters round-trips the host token
    /// (the eight-host adapter golden).
    #[test]
    fn the_eight_hosts_are_accepted_by_the_ingestion() {
        let store = Arc::new(IngestSourceStore::default());
        for (index, host) in INGEST_HOSTS.iter().enumerate() {
            store.seed(
                &format!("src-{index}"),
                host,
                CursorBase::JsonlLogSource,
                vec![ev("prompt", 0, index as i64, 10)],
            );
        }
        let gateway = wired(&store);
        for (index, host) in INGEST_HOSTS.iter().enumerate() {
            let wire_host = match *host {
                "claude_code" => IngestHost::ClaudeCode,
                "codex" => IngestHost::Codex,
                "cursor" => IngestHost::Cursor,
                "hermes" => IngestHost::Hermes,
                "mimo" => IngestHost::Mimo,
                "openclaw" => IngestHost::Openclaw,
                "opencode" => IngestHost::Opencode,
                "workbuddy" => IngestHost::Workbuddy,
                _ => unreachable!("a non-eight host"),
            };
            let input = ingest_request(
                wire_host,
                &format!("src-{index}"),
                WireCursorBase::JsonlByteOffset,
                None,
            );
            let outcome = call(
                &store,
                &gateway,
                vec!["hook:write".into()],
                &format!("idem-{index}"),
                &input,
            )
            .unwrap_or_else(|error| panic!("host {host}: {error}"));
            let data = &outcome.data;
            assert_eq!(data["read_count"], 1, "host {host} reads its one event");
            assert!(data["ingested"].as_bool().unwrap(), "host {host} ingested");
        }
    }

    /// The `JsonlLogSource` byte-offset cursor resumes without re-ingesting
    /// already-seen bytes (the 恢復不重複 golden).
    #[test]
    fn the_jsonl_byte_offset_cursor_resumes_without_re_ingest() {
        let store = Arc::new(IngestSourceStore::default());
        // Three events: [0,10), [10,25), [25,30).
        store.seed(
            "jsonl-src",
            "cursor",
            CursorBase::JsonlLogSource,
            vec![
                ev("session_start", 0, 0, 10),
                ev("prompt", 1, 1, 15),
                ev("turn_end", 2, 2, 5),
            ],
        );
        let gateway = wired(&store);
        // First read (no cursor) takes all three; new_cursor = 30.
        let first = call(
            &store,
            &gateway,
            vec!["hook:write".into()],
            "idem-first",
            &ingest_request(
                IngestHost::Cursor,
                "jsonl-src",
                WireCursorBase::JsonlByteOffset,
                None,
            ),
        )
        .expect("the first read succeeds");
        assert_eq!(first.data["read_count"], 3);
        assert_eq!(first.data["new_cursor"], "30");
        // A resume at offset 30 reads nothing (no re-ingest).
        let resumed = call(
            &store,
            &gateway,
            vec!["hook:write".into()],
            "idem-resumed",
            &ingest_request(
                IngestHost::Cursor,
                "jsonl-src",
                WireCursorBase::JsonlByteOffset,
                Some("30"),
            ),
        )
        .expect("the resumed read succeeds");
        assert_eq!(resumed.data["read_count"], 0);
        assert!(!resumed.data["ingested"].as_bool().unwrap());
        // A resume at offset 10 reads the events after the first (the second
        // and third), not the first again.
        let mid = call(
            &store,
            &gateway,
            vec!["hook:write".into()],
            "idem-mid",
            &ingest_request(
                IngestHost::Cursor,
                "jsonl-src",
                WireCursorBase::JsonlByteOffset,
                Some("10"),
            ),
        )
        .expect("the mid read succeeds");
        assert_eq!(mid.data["read_count"], 2);
        assert_eq!(mid.data["new_cursor"], "30");
    }

    /// The `SqliteLogSource` `(time, id)` cursor is read-only and resumes
    /// strictly after the last-seen pair.
    #[test]
    fn the_sqlite_time_id_cursor_is_read_only_and_resumes() {
        let store = Arc::new(IngestSourceStore::default());
        store.seed(
            "sqlite-src",
            "claude_code",
            CursorBase::SqliteLogSource,
            vec![
                ev("session_start", 100, 1, 1),
                ev("prompt", 100, 2, 1),
                ev("turn_end", 101, 1, 1),
            ],
        );
        let gateway = wired(&store);
        // First read takes all three; new_cursor = "101,1".
        let first = call(
            &store,
            &gateway,
            vec!["hook:write".into()],
            "idem-sqlite-first",
            &ingest_request(
                IngestHost::ClaudeCode,
                "sqlite-src",
                WireCursorBase::SqliteTimeId,
                None,
            ),
        )
        .expect("the first read succeeds");
        assert_eq!(first.data["read_count"], 3);
        assert_eq!(first.data["new_cursor"], "101,1");
        // A resume at (100,2) reads only the event strictly after it.
        let resumed = call(
            &store,
            &gateway,
            vec!["hook:write".into()],
            "idem-sqlite-resumed",
            &ingest_request(
                IngestHost::ClaudeCode,
                "sqlite-src",
                WireCursorBase::SqliteTimeId,
                Some("100,2"),
            ),
        )
        .expect("the resumed read succeeds");
        assert_eq!(resumed.data["read_count"], 1);
        assert_eq!(resumed.data["new_cursor"], "101,1");
        // Read-only: the source is unchanged (a re-read from the start still
        // sees all three).
        let again = call(
            &store,
            &gateway,
            vec!["hook:write".into()],
            "idem-sqlite-again",
            &ingest_request(
                IngestHost::ClaudeCode,
                "sqlite-src",
                WireCursorBase::SqliteTimeId,
                None,
            ),
        )
        .expect("the read-only re-read succeeds");
        assert_eq!(again.data["read_count"], 3);
    }

    /// A source the store cannot read is refused with `SOURCE_UNAVAILABLE`
    /// (the `source_readable` precondition).
    #[test]
    fn an_unavailable_source_is_refused() {
        let store = Arc::new(IngestSourceStore::default());
        let gateway = wired(&store);
        let error = call(
            &store,
            &gateway,
            vec!["hook:write".into()],
            "idem-unavail",
            &ingest_request(
                IngestHost::Codex,
                "no-such-source",
                WireCursorBase::JsonlByteOffset,
                None,
            ),
        )
        .expect_err("an unknown source is refused");
        assert_eq!(error.code, "SOURCE_UNAVAILABLE");
    }

    /// A cursor base that does not match the source is refused with
    /// `CURSOR_EXPIRED`.
    #[test]
    fn a_mismatched_cursor_base_is_refused() {
        let store = Arc::new(IngestSourceStore::default());
        store.seed(
            "sqlite-src",
            "codex",
            CursorBase::SqliteLogSource,
            vec![ev("prompt", 1, 1, 1)],
        );
        let gateway = wired(&store);
        let error = call(
            &store,
            &gateway,
            vec!["hook:write".into()],
            "idem-mismatch",
            &ingest_request(
                IngestHost::Codex,
                "sqlite-src",
                WireCursorBase::JsonlByteOffset,
                None,
            ),
        )
        .expect_err("a mismatched cursor base is refused");
        assert_eq!(error.code, "CURSOR_EXPIRED");
    }

    /// An ingestion that does not hold the `hook:write` scope is refused by
    /// the gateway authorization chain (it never bypasses it).
    #[test]
    fn an_unauthorized_ingestion_is_refused_by_the_authorization_chain() {
        let store = Arc::new(IngestSourceStore::default());
        store.seed(
            "jsonl-src",
            "cursor",
            CursorBase::JsonlLogSource,
            vec![ev("prompt", 0, 0, 10)],
        );
        let gateway = wired(&store);
        let error = call(
            &store,
            &gateway,
            vec![], // no granted scope: the authorization chain refuses
            "idem-unauth",
            &ingest_request(
                IngestHost::Cursor,
                "jsonl-src",
                WireCursorBase::JsonlByteOffset,
                None,
            ),
        )
        .expect_err("an unscoped ingestion is refused");
        assert_eq!(error.code, "FORBIDDEN");
    }

    /// Ingested events are mapped onto the five lifecycle points by the pure
    /// policy; an unknown event is reported (as `None`), never silently
    /// dropped.
    #[test]
    fn ingested_events_map_to_the_lifecycle_points_and_unknowns_are_reported() {
        let store = Arc::new(IngestSourceStore::default());
        store.seed(
            "jsonl-src",
            "cursor",
            CursorBase::JsonlLogSource,
            vec![
                ev("session_start", 0, 0, 5),
                ev("prompt", 1, 1, 5),
                ev("turn_end", 2, 2, 5),
                ev("unknown_event", 3, 3, 5),
            ],
        );
        // The direct store read exposes the mapped points (the unknown event
        // is present as `None`, not dropped).
        let (read_count, _cursor, mapped) = store
            .read_batch("jsonl-src", CursorBase::JsonlLogSource, None, None)
            .expect("the read succeeds");
        assert_eq!(read_count, 4);
        assert_eq!(
            mapped.len(),
            4,
            "every event is present, including the unknown"
        );
        assert_eq!(mapped[0], Some("session_start"));
        assert_eq!(mapped[1], Some("prompt"));
        assert_eq!(mapped[2], Some("turn_end"));
        assert_eq!(
            mapped[3], None,
            "the unknown event is reported, not dropped"
        );
    }

    /// `concurrency: expected_etag`: a stale etag is refused with
    /// `ETAG_MISMATCH`, and every successful ingest reports the new etag as
    /// `observed_revision` so the next call can present it.
    #[test]
    fn a_stale_etag_is_refused_and_the_new_one_is_reported() {
        let store = Arc::new(IngestSourceStore::default());
        store.seed(
            "src-etag",
            "claude_code",
            CursorBase::JsonlLogSource,
            vec![ev("prompt", 0, 1, 10)],
        );
        let gateway = wired(&store);
        let input = ingest_request(
            IngestHost::ClaudeCode,
            "src-etag",
            WireCursorBase::JsonlByteOffset,
            None,
        );

        // A caller holding an etag the source no longer has is refused.
        let mut stale = ctx(vec!["hook:write".into()]);
        stale.idempotency_key = Some("idem-etag-stale".into());
        stale.expected_etag = Some("ingest:src-etag:99".into());
        let stale_ctx = OpContext::from_request(&stale, stale.scopes.clone());
        let error = gateway
            .call("hooks.ingest_source", &stale_ctx, &input)
            .expect_err("a stale etag must be refused");
        assert_eq!(error.code, "ETAG_MISMATCH", "{}", error.safe_message);

        // The first ingest with the current etag succeeds and reports the new
        // etag as `observed_revision`.
        let first = call(
            &store,
            &gateway,
            vec!["hook:write".into()],
            "idem-etag-first",
            &input,
        )
        .expect("the first ingest succeeds");
        let observed = first
            .observed_revision
            .clone()
            .expect("the new etag is reported");
        assert_eq!(observed, store.etag("src-etag"));
        assert_ne!(
            observed, "ingest:src-etag:0",
            "the ingest bumped the version"
        );

        // The old etag (version 0) is now stale.
        let mut old = ctx(vec!["hook:write".into()]);
        old.idempotency_key = Some("idem-etag-old".into());
        old.expected_etag = Some("ingest:src-etag:0".into());
        let old_ctx = OpContext::from_request(&old, old.scopes.clone());
        let error = gateway
            .call("hooks.ingest_source", &old_ctx, &input)
            .expect_err("the previous etag is stale after an ingest");
        assert_eq!(error.code, "ETAG_MISMATCH");
    }
}
