//! Session / turn wire types (append, list, commit, delete).

use super::*;

/// `memory.session_delete` response (MAPI-33).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionDeletionReceipt {
    /// Session that was tombstoned.
    pub session_id: String,
    /// Instant the tombstone was written.
    pub tombstoned_at: String,
    /// Deletion-ledger entry that keeps the action auditable.
    pub deletion_ledger_ref: String,
}

// Session sub-domain (ADR-064, MAPI-29..33)

/// `memory.session_append` request (MAPI-29).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppendTurn {
    /// Session to append to.
    pub session_id: String,
    /// `user`, `assistant`, `tool` or `system`.
    pub role: String,
    /// Turn body.
    pub text: String,
    /// Explicit index; `None` appends at the end.
    pub index: Option<u32>,
}

/// `memory.session_append` response.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnReceipt {
    /// Session id.
    pub session_id: String,
    /// Index the turn occupies.
    pub index: u32,
    /// Session etag after the append.
    pub etag: String,
    /// `false` when the identical turn was already present (idempotent retry).
    pub appended: bool,
}

/// `memory.session_get` request (MAPI-30).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GetSession {
    /// Session id.
    pub session_id: String,
    /// Include turn bodies (subject to the retention policy).
    #[serde(default)]
    pub include_turns: bool,
}

/// One turn as returned by `memory.session_get`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnView {
    /// Index.
    pub index: u32,
    /// Role.
    pub role: String,
    /// Body when retained and requested.
    pub text: Option<String>,
    /// Whether the body was withheld.
    pub redacted: bool,
    /// Creation instant.
    pub created_at: String,
}

/// `memory.session_get` response.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionView {
    /// Session id.
    pub session_id: String,
    /// `active`, `archived` or `deleted`.
    pub state: String,
    /// Live turn count.
    pub turn_count: u32,
    /// Highest archived index, when any commit happened.
    pub archived_through: Option<u32>,
    /// Archive artifact references.
    pub archives: Vec<String>,
    /// Creation instant.
    pub created_at: String,
    /// Last mutation instant.
    pub updated_at: String,
    /// Session etag.
    pub etag: String,
    /// Turns, when requested.
    pub turns: Vec<TurnView>,
}

/// `memory.session_list` request (MAPI-31).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListSessions {
    /// Only sessions in this state.
    pub state: Option<String>,
    /// Page request.
    pub page: PageRequest,
}

/// One row of `memory.session_list`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionSummary {
    /// Session id.
    pub session_id: String,
    /// State token.
    pub state: String,
    /// Live turn count.
    pub turn_count: u32,
    /// Last mutation instant.
    pub updated_at: String,
    /// Session etag.
    pub etag: String,
}

/// `memory.session_commit` request (MAPI-32).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitSession {
    /// Session to archive.
    pub session_id: String,
    /// Turns to keep live; `None` archives every turn.
    pub retain_recent_turns: Option<u32>,
    /// Request memory extraction for the archived range (M9-S04).
    #[serde(default)]
    pub extract: bool,
}

/// `memory.session_commit` response.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionCommit {
    /// Session id.
    pub session_id: String,
    /// Archive artifact reference, when a commit happened.
    pub archive_uri: Option<String>,
    /// Highest archived index, when a commit happened.
    pub archived_through: Option<u32>,
    /// Extraction job id, when `extract` was requested (M9-S04).
    pub job_id: Option<String>,
    /// Session etag after the commit.
    pub etag: String,
}

/// `memory.session_delete` request (MAPI-33).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeleteSession {
    /// Session to tombstone.
    pub session_id: String,
    /// Reason, recorded in the deletion ledger.
    pub reason: String,
}

// M9-S18-T5: the privacy wire types live in `domain_privacy.rs`; they are
// re-exported here so every `crate::domain::Privacy*` path is unchanged.
pub use crate::domain_privacy::{
    PrivacyActivate, PrivacyConfigView, PrivacyDetectionView, PrivacyEntry, PrivacyEntryView,
    PrivacyGet, PrivacyRuleView, PrivacyScan, PrivacyScanResult, PrivacyStateView, PrivacyUpsert,
};
