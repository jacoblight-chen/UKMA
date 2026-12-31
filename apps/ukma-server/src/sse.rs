//! W-5.7 — the live SSE streaming relay.
//!
//! The pure policy lives in `ukma_hooks::gateway_ingest` (the `SseEvent`
//! frame, the `sse_resume_from` resumption, the reconnect-on-interruption
//! contract, and the versioned client SDK). This module is the **wiring**:
//! a relay that actually buffers events with a monotonically increasing id,
//! renders well-formed SSE frames on the wire, and — when a client drops and
//! re-attaches with its last event id — replays the events after that id.
//!
//! Honest boundary: the relay is fully deterministic (frame shape +
//! resumption), so it is green without a model backend. The upstream that
//! *produces* the streamed events is the turn pipeline (W-5.3..5.6) / the
//! LLM runtime; the relay only relays whatever it is given.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use ukma_hooks::gateway_ingest::{
    sse_resume_from, CLIENT_SDK_STREAMING_VERSION, SSE_RECONNECTS_ON_INTERRUPTION,
};

/// One buffered event: the rendered frame plus its id (for resumption).
#[derive(Debug, Clone)]
struct Buffered {
    id: String,
    frame: String,
}

/// The SSE relay: buffers events with a monotonically increasing id and
/// renders well-formed SSE frames; a reconnecting client re-attaches with
/// the last event id and the relay replays the events after it.
#[derive(Debug, Default)]
pub struct SseRelay {
    next_id: AtomicU64,
    events: Mutex<Vec<Buffered>>,
}

impl SseRelay {
    /// A relay that has not yet emitted an event.
    pub fn new() -> Self {
        Self::default()
    }

    /// Append an event, assigning it the next monotonic id, and return the
    /// id (the value a client echoes back as `Last-Event-ID` on reconnect).
    pub fn append(&self, event: &str, data: &str) -> String {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst).to_string();
        let frame = render_frame(Some(&id), event, data);
        ukma_types::lock::lock_recover(&self.events).push(Buffered {
            id: id.clone(),
            frame,
        });
        id
    }

    /// Append an event and return the **rendered frame** (`id:` + `event:` +
    /// `data:`), so a transport writes byte-for-byte the frame it buffered.
    pub fn append_frame(&self, event: &str, data: &str) -> String {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst).to_string();
        let frame = render_frame(Some(&id), event, data);
        ukma_types::lock::lock_recover(&self.events).push(Buffered {
            id,
            frame: frame.clone(),
        });
        frame
    }

    /// The id of the most recent event, when the relay has emitted one.
    pub fn last_id(&self) -> Option<String> {
        ukma_types::lock::lock_recover(&self.events)
            .last()
            .map(|event| event.id.clone())
    }

    /// The number of events buffered so far.
    pub fn len(&self) -> usize {
        ukma_types::lock::lock_recover(&self.events).len()
    }

    /// Whether no event has been buffered yet.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The full replay (every buffered frame, in order).
    pub fn replay_all(&self) -> Vec<String> {
        ukma_types::lock::lock_recover(&self.events)
            .iter()
            .map(|e| e.frame.clone())
            .collect()
    }

    /// Resumption: after an interruption the client re-attaches with the
    /// last event id; the relay replays the events **after** that id (the
    /// pure policy `sse_resume_from` decides whether there is a last id).
    pub fn resume(&self, last_event_id: &str) -> Vec<String> {
        let Some(from) = sse_resume_from(last_event_id) else {
            // No last id: a fresh attach replays everything.
            return self.replay_all();
        };
        let events = ukma_types::lock::lock_recover(&self.events);
        events
            .iter()
            .filter(|e| after(&e.id, &from))
            .map(|e| e.frame.clone())
            .collect()
    }

    /// The reconnect-on-interruption contract token (the relay honours a
    /// re-attach; it does not require the client to catch up).
    pub fn contract(&self) -> &'static str {
        SSE_RECONNECTS_ON_INTERRUPTION
    }

    /// The versioned client SDK a streaming client re-attaches with.
    pub fn client_sdk_version(&self) -> &'static str {
        CLIENT_SDK_STREAMING_VERSION
    }
}

/// A well-formed SSE frame: `id:` (when present), `event:`, `data:`, and the
/// terminating blank line.
fn render_frame(id: Option<&str>, event: &str, data: &str) -> String {
    let mut out = String::new();
    if let Some(id) = id {
        out.push_str("id: ");
        out.push_str(id);
        out.push('\n');
    }
    out.push_str("event: ");
    out.push_str(event);
    out.push('\n');
    // `data` may be multi-line: each line is its own `data:` field.
    for (i, line) in data.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.push_str("data: ");
        out.push_str(line);
    }
    out.push('\n');
    out.push('\n');
    out
}

/// Whether event id `a` is strictly after id `b` (numeric, monotonic).
fn after(a: &str, b: &str) -> bool {
    let a: u64 = a.parse().unwrap_or(u64::MAX);
    let b: u64 = b.parse().unwrap_or(0);
    a > b
}

/// The last-event-id index: maps a client's `Last-Event-ID` to the replay
/// point (used by the HTTP surface to honour `Last-Event-ID`).
#[derive(Debug, Default)]
pub struct SseResumeIndex {
    inner: Mutex<BTreeMap<String, String>>,
}

impl SseResumeIndex {
    /// An index with no recorded last-seen ids.
    pub fn new() -> Self {
        Self::default()
    }

    /// Record that `principal` last saw `last_event_id` (idempotent per
    /// principal — the latest wins).
    pub fn record(&self, principal: &str, last_event_id: &str) {
        ukma_types::lock::lock_recover(&self.inner)
            .insert(principal.to_string(), last_event_id.to_string());
    }

    /// The last event id a principal reported (resumption point).
    pub fn last_seen(&self, principal: &str) -> Option<String> {
        ukma_types::lock::lock_recover(&self.inner)
            .get(principal)
            .cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_is_well_formed_with_id_event_data_and_blank_line() {
        let relay = SseRelay::new();
        let id = relay.append("message", "hello");
        assert_eq!(id, "0");
        let frame = relay.replay_all()[0].clone();
        // A well-formed SSE frame: `id:`, `event:`, `data:`, blank line.
        assert!(frame.starts_with("id: 0\n"));
        assert!(frame.contains("event: message\n"));
        assert!(frame.contains("data: hello\n"));
        assert!(frame.ends_with('\n'));
        // The terminating blank line separates frames.
        assert!(frame.ends_with("\n\n"));
    }

    #[test]
    fn the_id_is_monotonic_and_unique_per_append() {
        let relay = SseRelay::new();
        assert_eq!(relay.append("a", "1"), "0");
        assert_eq!(relay.append("b", "2"), "1");
        assert_eq!(relay.append("c", "3"), "2");
        assert_eq!(relay.len(), 3);
    }

    #[test]
    fn a_reconnecting_client_replays_only_the_events_after_the_last_id() {
        let relay = SseRelay::new();
        relay.append("message", "one");
        relay.append("message", "two");
        relay.append("message", "three");
        // The client last saw id "0" (the first event); it re-attaches and
        // the relay replays the events after it (ids 1 and 2).
        let resumed = relay.resume("0");
        assert_eq!(resumed.len(), 2);
        assert!(resumed[0].starts_with("id: 1\n"));
        assert!(resumed[1].starts_with("id: 2\n"));
    }

    #[test]
    fn a_fresh_attach_with_no_last_id_replays_everything() {
        let relay = SseRelay::new();
        relay.append("message", "one");
        relay.append("message", "two");
        // An empty `Last-Event-ID` is a fresh attach: replay all.
        let resumed = relay.resume("");
        assert_eq!(resumed.len(), 2);
    }

    #[test]
    fn resuming_at_the_last_id_replays_nothing_new() {
        let relay = SseRelay::new();
        relay.append("message", "one");
        relay.append("message", "two");
        // The client is already up to date (last saw id "1"): nothing new.
        assert!(relay.resume("1").is_empty());
    }

    #[test]
    fn the_relay_honours_the_reconnect_contract_and_versions_the_client() {
        let relay = SseRelay::new();
        assert_eq!(relay.contract(), "reconnects-on-interruption");
        assert_eq!(relay.client_sdk_version(), "1.0.0");
    }

    #[test]
    fn the_resume_index_remembers_the_last_seen_id_per_principal() {
        let index = SseResumeIndex::new();
        assert!(index.last_seen("principal").is_none());
        index.record("principal", "42");
        assert_eq!(index.last_seen("principal"), Some("42".to_string()));
        // The latest wins (idempotent per principal).
        index.record("principal", "43");
        assert_eq!(index.last_seen("principal"), Some("43".to_string()));
    }
}
