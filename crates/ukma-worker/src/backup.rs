//! Scheduled backups and cutover rollback (ADR-070, M9-S09).
//!
//! A backup is a pack with `kind: backup`. Restore reuses the pack verification
//! path rather than a second decoder, so a backup and a hand-made export can
//! never disagree about what a valid pack is.
//!
//! `Cutover` is the other half: before pointing a deployment at a different
//! pack it captures what was there, so the change can be undone with the same
//! machinery that applied it.

use std::sync::{Arc, Mutex};

use memory_domain::domain::{MemoryError, Result};
use memory_domain::persistence::PersistedState;
use memory_domain::service::MemoryService;
use serde::{Deserialize, Serialize};
use ukma_crypto::Cipher;
use ukma_pack::{
    apply_entries, entries_of, export, open_entries, ConflictPolicy, ExportRequest, PackKind,
    PackStore, PackSummary,
};

/// When to back up and how many to keep.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupSchedule {
    /// Minimum seconds between two backups.
    pub interval_secs: i64,
    /// Backups to keep; older ones are dropped after a successful run.
    pub retention: usize,
    /// Seal each backup with the configured key.
    pub encrypt: bool,
    /// Producer label recorded in the manifest.
    pub owner: String,
}

impl Default for BackupSchedule {
    fn default() -> Self {
        Self {
            interval_secs: 24 * 60 * 60,
            retention: 7,
            encrypt: false,
            owner: "ukma-worker".into(),
        }
    }
}

/// What one scheduled run did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupOutcome {
    /// Whether the schedule was due and a backup was written.
    pub ran: bool,
    /// The pack produced by this run.
    pub pack_id: Option<String>,
    /// Records in the pack.
    pub entries: u64,
    /// Manifest digest.
    pub digest: Option<String>,
    /// Whether the body is sealed.
    pub encrypted: bool,
    /// Backups dropped by retention.
    pub dropped: usize,
    /// When the next run becomes due.
    pub next_due_at: Option<i64>,
}

impl BackupOutcome {
    fn not_due(next_due_at: Option<i64>) -> Self {
        Self {
            ran: false,
            pack_id: None,
            entries: 0,
            digest: None,
            encrypted: false,
            dropped: 0,
            next_due_at,
        }
    }
}

/// A scheduler that turns elapsed time into packs.
pub struct BackupScheduler {
    store: Arc<PackStore>,
    service: Arc<MemoryService>,
    cipher: Option<Cipher>,
    schedule: BackupSchedule,
    last_run: Mutex<Option<i64>>,
}

impl BackupScheduler {
    /// Build a scheduler over a pack store and a memory service.
    pub fn new(
        store: Arc<PackStore>,
        service: Arc<MemoryService>,
        schedule: BackupSchedule,
    ) -> Self {
        Self {
            store,
            service,
            cipher: None,
            schedule,
            last_run: Mutex::new(None),
        }
    }

    /// Seal backups with `cipher`.
    pub fn with_cipher(mut self, cipher: Cipher) -> Self {
        self.cipher = Some(cipher);
        self
    }

    /// The active schedule.
    pub fn schedule(&self) -> &BackupSchedule {
        &self.schedule
    }

    /// When the schedule last produced a backup.
    pub fn last_run(&self) -> Option<i64> {
        *self.last_run.lock().expect("backup schedule lock")
    }

    /// When the schedule becomes due again.
    pub fn next_due_at(&self) -> Option<i64> {
        self.last_run().map(|at| at + self.schedule.interval_secs)
    }

    /// Whether a run is due at `now`.
    ///
    /// The interval is the only clock: a restart that loses the last-run time
    /// backs up immediately, which is the safe direction to be wrong in.
    pub fn due(&self, now: i64) -> bool {
        match self.last_run() {
            None => true,
            Some(at) => now.saturating_sub(at) >= self.schedule.interval_secs,
        }
    }

    /// Run the schedule if it is due.
    pub fn run(&self, now: i64) -> Result<BackupOutcome> {
        if !self.due(now) {
            return Ok(BackupOutcome::not_due(self.next_due_at()));
        }
        let pack_id = format!("backup-{now}");
        let snapshot = self.service.snapshot_state();
        let request = ExportRequest {
            pack_id: pack_id.clone(),
            kind: PackKind::Backup,
            created_by: self.schedule.owner.clone(),
            created_at: now,
            encrypt: self.schedule.encrypt,
            includes_derived: false,
        };
        let pack = export(&snapshot, &request, self.cipher.as_ref()).map_err(pack_error)?;
        self.store.put(&pack).map_err(pack_error)?;
        let dropped = self
            .store
            .prune(PackKind::Backup, self.schedule.retention)
            .map_err(pack_error)?;
        *self.last_run.lock().expect("backup schedule lock") = Some(now);
        Ok(BackupOutcome {
            ran: true,
            pack_id: Some(pack_id),
            entries: pack.manifest.entries,
            digest: Some(pack.manifest.digest),
            encrypted: pack.manifest.encryption.is_some(),
            dropped,
            next_due_at: self.next_due_at(),
        })
    }

    /// Every stored backup, newest first.
    pub fn backups(&self) -> Result<Vec<PackSummary>> {
        let mut backups: Vec<PackSummary> = self
            .store
            .list()
            .map_err(pack_error)?
            .into_iter()
            .filter(|summary| summary.kind == PackKind::Backup)
            .collect();
        backups.sort_by_key(|summary| std::cmp::Reverse(summary.created_at));
        Ok(backups)
    }
}

/// The record of one cutover, enough to undo it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CutoverRecord {
    /// Generation reached by the cutover; the revision a caller can quote.
    pub revision: u64,
    /// Pack holding the state that was replaced.
    pub before_pack_id: String,
    /// Pack that was applied.
    pub after_pack_id: String,
    /// Unix seconds.
    pub applied_at: i64,
}

/// Point a deployment at a different pack, reversibly.
pub struct Cutover {
    store: Arc<PackStore>,
    service: Arc<MemoryService>,
    cipher: Option<Cipher>,
    records: Mutex<Vec<CutoverRecord>>,
}

impl Cutover {
    /// Build a cutover over the same store and service the backup scheduler uses.
    pub fn new(store: Arc<PackStore>, service: Arc<MemoryService>) -> Self {
        Self {
            store,
            service,
            cipher: None,
            records: Mutex::new(Vec::new()),
        }
    }

    /// Seal the pre-cutover pack with `cipher`.
    pub fn with_cipher(mut self, cipher: Cipher) -> Self {
        self.cipher = Some(cipher);
        self
    }

    /// Apply `target_pack_id`, capturing what it replaced.
    ///
    /// The before-pack is written first and completely: a rollback must be
    /// possible even if applying the target fails halfway.
    pub fn cutover(
        &self,
        target_pack_id: &str,
        policy: ConflictPolicy,
        now: i64,
    ) -> Result<CutoverRecord> {
        let target = self
            .store
            .get(target_pack_id)
            .map_err(pack_error)?
            .ok_or_else(|| MemoryError::NotFound {
                resource: format!("pack/{target_pack_id}"),
            })?;
        let entries = open_entries(&target, self.cipher.as_ref()).map_err(pack_error)?;

        let before_pack_id = format!("cutover-{now}-before");
        let before_request = ExportRequest {
            pack_id: before_pack_id.clone(),
            kind: PackKind::Full,
            created_by: "ukma-cutover".into(),
            created_at: now,
            encrypt: self.cipher.is_some(),
            includes_derived: false,
        };
        let before = export(
            &self.service.snapshot_state(),
            &before_request,
            self.cipher.as_ref(),
        )
        .map_err(pack_error)?;
        self.store.put(&before).map_err(pack_error)?;

        let mut next = self.service.snapshot_state();
        let report =
            apply_entries(&mut next, &entries, policy, None, target_pack_id).map_err(pack_error)?;
        if report.applied == 0 && report.skipped == 0 {
            return Err(MemoryError::InvalidArgument {
                field: "pack_id".into(),
                reason: format!("pack `{target_pack_id}` carries no records to apply"),
            });
        }
        self.service.apply_state(&next);
        let record = CutoverRecord {
            revision: next.generation,
            before_pack_id,
            after_pack_id: target_pack_id.to_string(),
            applied_at: now,
        };
        self.records
            .lock()
            .expect("cutover records lock")
            .push(record.clone());
        Ok(record)
    }

    /// Put the pre-cutover state back.
    pub fn rollback(&self, record: &CutoverRecord) -> Result<()> {
        let pack = self
            .store
            .get(&record.before_pack_id)
            .map_err(pack_error)?
            .ok_or_else(|| MemoryError::NotFound {
                resource: format!("pack/{}", record.before_pack_id),
            })?;
        let entries = open_entries(&pack, self.cipher.as_ref()).map_err(pack_error)?;
        // Rollback restores what was there, so it replaces: it must not merge a
        // record written after the cutover into the pre-cutover state.
        let mut restored = PersistedState::default();
        apply_entries(
            &mut restored,
            &entries,
            ConflictPolicy::Overwrite,
            None,
            &record.before_pack_id,
        )
        .map_err(pack_error)?;
        self.service.apply_state(&restored);
        Ok(())
    }

    /// Every cutover this process performed, oldest first.
    pub fn records(&self) -> Vec<CutoverRecord> {
        self.records.lock().expect("cutover records lock").clone()
    }

    /// The generation a pack would install, without applying it.
    pub fn revision_of(&self, pack_id: &str) -> Result<u64> {
        let pack = self
            .store
            .get(pack_id)
            .map_err(pack_error)?
            .ok_or_else(|| MemoryError::NotFound {
                resource: format!("pack/{pack_id}"),
            })?;
        let entries = open_entries(&pack, self.cipher.as_ref()).map_err(pack_error)?;
        let generation = entries
            .iter()
            .find(|entry| entry.group == "meta" && entry.id == "generation")
            .and_then(|entry| entry.value.as_u64())
            .unwrap_or_default();
        Ok(generation)
    }
}

fn pack_error(error: ukma_pack::PackError) -> MemoryError {
    MemoryError::InvalidArgument {
        field: "pack".into(),
        reason: error.to_string(),
    }
}

/// Count the entries a pack holds without opening its body.
pub fn entries_in(pack_id: &str, store: &PackStore) -> Result<u64> {
    let pack = store
        .get(pack_id)
        .map_err(pack_error)?
        .ok_or_else(|| MemoryError::NotFound {
            resource: format!("pack/{pack_id}"),
        })?;
    Ok(pack.manifest.entries)
}

/// Round-trip a state through a pack, for a restore drill.
pub fn round_trip(state: &PersistedState, pack_id: &str) -> Result<PersistedState> {
    let request = ExportRequest {
        pack_id: pack_id.to_string(),
        kind: PackKind::Full,
        created_by: "drill".into(),
        created_at: 0,
        encrypt: false,
        includes_derived: false,
    };
    let pack = export(state, &request, None).map_err(pack_error)?;
    let entries = open_entries(&pack, None).map_err(pack_error)?;
    let mut restored = PersistedState::default();
    apply_entries(
        &mut restored,
        &entries,
        ConflictPolicy::Overwrite,
        None,
        pack_id,
    )
    .map_err(pack_error)?;
    Ok(restored)
}

/// The entry count of a state, for drill comparisons.
pub fn entry_count(state: &PersistedState) -> usize {
    entries_of(state).len()
}
