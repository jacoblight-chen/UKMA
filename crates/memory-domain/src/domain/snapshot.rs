//! System snapshot domain types (Phase 12 S05, ADR-105/ADR-106).
//!
//! The snapshot domain is a self-contained, content-addressed revision
//! catalog keyed by (tenant, project, uri). `commit` applies entity changes,
//! then captures an immutable manifest (pointers to revisions, not payload
//! copies) that is append-only and idempotent by content. `diff` produces
//! a deterministic three-way report (added/changed/removed) between two
//! manifests. `restore` re-applies a manifest as a three-way delta
//! (changed → roll back; tombstoned-now-but-in-manifest → re-apply;
//! in-manifest-absent-but-current → tombstone), fail-closed to
//! `SNAPSHOT_RESTORE_INCOMPLETE` naming the unavailable URIs and never
//! leaving a partial state (INV-06 / INV-19). `ignore_rules` reads,
//! replaces, or clears the anchored-glob ignore patterns; a change bumps
//! the `ignore_rules_version` carried by subsequent manifests.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// An entity state change applied by a snapshot commit (ADR-105).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotEntityChange {
    /// The entity URI (project-root-anchored).
    pub uri: String,
    /// `Some(content)` upserts the entity at a new (content-addressed)
    /// revision; `None` tombstones (deletes) it, reversibly via the
    /// deletion ledger.
    pub content: Option<String>,
}

/// A system snapshot commit (ADR-105).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SnapshotCommit {
    /// Entity state changes applied before capture (default empty).
    pub changes: Vec<SnapshotEntityChange>,
    /// Revision ids to compact (drop the retained content, keep the id)
    /// before capture. A manifest pinning a compacted revision is
    /// unavailable at restore time.
    pub compact: Vec<String>,
}

/// One base entry of a snapshot manifest: the pinned revision for a URI.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapshotBaseEntry {
    /// The pinned content-addressed revision id.
    pub revision_id: String,
    /// `false` when the URI was tombstoned (deleted) at this manifest.
    pub present: bool,
}

/// An immutable, append-only, content-addressed snapshot manifest (ADR-105).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapshotManifest {
    /// Content-addressed id: `sha256(base + parent_id + ignore_rules_version)`.
    pub id: String,
    /// RFC 3339 creation timestamp.
    pub created_at: String,
    /// The parent manifest id (the HEAD before this commit), or `None` for
    /// the first commit.
    pub parent_id: Option<String>,
    /// The captured state: uri -> pinned revision. Pointers, not payload
    /// copies. A URI absent from the map is not captured; an entry with
    /// `present == false` is tombstoned at this manifest.
    pub base: BTreeMap<String, SnapshotBaseEntry>,
    /// The ignore-rules version in effect when this manifest was captured.
    pub ignore_rules_version: u64,
    /// Set when this commit was produced by a restore: the source snapshot
    /// id (ADR-106).
    pub restored_from: Option<String>,
}

/// The receipt for a snapshot commit.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapshotCommitReceipt {
    /// The captured (or pre-existing, idempotent) manifest.
    pub manifest: SnapshotManifest,
    /// `true` when this commit created a new manifest; `false` when the
    /// content-addressed id already existed (idempotent no-op, ADR-105).
    pub created: bool,
    /// The number of entity changes applied by this commit.
    pub applied: u32,
}

/// The kind of change between two manifests (ADR-105).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SnapshotDiffKind {
    /// Present in the target, absent in the base.
    Added,
    /// Present in both, with different pinned revisions (including a
    /// tombstone/revive transition).
    Changed,
    /// Present in the base, absent in the target.
    Removed,
}

/// One entry of a snapshot diff report.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapshotDiffEntry {
    /// The entity URI.
    pub uri: String,
    /// The classification of the change.
    pub kind: SnapshotDiffKind,
    /// The pinned revision in the base manifest (when present there).
    pub base_revision: Option<String>,
    /// The pinned revision in the target manifest (when present there).
    pub target_revision: Option<String>,
}

/// A deterministic three-way diff between two manifests (ADR-105).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapshotDiffReport {
    /// URIs added (present in target, absent in base), sorted by URI.
    pub added: Vec<SnapshotDiffEntry>,
    /// URIs changed (different pinned revisions), sorted by URI.
    pub changed: Vec<SnapshotDiffEntry>,
    /// URIs removed (present in base, absent in target), sorted by URI.
    pub removed: Vec<SnapshotDiffEntry>,
}

/// A snapshot diff request (ADR-105).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapshotDiff {
    /// The base (older) manifest id.
    pub base_manifest: String,
    /// The target (newer) manifest id.
    pub target_manifest: String,
}

/// A snapshot restore request (ADR-106).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapshotRestore {
    /// The snapshot (manifest) id to restore.
    pub snapshot_id: String,
}

/// The outcome of a snapshot restore (ADR-106).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapshotRestoreOutcome {
    /// URIs rolled back to their pinned revisions (changed / re-created).
    pub rolled_back: Vec<String>,
    /// URIs re-applied (tombstoned now, present in the manifest).
    pub reapplied: Vec<String>,
    /// URIs tombstoned (present now, absent from the manifest).
    pub tombstoned: Vec<String>,
    /// The new commit produced by the restore (ADR-106), or `None` when the
    /// restore was an idempotent no-op (state already equals the snapshot).
    pub manifest: Option<SnapshotManifest>,
    /// `true` when the restore was an idempotent no-op (target state
    /// already matched), per the (snapshot_id, target state) idempotency
    /// identity.
    pub no_op: bool,
}

/// The receipt for a snapshot restore.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapshotRestoreReceipt {
    /// The restore outcome.
    pub outcome: SnapshotRestoreOutcome,
}

/// The action of a snapshot ignore-rules operation (ADR-105).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SnapshotIgnoreAction {
    /// Read the current ignore patterns.
    #[default]
    Get,
    /// Replace the ignore patterns in full (ADR-105).
    Set,
    /// Clear the ignore patterns (ADR-105).
    Clear,
}

/// A snapshot ignore-rules request (ADR-105).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SnapshotIgnoreRules {
    /// The action (default `Get`).
    pub action: SnapshotIgnoreAction,
    /// The replacement patterns, used by `Set` (full replace).
    pub patterns: Vec<String>,
}

/// The result of a snapshot ignore-rules operation.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapshotIgnoreRulesResult {
    /// The current ignore patterns (anchored globs).
    pub patterns: Vec<String>,
    /// The ignore-rules version (bumped by `Set` and `Clear`).
    pub version: u64,
    /// The version delta applied by this operation (1 for Set/Clear, 0 for
    /// Get).
    pub bumped: bool,
}

// ---------------------------------------------------------------------------
// Read ops (ADR-105): `system.snapshot_log`, `system.snapshot_versions`,
// `system.snapshot_show`, `system.snapshot_diff_paths`.
// ---------------------------------------------------------------------------

/// A lightweight summary of a snapshot manifest (the `log` / `show` views;
/// omits the per-URI base for a compact chain view).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapshotManifestSummary {
    /// The content-addressed manifest id.
    pub id: String,
    /// RFC 3339 creation timestamp.
    pub created_at: String,
    /// The parent manifest id, or `None` for the first commit.
    pub parent_id: Option<String>,
    /// The number of URIs captured in the manifest.
    pub entity_count: u64,
    /// The ignore-rules version in effect at capture time.
    pub ignore_rules_version: u64,
    /// Set when produced by a restore: the source snapshot id.
    pub restored_from: Option<String>,
}

/// The request for `system.snapshot_log` (the manifest chain, newest first;
/// read-only).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SnapshotLog {
    /// The maximum number of chain entries to return (default 50, max 500).
    pub limit: Option<u64>,
}

/// The result of `system.snapshot_log`: the manifest chain, newest first.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapshotLogResult {
    /// The manifest summaries, newest first.
    pub entries: Vec<SnapshotManifestSummary>,
    /// The total number of manifests in the chain.
    pub total: u64,
    /// `true` when the chain was truncated by `limit`.
    pub has_more: bool,
}

/// The request for `system.snapshot_versions` (per-URI revision history;
/// read-only).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapshotVersions {
    /// The entity URI.
    pub uri: String,
    /// The maximum number of history entries to return (default 50, max 500).
    #[serde(default)]
    pub limit: Option<u64>,
}

/// One entry of the per-URI revision history: the revision a manifest
/// pinned for the URI.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapshotVersionsEntry {
    /// The manifest id that pinned this revision.
    pub manifest_id: String,
    /// The manifest creation timestamp (RFC 3339).
    pub created_at: String,
    /// The pinned content-addressed revision id.
    pub revision_id: String,
    /// `true` when the URI was present at this manifest; `false` when it
    /// was tombstoned there.
    pub present: bool,
}

/// The result of `system.snapshot_versions`: the per-URI revision history,
/// newest first.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapshotVersionsResult {
    /// The entity URI.
    pub uri: String,
    /// The per-URI history, newest first.
    pub entries: Vec<SnapshotVersionsEntry>,
    /// The number of manifests that captured this URI.
    pub total: u64,
    /// `true` when the history was truncated by `limit`.
    pub has_more: bool,
}

/// The request for `system.snapshot_show` (a manifest's summary, optionally
/// with a single URI's status versus the current state; read-only).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapshotShow {
    /// The manifest id to inspect.
    pub snapshot_id: String,
    /// An optional single URI to report the status for; omit for the full
    /// manifest summary.
    #[serde(default)]
    pub uri: Option<String>,
}

/// The status of a single URI in a snapshot, compared to the current
/// state.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapshotUriStatus {
    /// The entity URI.
    pub uri: String,
    /// `true` when the URI was captured in the manifest.
    pub in_manifest: bool,
    /// The pinned revision (None when not captured).
    pub pinned_revision: Option<String>,
    /// Whether the URI was present (not tombstoned) at this manifest.
    pub pinned_present: Option<bool>,
    /// Whether the URI is currently live (present, not tombstoned).
    pub current_live: bool,
    /// The URI's current live revision (None when not live).
    pub current_revision: Option<String>,
}

/// The result of `system.snapshot_show`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapshotShowResult {
    /// The manifest summary.
    pub manifest: SnapshotManifestSummary,
    /// The per-URI status; present only when `uri` was requested.
    pub uri_status: Option<SnapshotUriStatus>,
}

/// The request for `system.snapshot_diff_paths` (a paged, deterministic
/// view of the changed URIs of a diff; read-only).
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SnapshotDiffPaths {
    /// The base (older) manifest id.
    pub base_manifest: String,
    /// The target (newer) manifest id.
    pub target_manifest: String,
    /// The offset into the sorted changed-URI list (default 0).
    pub offset: u64,
    /// The page size (default 50, max 500; 0 means the default).
    pub limit: u64,
}

/// One entry of the paged diff view.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapshotDiffPathEntry {
    /// The entity URI.
    pub uri: String,
    /// The kind of change.
    pub kind: SnapshotDiffKind,
}

/// The result of `system.snapshot_diff_paths`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapshotDiffPathsResult {
    /// The paged changed-URI entries.
    pub entries: Vec<SnapshotDiffPathEntry>,
    /// The offset.
    pub offset: u64,
    /// The page size.
    pub limit: u64,
    /// The total number of changed URIs.
    pub total: u64,
    /// `true` when more entries exist beyond this page.
    pub has_more: bool,
}

impl Default for SnapshotDiffPaths {
    fn default() -> Self {
        Self {
            base_manifest: String::new(),
            target_manifest: String::new(),
            offset: 0,
            limit: 50,
        }
    }
}
