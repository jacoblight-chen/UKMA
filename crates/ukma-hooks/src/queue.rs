//! The offline queue (M9-S13 extension).
//!
//! When the gateway is down a hook degrades to `{ok:false, code:TRANSPORT}` —
//! the agent carries on, but the work (a `turn_end` capture, a `session_end`
//! commit) is not lost: it is queued to a JSONL file. When the gateway
//! recovers, a drain replays the queued events in the order they were recorded
//! and removes the ones that took. The queue is the difference between "the
//! hook dropped this turn" and "the hook will catch up", and it is what makes
//! a hook usable on a flaky or cold-starting gateway.
//!
//! Properties, each encoded in a type or a check:
//! - **bounded**: a queue that grows without limit is a disk that fills, so a
//!   hard cap drops the oldest record first;
//! - **one line one event**: a torn line (a kill mid-write) is skipped on
//!   replay rather than crashing the drain, because a queue that cannot be
//!   read is worse than a queue that lost one line;
//! - **order-preserving**: replay is oldest-first, so a session's turns land in
//!   the order they happened.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

use crate::protocol::HookEvent;

/// The environment variable that names the queue file. When unset, the queue
/// falls back to `~/.ukma/hook-queue.jsonl`.
pub const ENV_QUEUE_PATH: &str = "UKMA_HOOK_QUEUE";

/// The cap on how many records the queue holds. A hook that is offline for a
/// long time must not be able to fill a disk; the oldest records drop.
pub const MAX_QUEUED_EVENTS: usize = 10_000;

/// One record the queue holds: the event, why it was queued, and when.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct QueuedEvent {
    /// The event to replay.
    event: HookEvent,
    /// The registered error code that caused the queue (e.g. `TRANSPORT`).
    code: String,
    /// The human-readable reason, for the drain's report.
    reason: String,
    /// The monotonic sequence the record was pushed under, for stable order.
    seq: u64,
}

/// A file-backed, bounded, order-preserving queue of undelivered hook events.
pub struct OfflineQueue {
    /// The JSONL file the records live in.
    path: PathBuf,
    /// The next sequence number to assign (read from the file on open).
    next_seq: u64,
}

impl OfflineQueue {
    /// Root the queue at an explicit file path.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        Self {
            next_seq: Self::count_lines(&path) as u64,
            path,
        }
    }

    /// The queue at the location the environment names, or the default.
    pub fn from_env() -> Self {
        let path = std::env::var(ENV_QUEUE_PATH)
            .ok()
            .filter(|value| !value.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(default_path);
        Self::new(path)
    }

    /// The file path this queue writes to.
    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    /// How many events are currently queued.
    pub fn pending(&self) -> usize {
        Self::read_records(&self.path).len()
    }

    /// Enqueue one event the gateway refused. Bounded: a queue at the cap drops
    /// the oldest record before adding, so a long outage cannot fill a disk.
    pub fn push(&mut self, event: &HookEvent, code: &str, reason: &str) -> Result<(), String> {
        let mut records = Self::read_records(&self.path);
        let record = QueuedEvent {
            event: event.clone(),
            code: code.to_string(),
            reason: reason.to_string(),
            seq: self.next_seq,
        };
        self.next_seq += 1;
        records.push(record);
        while records.len() > MAX_QUEUED_EVENTS {
            records.remove(0);
        }
        Self::write_records(&self.path, &records)
    }

    /// Replay every queued event in order through `replay`, keeping the ones it
    /// rejected and removing the ones it took. Returns `(replayed, kept)`.
    ///
    /// `replay` returns `true` when the event was accepted (so it is removed)
    /// and `false` when it should stay queued (so it is kept). A torn line is
    /// dropped without calling `replay`, because it is not an event.
    pub fn drain<R: FnMut(&HookEvent) -> bool>(
        &mut self,
        mut replay: R,
    ) -> Result<(usize, usize), String> {
        let mut records = Self::read_records(&self.path);
        let mut replayed = 0usize;
        records.retain(|record| {
            if replay(&record.event) {
                replayed += 1;
                false
            } else {
                true
            }
        });
        Self::write_records(&self.path, &records)?;
        let kept = records.len();
        self.next_seq = records.iter().map(|record| record.seq).max().unwrap_or(0) + 1;
        Ok((replayed, kept))
    }

    /// Drop every queued event. The caller has decided the backlog is not worth
    /// replaying (a gateway that moved, a session the agent abandoned).
    pub fn clear(&self) -> Result<(), String> {
        let _ = fs::remove_file(&self.path);
        self.next_seq = 0;
        Ok(())
    }
}

/// The default queue location: `~/.ukma/hook-queue.jsonl`. A missing home is
/// not an error here; a queue that cannot resolve a path simply has no file,
/// and `push` creates the directory on first write.
fn default_path() -> PathBuf {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".ukma").join("hook-queue.jsonl")
}

impl OfflineQueue {
    fn count_lines(path: &PathBuf) -> usize {
        fs::read_to_string(path)
            .map(|text| text.lines().count())
            .unwrap_or(0)
    }

    fn read_records(path: &PathBuf) -> Vec<QueuedEvent> {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(_) => return Vec::new(),
        };
        text.lines()
            .filter(|line| !line.trim().is_empty())
            .filter_map(|line| serde_json::from_str::<QueuedEvent>(line).ok())
            .collect()
    }

    fn write_records(path: &PathBuf, records: &[QueuedEvent]) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
        }
        let mut text = String::with_capacity(records.len() * 128);
        for record in records {
            text.push_str(&serde_json::to_string(record).map_err(|error| {
                format!("cannot serialize a queued record: {error}")
            })?);
            text.push('\n');
        }
        fs::write(path, text).map_err(|error| format!("cannot write {}: {error}", path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_queue() -> OfflineQueue {
        let dir = std::env::temp_dir().join(format!("ukma-queue-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join(format!("queue-{}.jsonl", std::process::id()));
        let _ = std::fs::remove_file(&path);
        OfflineQueue::new(path)
    }

    fn event(kind: &str) -> HookEvent {
        match kind {
            "turn_end" => HookEvent::turn_end("s", "hello", "world"),
            "session_end" => HookEvent::session_end("s"),
            _ => HookEvent::prompt("s", "a question"),
        }
    }

    #[test]
    fn a_push_is_visible_and_bounded() {
        let mut queue = temp_queue();
        queue.push(&event("turn_end"), "TRANSPORT", "gateway down").expect("pushed");
        assert_eq!(queue.pending(), 1);
    }

    #[test]
    fn a_drain_replays_in_order_and_removes_the_taken() {
        let mut queue = temp_queue();
        queue.push(&event("turn_end"), "TRANSPORT", "down").expect("pushed");
        queue.push(&event("session_end"), "TRANSPORT", "down").expect("pushed");
        let mut seen = Vec::new();
        let (replayed, kept) = queue
            .drain(|e| {
                seen.push(e.event.as_event_str());
                true
            })
            .expect("drained");
        assert_eq!(replayed, 2);
        assert_eq!(kept, 0);
        assert_eq!(seen, vec!["turn_end", "session_end"]);
        assert_eq!(queue.pending(), 0);
    }

    #[test]
    fn a_drain_keeps_the_rejected() {
        let mut queue = temp_queue();
        queue.push(&event("turn_end"), "TRANSPORT", "down").expect("pushed");
        let (replayed, kept) = queue
            .drain(|_| false)
            .expect("drained");
        assert_eq!(replayed, 0);
        assert_eq!(kept, 1);
        assert_eq!(queue.pending(), 1);
    }

    #[test]
    fn a_torn_line_is_skipped_not_a_crash() {
        let mut queue = temp_queue();
        queue.push(&event("turn_end"), "TRANSPORT", "down").expect("pushed");
        // Append a torn line by hand.
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(queue.path())
            .expect("open");
        use std::io::Write;
        file.write_all(b"{\"event\":{\"event\":\"turn_end\"").expect("wrote a torn line");
        let (replayed, kept) = queue
            .drain(|_| true)
            .expect("drained");
        assert_eq!(replayed, 1);
        assert_eq!(kept, 0);
    }

    #[test]
    fn a_queue_at_the_cap_drops_the_oldest() {
        let mut queue = temp_queue();
        for _ in 0..(MAX_QUEUED_EVENTS + 5) {
            queue
                .push(&event("turn_end"), "TRANSPORT", "down")
                .expect("pushed");
        }
        assert_eq!(queue.pending(), MAX_QUEUED_EVENTS);
    }
}

impl HookEvent {
    /// The wire token of this event, for a test to check replay order.
    fn as_event_str(&self) -> String {
        self.event_kind().as_str().to_string()
    }
}
