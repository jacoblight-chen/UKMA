//! System snapshot domain (Phase 12 S05, ADR-105 / ADR-106).
//!
//! The snapshot domain is a self-contained, content-addressed revision
//! catalog keyed by (tenant, project, uri). `system.snapshot_commit`
//! applies entity changes (upsert / tombstone) and optional compaction,
//! then captures an immutable, append-only, content-addressed manifest
//! (pointers to revisions, not payload copies). A commit whose
//! content-addressed id already existed is an idempotent no-op (ADR-105).
//!
//! `system.snapshot_diff` produces a deterministic three-way report
//! (added / changed / removed) between two manifests.
//!
//! `system.snapshot_restore` re-applies a manifest as a three-way delta
//! (present at a different revision → roll back; present but currently
//! tombstoned or absent → re-apply; currently present but absent from
//! the manifest → tombstone). It is two-phase and fail-closed (INV-06 /
//! INV-19): the whole delta is validated first (every pinned revision's
//! content must be retained); if any is unavailable the restore aborts
//! with `SNAPSHOT_RESTORE_INCOMPLETE` naming the URIs and applies
//! nothing. A successful restore produces a new commit
//! (`restored_from = <source>`); a restore whose target state already
//! matches is an idempotent no-op. Deletions are reversible: a
//! tombstoned entity keeps its last known revision, so re-applying it
//! restores its content (ADR-106).
//!
//! `system.snapshot_ignore_rules` reads, replaces in full, or clears the
//! anchored-glob ignore patterns; a `Set` or `Clear` bumps the
//! `ignore_rules_version` carried by subsequent manifests, and ignore
//! patterns are applied at capture time (a matched URI is not captured).
//!
//! All ops are own-tenant only and gated on `system:snapshot`. Split out
//! of `service/mod.rs`. A child module may read its parent's private
//! names, so nothing here is more public than it was before.

use super::*;
use crate::domain::{
    SnapshotBaseEntry, SnapshotCommit, SnapshotCommitReceipt, SnapshotDiff, SnapshotDiffEntry,
    SnapshotDiffKind, SnapshotDiffPathEntry, SnapshotDiffPaths, SnapshotDiffPathsResult,
    SnapshotDiffReport, SnapshotIgnoreAction, SnapshotIgnoreRules, SnapshotIgnoreRulesResult,
    SnapshotLog, SnapshotLogResult, SnapshotManifest, SnapshotManifestSummary, SnapshotRestore,
    SnapshotRestoreOutcome, SnapshotRestoreReceipt, SnapshotShow, SnapshotShowResult,
    SnapshotUriStatus, SnapshotVersions, SnapshotVersionsEntry, SnapshotVersionsResult,
};

/// Snapshot domain state for one (tenant, project) (S05, ADR-105/ADR-106).
#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct SnapshotProjectState {
    /// Entity catalog: uri -> state.
    catalog: BTreeMap<String, SnapshotEntityState>,
    /// Content-addressed revision store: revision_id -> retained content
    /// (`None` = compacted / unavailable).
    revisions: BTreeMap<String, Option<String>>,
    /// Append-only, immutable, content-addressed manifests.
    snapshots: BTreeMap<String, SnapshotManifest>,
    /// Commit order (append-only); the last entry is the HEAD manifest.
    manifest_order: Vec<String>,
    /// Anchored-glob ignore patterns (ADR-105).
    ignore_rules: Vec<String>,
    /// Ignore-rules version (bumped by set / clear; carried by manifests).
    ignore_rules_version: u64,
}

/// One entity's snapshot state (S05, ADR-105/ADR-106). A tombstoned entity
/// keeps its last known revision so a later restore can re-apply it
/// (reversible deletion).
#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct SnapshotEntityState {
    /// The current (or, when tombstoned, last known) pinned
    /// content-addressed revision id.
    pub(crate) current_revision: Option<String>,
    /// `true` when the entity is tombstoned (deleted).
    pub(crate) tombstoned: bool,
}

/// Scope needed to commit, diff, restore, or manage snapshot ignore rules
/// (Phase 12 S05, ADR-105/ADR-106).
pub const SCOPE_SYSTEM_SNAPSHOT: &str = "system:snapshot";

/// The snapshot-domain storage key: `tenant|project`.
fn snapshot_key(ctx: &RequestContext) -> String {
    format!("{}|{}", ctx.scope.tenant_id, ctx.scope.project_id)
}

/// Content address (SHA-256 hex) of a payload.
fn sha256_hex(text: &str) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(text.as_bytes());
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Whether `uri` matches any anchored-glob pattern (`*` / `**` match any
/// run of characters; `?` matches any single character).
fn ignored(uri: &str, patterns: &[String]) -> bool {
    patterns.iter().any(|pattern| glob_match(pattern, uri))
}

/// Deterministic anchored wildcard match: `*` (and `**`) match zero or
/// more characters; `?` matches exactly one; any other character must
/// match literally. The pattern is anchored to the start of `uri` and
/// must consume the whole string.
fn glob_match(pattern: &str, uri: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let s: Vec<char> = uri.chars().collect();
    fn rec(pi: usize, si: usize, p: &[char], s: &[char]) -> bool {
        if pi == p.len() {
            return si == s.len();
        }
        if p[pi] == '*' {
            // Collapse a run of `*` to one (they are equivalent).
            let mut n = pi + 1;
            while n < p.len() && p[n] == '*' {
                n += 1;
            }
            // The `*` matches zero or more characters.
            for k in si..=s.len() {
                if rec(n, k, p, s) {
                    return true;
                }
            }
            return false;
        }
        if si == s.len() {
            return false;
        }
        let ok = match p[pi] {
            '?' => true,
            c => c == s[si],
        };
        if !ok {
            return false;
        }
        rec(pi + 1, si + 1, p, s)
    }
    rec(0, 0, &p, &s)
}

/// The canonical base encoding for content addressing: each captured URI
/// in lexicographic order as `uri|<present flag>|<revision_id>`, joined
/// by newlines.
fn canonical_base(base: &BTreeMap<String, SnapshotBaseEntry>) -> String {
    base.iter()
        .map(|(uri, entry)| format!("{}|{}|{}", uri, entry.present, entry.revision_id))
        .collect::<Vec<_>>()
        .join("\n")
}

impl MemoryService {
    /// `system.snapshot_commit`: apply entity changes (upsert / tombstone)
    /// and optional revision compaction, then capture an immutable,
    /// append-only, content-addressed manifest. A commit whose id already
    /// existed is an idempotent no-op (ADR-105).
    pub fn snapshot_commit(
        &self,
        ctx: &RequestContext,
        request: &SnapshotCommit,
    ) -> Result<SnapshotCommitReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_SYSTEM_SNAPSHOT)?;
        let now = self.now();
        let created_at = format_rfc3339(now);
        let mut state = self.lock();
        let key = snapshot_key(ctx);
        let project = state.snapshot_projects.entry(key).or_default();

        // 1. Apply changes, then compact.
        for change in &request.changes {
            let entity = project.catalog.entry(change.uri.clone()).or_default();
            if let Some(content) = &change.content {
                // Upsert: pin a new (content-addressed) revision and retain
                // its content. If the entity was tombstoned, re-applying
                // revives it.
                let revision = sha256_hex(content);
                entity.tombstoned = false;
                entity.current_revision = Some(revision);
                project
                    .revisions
                    .insert(sha256_hex(content), Some(content.clone()));
            } else {
                // Tombstone (ADR-106): keep the last known revision so the
                // deletion is reversible.
                entity.tombstoned = true;
                // `current_revision` (the last known revision) is kept.
            }
        }
        for revision in &request.compact {
            // Drop the retained content but keep the id. An unknown
            // revision is already unavailable: a no-op.
            if let Some(slot) = project.revisions.get_mut(revision) {
                *slot = None;
            }
        }

        // 2. The parent is the HEAD before this commit.
        let parent_id = project.manifest_order.last().cloned();

        // 3. Capture the base (ignore-matched URIs are not captured).
        let mut base = BTreeMap::new();
        for (uri, entity) in &project.catalog {
            if ignored(uri, &project.ignore_rules) {
                continue;
            }
            base.insert(
                uri.clone(),
                SnapshotBaseEntry {
                    revision_id: entity.current_revision.clone().unwrap_or_default(),
                    present: !entity.tombstoned,
                },
            );
        }

        // 3a. No net change (ADR-105): the captured graph is identical to
        //     the current HEAD (same revision map, same ignore version).
        //     Re-committing the same revision graph is a no-op: return the
        //     existing HEAD manifest and create nothing.
        if let Some(head_id) = project.manifest_order.last() {
            if let Some(head) = project.snapshots.get(head_id) {
                if head.base == base && head.ignore_rules_version == project.ignore_rules_version {
                    return Ok(SnapshotCommitReceipt {
                        manifest: head.clone(),
                        created: false,
                        applied: request.changes.len() as u32,
                    });
                }
            }
        }

        // 4. Content-address the manifest.
        let canonical = format!(
            "{}|{}|{}",
            canonical_base(&base),
            parent_id.clone().unwrap_or_default(),
            project.ignore_rules_version
        );
        let id = sha256_hex(&canonical);

        // 5. Idempotent: a pre-existing id is a no-op.
        let (created, manifest) = if project.snapshots.contains_key(&id) {
            (
                false,
                project
                    .snapshots
                    .get(&id)
                    .cloned()
                    .expect("manifest just checked"),
            )
        } else {
            let manifest = SnapshotManifest {
                id: id.clone(),
                created_at,
                parent_id,
                base,
                ignore_rules_version: project.ignore_rules_version,
                restored_from: None,
            };
            project.snapshots.insert(id.clone(), manifest.clone());
            project.manifest_order.push(id.clone());
            (true, manifest)
        };

        // 6. Audit a new commit (a no-op already has its event recorded).
        if created {
            let revision = project.manifest_order.len() as u64;
            self.record_event(
                "system.snapshot.committed",
                &id,
                revision,
                Some(id.clone()),
                serde_json::json!({
                    "id": id,
                    "parent_id": manifest.parent_id,
                    "ignore_rules_version": manifest.ignore_rules_version,
                    "created_at": manifest.created_at,
                }),
            );
        }

        Ok(SnapshotCommitReceipt {
            manifest,
            created,
            applied: request.changes.len() as u32,
        })
    }

    /// `system.snapshot_diff`: a deterministic three-way report between
    /// two manifests (added / changed / removed, each sorted by URI).
    pub fn snapshot_diff(
        &self,
        ctx: &RequestContext,
        request: &SnapshotDiff,
    ) -> Result<SnapshotDiffReport> {
        self.authorizer.require_scope(ctx, SCOPE_SYSTEM_SNAPSHOT)?;
        let state = self.lock();
        let key = snapshot_key(ctx);
        let project = state
            .snapshot_projects
            .get(&key)
            .ok_or(MemoryError::NotFound {
                resource: key.clone(),
            })?;
        let base = project
            .snapshots
            .get(&request.base_manifest)
            .ok_or(MemoryError::NotFound {
                resource: request.base_manifest.clone(),
            })?;
        let target =
            project
                .snapshots
                .get(&request.target_manifest)
                .ok_or(MemoryError::NotFound {
                    resource: request.target_manifest.clone(),
                })?;

        // The union of captured URIs.
        let mut uris: std::collections::BTreeSet<String> = base.base.keys().cloned().collect();
        uris.extend(target.base.keys().cloned());

        let mut added = Vec::new();
        let mut changed = Vec::new();
        let mut removed = Vec::new();
        for uri in &uris {
            let b = base.base.get(uri);
            let t = target.base.get(uri);
            match (b, t) {
                (None, Some(t)) => added.push(SnapshotDiffEntry {
                    uri: uri.clone(),
                    kind: SnapshotDiffKind::Added,
                    base_revision: None,
                    target_revision: Some(t.revision_id.clone()),
                }),
                (Some(b), None) => removed.push(SnapshotDiffEntry {
                    uri: uri.clone(),
                    kind: SnapshotDiffKind::Removed,
                    base_revision: Some(b.revision_id.clone()),
                    target_revision: None,
                }),
                (Some(b), Some(t)) => {
                    if b.present != t.present || b.revision_id != t.revision_id {
                        changed.push(SnapshotDiffEntry {
                            uri: uri.clone(),
                            kind: SnapshotDiffKind::Changed,
                            base_revision: Some(b.revision_id.clone()),
                            target_revision: Some(t.revision_id.clone()),
                        });
                    }
                }
                (None, None) => {}
            }
        }
        Ok(SnapshotDiffReport {
            added,
            changed,
            removed,
        })
    }

    /// `system.snapshot_restore`: re-apply a manifest as a three-way delta
    /// (ADR-106). Two-phase and fail-closed: the whole delta is validated
    /// before anything is applied; if any pinned revision's content is
    /// unavailable, the restore aborts with `SNAPSHOT_RESTORE_INCOMPLETE`
    /// naming the URIs and applies nothing (INV-06 / INV-19). A
    /// successful restore produces a new commit; a restore whose target
    /// state already matches is an idempotent no-op.
    pub fn snapshot_restore(
        &self,
        ctx: &RequestContext,
        request: &SnapshotRestore,
    ) -> Result<SnapshotRestoreReceipt> {
        self.authorizer.require_scope(ctx, SCOPE_SYSTEM_SNAPSHOT)?;
        let now = self.now();
        let created_at = format_rfc3339(now);
        let mut state = self.lock();
        let key = snapshot_key(ctx);
        let project = state
            .snapshot_projects
            .get_mut(&key)
            .ok_or(MemoryError::NotFound {
                resource: key.clone(),
            })?;
        let manifest =
            project
                .snapshots
                .get(&request.snapshot_id)
                .ok_or(MemoryError::NotFound {
                    resource: request.snapshot_id.clone(),
                })?;

        // The union of the manifest's captured URIs and the current
        // catalog URIs.
        let mut uris: std::collections::BTreeSet<String> = manifest.base.keys().cloned().collect();
        uris.extend(project.catalog.keys().cloned());

        // A planned step: the URI, the op to apply, and the target
        // revision (kept; empty for tombstone).
        #[derive(Clone)]
        struct PlannedStep {
            uri: String,
            op: &'static str,
            to: String,
        }
        let mut plan: Vec<PlannedStep> = Vec::new();
        let mut rolled_back = Vec::new();
        let mut reapplied = Vec::new();
        let mut tombstoned = Vec::new();
        let mut unavailable = Vec::new();

        // Phase 1: validate and plan (fail-closed).
        for uri in &uris {
            let m = manifest.base.get(uri);
            let c = project.catalog.get(uri);
            let current_live =
                matches!(c, Some(e) if !e.tombstoned && e.current_revision.is_some());
            let current_revision = c
                .and_then(|e| e.current_revision.clone())
                .unwrap_or_default();
            match m {
                Some(entry) if entry.present => {
                    // Target: present at the pinned revision; the content
                    // must be retained (fail-closed if not).
                    if !matches!(project.revisions.get(&entry.revision_id), Some(Some(_))) {
                        unavailable.push(uri.clone());
                        continue;
                    }
                    if current_live && current_revision == entry.revision_id {
                        // Already at the pinned revision: no change.
                    } else if !current_live {
                        // Currently tombstoned or absent: re-apply.
                        plan.push(PlannedStep {
                            uri: uri.clone(),
                            op: "reapply",
                            to: entry.revision_id.clone(),
                        });
                        reapplied.push(uri.clone());
                    } else {
                        // Currently present at a different revision: roll
                        // back.
                        plan.push(PlannedStep {
                            uri: uri.clone(),
                            op: "rollback",
                            to: entry.revision_id.clone(),
                        });
                        rolled_back.push(uri.clone());
                    }
                }
                Some(_entry) => {
                    // Target: tombstoned. Only a currently live entity
                    // needs to be tombstoned.
                    if current_live {
                        plan.push(PlannedStep {
                            uri: uri.clone(),
                            op: "tombstone",
                            to: String::new(),
                        });
                        tombstoned.push(uri.clone());
                    }
                }
                None => {
                    // Not captured in the manifest: a currently live
                    // entity is deleted (tombstoned).
                    if current_live {
                        plan.push(PlannedStep {
                            uri: uri.clone(),
                            op: "tombstone",
                            to: String::new(),
                        });
                        tombstoned.push(uri.clone());
                    }
                }
            }
        }

        if !unavailable.is_empty() {
            // Fail-closed: nothing is applied.
            return Err(MemoryError::SnapshotRestoreIncomplete {
                detail: format!(
                    "revision content unavailable for: {}",
                    unavailable.join(", ")
                ),
            });
        }

        // An idempotent no-op: the target state already matches.
        if plan.is_empty() {
            return Ok(SnapshotRestoreReceipt {
                outcome: SnapshotRestoreOutcome {
                    rolled_back,
                    reapplied,
                    tombstoned,
                    manifest: None,
                    no_op: true,
                },
            });
        }

        // Phase 2: apply the validated delta.
        for step in &plan {
            match step.op {
                "reapply" | "rollback" => {
                    // Re-apply / roll back: pin the target revision and
                    // ensure its content is retained. The content was
                    // already validated as retained in phase 1, so the
                    // retained slot is `Some`; keep it (revive the entity).
                    let entity = project.catalog.entry(step.uri.clone()).or_default();
                    entity.tombstoned = false;
                    entity.current_revision = Some(step.to.clone());
                }
                "tombstone" => {
                    // Delete (reversibly): mark tombstoned, keeping the
                    // last known revision in `current_revision`.
                    if let Some(entity) = project.catalog.get_mut(&step.uri) {
                        entity.tombstoned = true;
                    }
                }
                _ => unreachable!("snapshot restore step op"),
            }
        }

        // A successful restore produces a new commit.
        let parent_id = project.manifest_order.last().cloned();
        let mut base = BTreeMap::new();
        for (uri, entity) in &project.catalog {
            if ignored(uri, &project.ignore_rules) {
                continue;
            }
            base.insert(
                uri.clone(),
                SnapshotBaseEntry {
                    revision_id: entity.current_revision.clone().unwrap_or_default(),
                    present: !entity.tombstoned,
                },
            );
        }
        let canonical = format!(
            "{}|{}|{}",
            canonical_base(&base),
            parent_id.clone().unwrap_or_default(),
            project.ignore_rules_version
        );
        let id = sha256_hex(&canonical);
        // The restored state content-addresses to a pre-existing manifest
        // only if it was already captured; a fresh state is a new commit.
        if !project.snapshots.contains_key(&id) {
            let manifest = SnapshotManifest {
                id: id.clone(),
                created_at,
                parent_id,
                base,
                ignore_rules_version: project.ignore_rules_version,
                restored_from: Some(request.snapshot_id.clone()),
            };
            project.snapshots.insert(id.clone(), manifest.clone());
            project.manifest_order.push(id.clone());
            let revision = project.manifest_order.len() as u64;
            self.record_event(
                "system.snapshot.restored",
                &id,
                revision,
                Some(request.snapshot_id.clone()),
                serde_json::json!({
                    "id": id,
                    "restored_from": request.snapshot_id,
                    "rolled_back": rolled_back,
                    "reapplied": reapplied,
                    "tombstoned": tombstoned,
                }),
            );
            Ok(SnapshotRestoreReceipt {
                outcome: SnapshotRestoreOutcome {
                    rolled_back,
                    reapplied,
                    tombstoned,
                    manifest: Some(manifest),
                    no_op: false,
                },
            })
        } else {
            // The restored state equals an already-captured manifest:
            // report it without creating a duplicate commit.
            let manifest = project
                .snapshots
                .get(&id)
                .cloned()
                .expect("manifest just checked");
            let revision = project.manifest_order.len() as u64;
            self.record_event(
                "system.snapshot.restored",
                &id,
                revision,
                Some(request.snapshot_id.clone()),
                serde_json::json!({
                    "id": id,
                    "restored_from": request.snapshot_id,
                    "rolled_back": rolled_back,
                    "reapplied": reapplied,
                    "tombstoned": tombstoned,
                }),
            );
            Ok(SnapshotRestoreReceipt {
                outcome: SnapshotRestoreOutcome {
                    rolled_back,
                    reapplied,
                    tombstoned,
                    manifest: Some(manifest),
                    no_op: false,
                },
            })
        }
    }

    /// `system.snapshot_ignore_rules`: read, replace in full, or clear the
    /// anchored-glob ignore patterns. `Set` and `Clear` bump the
    /// `ignore_rules_version`; `Get` does not (ADR-105).
    pub fn snapshot_ignore_rules(
        &self,
        ctx: &RequestContext,
        request: &SnapshotIgnoreRules,
    ) -> Result<SnapshotIgnoreRulesResult> {
        self.authorizer.require_scope(ctx, SCOPE_SYSTEM_SNAPSHOT)?;
        let mut state = self.lock();
        let key = snapshot_key(ctx);
        let project = state.snapshot_projects.entry(key).or_default();
        match request.action {
            SnapshotIgnoreAction::Get => Ok(SnapshotIgnoreRulesResult {
                patterns: project.ignore_rules.clone(),
                version: project.ignore_rules_version,
                bumped: false,
            }),
            SnapshotIgnoreAction::Set => {
                project.ignore_rules = request.patterns.clone();
                project.ignore_rules_version += 1;
                Ok(SnapshotIgnoreRulesResult {
                    patterns: project.ignore_rules.clone(),
                    version: project.ignore_rules_version,
                    bumped: true,
                })
            }
            SnapshotIgnoreAction::Clear => {
                project.ignore_rules.clear();
                project.ignore_rules_version += 1;
                Ok(SnapshotIgnoreRulesResult {
                    patterns: project.ignore_rules.clone(),
                    version: project.ignore_rules_version,
                    bumped: true,
                })
            }
        }
    }

    /// `system.snapshot_log`: the manifest chain, newest first (read-only).
    pub fn snapshot_log(
        &self,
        ctx: &RequestContext,
        request: &SnapshotLog,
    ) -> Result<SnapshotLogResult> {
        self.authorizer.require_scope(ctx, SCOPE_SYSTEM_SNAPSHOT)?;
        let mut state = self.lock();
        let key = snapshot_key(ctx);
        let project = state.snapshot_projects.entry(key).or_default();

        let limit = request.limit.unwrap_or(50).min(500);
        let total = project.manifest_order.len() as u64;

        let mut entries: Vec<SnapshotManifestSummary> = Vec::new();
        for id in project.manifest_order.iter().rev() {
            if entries.len() >= limit as usize {
                break;
            }
            if let Some(manifest) = project.snapshots.get(id) {
                entries.push(SnapshotManifestSummary {
                    id: manifest.id.clone(),
                    created_at: manifest.created_at.clone(),
                    parent_id: manifest.parent_id.clone(),
                    entity_count: manifest.base.len() as u64,
                    ignore_rules_version: manifest.ignore_rules_version,
                    restored_from: manifest.restored_from.clone(),
                });
            }
        }

        let has_more = (entries.len() as u64) < total;

        Ok(SnapshotLogResult {
            has_more,
            total,
            entries,
        })
    }

    /// `system.snapshot_versions`: per-URI revision history across the
    /// manifest chain (read-only).
    pub fn snapshot_versions(
        &self,
        ctx: &RequestContext,
        request: &SnapshotVersions,
    ) -> Result<SnapshotVersionsResult> {
        self.authorizer.require_scope(ctx, SCOPE_SYSTEM_SNAPSHOT)?;
        let mut state = self.lock();
        let key = snapshot_key(ctx);
        let project = state.snapshot_projects.entry(key).or_default();

        let limit = request.limit.unwrap_or(50).min(500);

        let mut entries: Vec<SnapshotVersionsEntry> = Vec::new();
        for id in project.manifest_order.iter().rev() {
            if entries.len() >= limit as usize {
                break;
            }
            if let Some(manifest) = project.snapshots.get(id) {
                if let Some(entry) = manifest.base.get(&request.uri) {
                    entries.push(SnapshotVersionsEntry {
                        manifest_id: manifest.id.clone(),
                        created_at: manifest.created_at.clone(),
                        revision_id: entry.revision_id.clone(),
                        present: entry.present,
                    });
                }
            }
        }

        let total = entries.len() as u64;

        Ok(SnapshotVersionsResult {
            uri: request.uri.clone(),
            entries,
            total,
            has_more: false,
        })
    }

    /// `system.snapshot_show`: a manifest's summary, optionally with a
    /// single URI's status versus the current state (read-only).
    pub fn snapshot_show(
        &self,
        ctx: &RequestContext,
        request: &SnapshotShow,
    ) -> Result<SnapshotShowResult> {
        self.authorizer.require_scope(ctx, SCOPE_SYSTEM_SNAPSHOT)?;
        let mut state = self.lock();
        let key = snapshot_key(ctx);
        let project = state.snapshot_projects.entry(key).or_default();
        let manifest =
            project
                .snapshots
                .get(&request.snapshot_id)
                .ok_or(MemoryError::NotFound {
                    resource: format!("snapshot {}", request.snapshot_id),
                })?;

        let manifest_summary = SnapshotManifestSummary {
            id: manifest.id.clone(),
            created_at: manifest.created_at.clone(),
            parent_id: manifest.parent_id.clone(),
            entity_count: manifest.base.len() as u64,
            ignore_rules_version: manifest.ignore_rules_version,
            restored_from: manifest.restored_from.clone(),
        };

        let uri_status = request.uri.as_ref().map(|uri| {
            let pinned = manifest.base.get(uri);
            let current_entity = project.catalog.get(uri);
            SnapshotUriStatus {
                uri: uri.clone(),
                in_manifest: pinned.is_some(),
                pinned_revision: pinned.map(|e| e.revision_id.clone()),
                pinned_present: pinned.map(|e| e.present),
                current_live: current_entity.map(|e| !e.tombstoned).unwrap_or(false),
                current_revision: current_entity.and_then(|e| e.current_revision.clone()),
            }
        });

        Ok(SnapshotShowResult {
            manifest: manifest_summary,
            uri_status,
        })
    }

    /// `system.snapshot_diff_paths`: a paged, deterministic view of the
    /// changed URIs of a diff (read-only).
    pub fn snapshot_diff_paths(
        &self,
        ctx: &RequestContext,
        request: &SnapshotDiffPaths,
    ) -> Result<SnapshotDiffPathsResult> {
        // Reuse the full three-way report, then flatten, sort, and page.
        let full = self.snapshot_diff(
            ctx,
            &SnapshotDiff {
                base_manifest: request.base_manifest.clone(),
                target_manifest: request.target_manifest.clone(),
            },
        )?;

        let mut all: Vec<SnapshotDiffPathEntry> = full
            .added
            .iter()
            .chain(full.changed.iter())
            .chain(full.removed.iter())
            .map(|entry| SnapshotDiffPathEntry {
                uri: entry.uri.clone(),
                kind: entry.kind,
            })
            .collect();
        all.sort_by(|a, b| a.uri.cmp(&b.uri));
        all.dedup();

        let total = all.len() as u64;
        let limit = if request.limit == 0 {
            50
        } else {
            request.limit.min(500)
        };
        let offset = request.offset.min(total);

        let entries: Vec<SnapshotDiffPathEntry> = all
            .iter()
            .skip(offset as usize)
            .take(limit as usize)
            .cloned()
            .collect();

        let has_more = (offset as usize + entries.len()) < all.len();

        Ok(SnapshotDiffPathsResult {
            has_more,
            total,
            limit,
            offset,
            entries,
        })
    }
}
