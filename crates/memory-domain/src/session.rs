//! Conversation sessions (ADR-064, M9-S03).
//!
//! A session is a first-class `memory` sub-domain record: ordered, immutable
//! turns that can be archived on `commit` and tombstoned on `delete`. The raw
//! conversation body is only retained when the retention policy asks for it;
//! the default keeps a summary plus an artifact reference.
//!
//! Invariants (ADR-064):
//! - appending the same `(session_id, turn_index)` with the same payload is a
//!   no-op that returns `appended: false`;
//! - appending a *different* payload to an occupied index is a conflict;
//! - a committed range becomes immutable; only later turns may be appended;
//! - delete writes a tombstone; the session is no longer readable but its
//!   deletion receipt remains auditable.

use serde::{Deserialize, Serialize};

use crate::domain::{MemoryError, Result};

/// Session lifecycle (§§ `ACTIVE -> ARCHIVED -> DELETED`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionState {
    /// Accepting turns.
    Active,
    /// Archived; no further turns.
    Archived,
    /// Tombstoned.
    Deleted,
}

impl SessionState {
    /// Stable token.
    pub fn as_str(self) -> &'static str {
        match self {
            SessionState::Active => "active",
            SessionState::Archived => "archived",
            SessionState::Deleted => "deleted",
        }
    }

    /// Parse a wire token.
    pub fn parse(token: &str) -> Option<Self> {
        match token {
            "active" => Some(SessionState::Active),
            "archived" => Some(SessionState::Archived),
            "deleted" => Some(SessionState::Deleted),
            _ => None,
        }
    }
}

/// How much of a session is retained when it is committed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RetentionPolicy {
    /// Keep the raw turn bodies (default `false`: summary + artifact ref only).
    pub raw: bool,
    /// Turns to keep live after a commit (`None` archives everything).
    pub retain_recent_turns: Option<u32>,
}

/// One appended turn.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TurnRecord {
    /// Zero-based position in the session.
    pub index: u32,
    /// `user` | `assistant` | `tool` | `system`.
    pub role: String,
    /// Body (empty when redacted by the retention policy).
    pub text: String,
    /// Content digest of the body, used for append idempotency.
    pub digest: String,
    /// Creation instant (epoch seconds).
    pub created_at: i64,
    /// Whether the body is withheld in views.
    pub redacted: bool,
}

/// A session record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionRecord {
    /// Session id.
    pub session_id: String,
    /// Tenant that owns the session.
    pub tenant_id: String,
    /// Project that owns the session.
    pub project_id: String,
    /// Agent that owns the session (the isolation sandbox component).
    pub agent_id: String,
    /// State.
    pub state: SessionState,
    /// Turns, keyed by index.
    pub turns: std::collections::BTreeMap<u32, TurnRecord>,
    /// Highest index archived by a commit (`None` before the first commit).
    pub archived_through: Option<u32>,
    /// Creation instant.
    pub created_at: i64,
    /// Last mutation instant.
    pub updated_at: i64,
    /// Revision counter (etag source).
    pub revision: u64,
    /// Retention policy applied at commit.
    pub retention: RetentionPolicy,
    /// Archive artifact references, oldest first.
    pub archives: Vec<String>,
}

impl SessionRecord {
    /// New active session.
    pub fn new(
        session_id: impl Into<String>,
        tenant_id: impl Into<String>,
        project_id: impl Into<String>,
        agent_id: impl Into<String>,
        now: i64,
    ) -> Self {
        Self {
            session_id: session_id.into(),
            tenant_id: tenant_id.into(),
            project_id: project_id.into(),
            agent_id: agent_id.into(),
            state: SessionState::Active,
            turns: std::collections::BTreeMap::new(),
            archived_through: None,
            created_at: now,
            updated_at: now,
            revision: 0,
            retention: RetentionPolicy::default(),
            archives: Vec::new(),
        }
    }

    /// Content tag of the current revision.
    pub fn etag(&self) -> String {
        format!("{}:{}", self.session_id, self.revision)
    }

    /// Number of live turns.
    pub fn turn_count(&self) -> usize {
        self.turns.len()
    }

    /// Next index a caller should append to.
    pub fn next_index(&self) -> u32 {
        self.turns
            .keys()
            .next_back()
            .map(|last| last + 1)
            .unwrap_or(0)
    }

    /// Append a turn.
    ///
    /// Returns `(index, appended)`: `appended == false` means the exact same
    /// payload was already there (idempotent retry).
    pub fn append(
        &mut self,
        index: Option<u32>,
        role: &str,
        text: &str,
        digest: String,
        now: i64,
    ) -> Result<(u32, bool)> {
        if self.state != SessionState::Active {
            return Err(MemoryError::PolicyDenied {
                reason: format!(
                    "session {} is {}; appends are only allowed while active",
                    self.session_id,
                    self.state.as_str()
                ),
            });
        }
        if role.trim().is_empty() {
            return Err(MemoryError::InvalidArgument {
                field: "role".to_string(),
                reason: "must be non-empty".to_string(),
            });
        }
        let index = index.unwrap_or_else(|| self.next_index());
        if let Some(archived) = self.archived_through {
            if index <= archived {
                return Err(MemoryError::PolicyDenied {
                    reason: format!("turn {index} is inside the archived range (<= {archived})"),
                });
            }
        }
        if let Some(existing) = self.turns.get(&index) {
            if existing.digest == digest {
                return Ok((index, false));
            }
            return Err(MemoryError::StateConflict {
                resource: format!("session {} turn {index}", self.session_id),
                state: "occupied".to_string(),
                operation: "append a different payload".to_string(),
            });
        }
        if index != self.next_index() {
            return Err(MemoryError::InvalidArgument {
                field: "index".to_string(),
                reason: format!(
                    "turn indexes are contiguous; expected {}, got {index}",
                    self.next_index()
                ),
            });
        }
        let redacted = !self.retention.raw;
        self.turns.insert(
            index,
            TurnRecord {
                index,
                role: role.to_string(),
                text: if redacted {
                    String::new()
                } else {
                    text.to_string()
                },
                digest,
                created_at: now,
                redacted,
            },
        );
        self.revision += 1;
        self.updated_at = now;
        Ok((index, true))
    }

    /// Plan a commit: which turns leave the live set, and the archive ref.
    ///
    /// The caller writes the archive artifact; this method only advances the
    /// state machine and reports what to persist.
    pub fn commit(
        &mut self,
        retain_recent_turns: Option<u32>,
        archive_uri: String,
        now: i64,
    ) -> Result<Option<u32>> {
        if self.state != SessionState::Active {
            return Err(MemoryError::PolicyDenied {
                reason: format!("session {} is not active", self.session_id),
            });
        }
        if self.turns.is_empty() {
            return Ok(None);
        }
        self.retention.retain_recent_turns = retain_recent_turns;
        let last = *self.turns.keys().next_back().expect("non-empty");
        let keep = retain_recent_turns.unwrap_or(0);
        if keep >= self.turns.len() as u32 {
            return Ok(None);
        }
        let archived_through = last.saturating_sub(keep);
        if self
            .archived_through
            .is_some_and(|through| through >= archived_through)
        {
            return Ok(None);
        }
        self.archived_through = Some(archived_through);
        self.archives.push(archive_uri);
        self.revision += 1;
        self.updated_at = now;
        Ok(Some(archived_through))
    }

    /// Drop the bodies of turns that are already sealed by a commit.
    ///
    /// `commit` only advances the state machine: it must never destroy a body
    /// before an artifact holds it, so scrubbing is a separate step that the
    /// archive writer calls *after* the artifact is durable (M9-S04).
    pub fn scrub_archived(&mut self) -> usize {
        let Some(archived_through) = self.archived_through else {
            return 0;
        };
        let mut scrubbed = 0;
        for turn in self
            .turns
            .values_mut()
            .filter(|turn| turn.index <= archived_through && !turn.redacted)
        {
            turn.text.clear();
            turn.redacted = true;
            scrubbed += 1;
        }
        if scrubbed > 0 {
            self.revision += 1;
        }
        scrubbed
    }

    /// Tombstone the session.
    pub fn delete(&mut self, now: i64) -> Result<()> {
        if self.state == SessionState::Deleted {
            return Err(MemoryError::AlreadyDeleted {
                resource: format!("session {}", self.session_id),
            });
        }
        self.state = SessionState::Deleted;
        self.revision += 1;
        self.updated_at = now;
        Ok(())
    }
}

/// Content digest used for append idempotency.
pub fn digest_of(text: &str) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(text.as_bytes());
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> SessionRecord {
        SessionRecord::new("s1", "t1", "p1", "a1", 100)
    }

    fn digest(text: &str) -> String {
        crate::session::digest_of(text)
    }

    #[test]
    fn append_is_idempotent_on_the_same_payload() {
        let mut session = session();
        let (index, appended) = session
            .append(Some(0), "user", "hello", digest("hello"), 101)
            .expect("append");
        assert_eq!((index, appended), (0, true));
        let (index, appended) = session
            .append(Some(0), "user", "hello", digest("hello"), 102)
            .expect("retry");
        assert_eq!((index, appended), (0, false));
        assert_eq!(session.turn_count(), 1);
        // Without an index the caller is asking for a *new* turn, even when the
        // body happens to repeat (a conversation may say "yes" twice).
        let (index, appended) = session
            .append(None, "user", "hello", digest("hello"), 103)
            .expect("append");
        assert_eq!((index, appended), (1, true));
        assert_eq!(session.turn_count(), 2);
    }

    #[test]
    fn a_different_payload_at_the_same_index_is_a_conflict() {
        let mut session = session();
        session
            .append(Some(0), "user", "hello", digest("hello"), 101)
            .expect("append");
        let error = session
            .append(Some(0), "user", "different", digest("different"), 102)
            .expect_err("conflict");
        assert!(matches!(error, MemoryError::StateConflict { .. }));
    }

    #[test]
    fn indexes_are_contiguous() {
        let mut session = session();
        let error = session
            .append(Some(3), "user", "gap", digest("gap"), 101)
            .expect_err("gap");
        assert!(matches!(error, MemoryError::InvalidArgument { .. }));
    }

    #[test]
    fn commit_archives_everything_by_default() {
        let mut session = session();
        for index in 0..3u32 {
            session
                .append(
                    None,
                    "user",
                    &format!("turn {index}"),
                    digest(&format!("{index}")),
                    101,
                )
                .expect("append");
        }
        let through = session
            .commit(None, "artifact:sha256:abc".to_string(), 110)
            .expect("commit");
        assert_eq!(through, Some(2));
        assert_eq!(session.archives.len(), 1);
        // Committing again with nothing new is a no-op.
        let again = session
            .commit(None, "artifact:sha256:abc".to_string(), 111)
            .expect("commit");
        assert_eq!(again, None);
        // Turns inside the archived range can no longer be appended.
        let error = session
            .append(Some(1), "user", "late", digest("late"), 112)
            .expect_err("archived");
        assert!(matches!(error, MemoryError::PolicyDenied { .. }));
    }

    #[test]
    fn retention_keeps_the_recent_turns_live() {
        let mut session = session();
        for index in 0..5u32 {
            session
                .append(
                    None,
                    "user",
                    &format!("turn {index}"),
                    digest(&format!("{index}")),
                    101,
                )
                .expect("append");
        }
        let through = session
            .commit(Some(2), "artifact:sha256:abc".to_string(), 110)
            .expect("commit");
        assert_eq!(through, Some(2), "turns 3 and 4 stay live");
    }

    #[test]
    fn scrubbing_waits_for_the_artifact() {
        let mut session = session();
        session.retention.raw = true;
        for index in 0..3u32 {
            session
                .append(
                    None,
                    "user",
                    &format!("body {index}"),
                    digest(&format!("{index}")),
                    101,
                )
                .expect("append");
        }
        let through = session
            .commit(Some(1), "artifact:sha256:abc".to_string(), 110)
            .expect("commit");
        assert_eq!(through, Some(1));
        // The commit alone never destroys a body.
        assert_eq!(session.turns[&0].text, "body 0");
        let scrubbed = session.scrub_archived();
        assert_eq!(scrubbed, 2);
        assert!(session.turns[&0].redacted && session.turns[&1].redacted);
        assert_eq!(
            session.turns[&2].text, "body 2",
            "live turns keep their body"
        );
        assert_eq!(session.scrub_archived(), 0, "scrubbing is idempotent");
    }

    #[test]
    fn raw_retention_is_opt_in() {
        let mut session = session();
        session
            .append(None, "user", "secret body", digest("secret body"), 101)
            .expect("append");
        let turn = session.turns.get(&0).expect("turn");
        assert!(turn.redacted, "bodies are redacted by default");
        assert!(turn.text.is_empty());

        let mut raw = session;
        raw.retention.raw = true;
        raw.append(None, "user", "kept body", digest("kept body"), 102)
            .expect("append");
        assert_eq!(raw.turns.get(&1).expect("turn").text, "kept body");
    }

    #[test]
    fn delete_is_a_tombstone_and_not_repeatable() {
        let mut session = session();
        session
            .append(None, "user", "hello", digest("hello"), 101)
            .expect("append");
        session.delete(120).expect("delete");
        assert_eq!(session.state, SessionState::Deleted);
        let error = session.delete(121).expect_err("double delete");
        assert!(matches!(error, MemoryError::AlreadyDeleted { .. }));
        let error = session
            .append(None, "user", "late", digest("late"), 122)
            .expect_err("deleted");
        assert!(matches!(error, MemoryError::PolicyDenied { .. }));
    }
}
