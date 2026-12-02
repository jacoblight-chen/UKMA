//! MC-BACKUP-01..04: scheduled backups, retention and cutover rollback.
//!
//! The end-to-end restore (a real scope with real memories, restored from a
//! pack) lives in `ukma-integration/tests/restore_drill.rs`. This file proves
//! the scheduling and cutover mechanics in isolation.

use std::sync::Arc;

use memory_domain::persistence::PersistedState;
use memory_domain::service::MemoryService;
use serde_json::json;
use ukma_pack::{export, ConflictPolicy, ExportRequest, PackKind, PackStore};
use ukma_worker::backup::{BackupSchedule, BackupScheduler, Cutover};

fn seeded(generation: u64) -> PersistedState {
    PersistedState {
        generation,
        sequence: generation * 10,
        ..PersistedState::default()
    }
}

fn service_at(generation: u64) -> Arc<MemoryService> {
    let service = MemoryService::new();
    service.apply_state(&seeded(generation));
    Arc::new(service)
}

fn schedule(retention: usize) -> BackupSchedule {
    BackupSchedule {
        interval_secs: 3_600,
        retention,
        encrypt: false,
        owner: "worker-test".into(),
    }
}

fn request(pack_id: &str) -> ExportRequest {
    ExportRequest {
        pack_id: pack_id.to_string(),
        kind: PackKind::Full,
        created_by: "worker-test".into(),
        created_at: 1_000,
        encrypt: false,
        includes_derived: false,
    }
}

// MC-BACKUP-01
#[test]
fn mc_backup_01_the_schedule_fires_once_per_interval() {
    let store = Arc::new(PackStore::in_memory());
    let scheduler = BackupScheduler::new(store, service_at(4), schedule(7));

    assert!(scheduler.due(1_000), "a fresh process backs up immediately");
    let first = scheduler.run(1_000).expect("first backup");
    assert!(first.ran);
    assert_eq!(
        first.entries, 4,
        "the privacy catalog, its flag and the sequence/generation scalars"
    );
    assert_eq!(first.next_due_at, Some(4_600));

    let second = scheduler.run(1_500).expect("not due yet");
    assert!(
        !second.ran,
        "a run inside the interval must not produce a pack"
    );
    assert_eq!(scheduler.backups().expect("list").len(), 1);

    let third = scheduler.run(4_600).expect("due again");
    assert!(third.ran);
    assert_eq!(scheduler.backups().expect("list").len(), 2);
}

// MC-BACKUP-02
#[test]
fn mc_backup_02_retention_keeps_only_the_newest_backups() {
    let store = Arc::new(PackStore::in_memory());
    let scheduler = BackupScheduler::new(Arc::clone(&store), service_at(1), schedule(2));

    for run in 0..4 {
        let outcome = scheduler.run(1_000 + run * 3_600).expect("backup");
        assert!(outcome.ran);
    }
    let kept = scheduler.backups().expect("list");
    assert_eq!(
        kept.len(),
        2,
        "retention keeps exactly the configured count"
    );
    // Newest first: the two most recent timestamps survive.
    assert_eq!(kept[0].created_at, 1_000 + 3 * 3_600);
    assert_eq!(kept[1].created_at, 1_000 + 2 * 3_600);

    // A full export is a different kind and is never swept by backup retention.
    let manual = export(&seeded(9), &request("manual-pack"), None).expect("export");
    store.put(&manual).expect("put");
    scheduler.run(1_000 + 10 * 3_600).expect("backup");
    assert!(
        store.get("manual-pack").expect("get").is_some(),
        "backup retention must not delete a hand-made pack"
    );
}

// MC-BACKUP-03
#[test]
fn mc_backup_03_a_cutover_reports_the_revision_it_installed() {
    let store = Arc::new(PackStore::in_memory());
    let service = service_at(1);
    let target = export(&seeded(42), &request("target-pack"), None).expect("export");
    store.put(&target).expect("put");

    let cutover = Cutover::new(Arc::clone(&store), Arc::clone(&service));
    assert_eq!(cutover.revision_of("target-pack").expect("revision"), 42);

    let record = cutover
        .cutover("target-pack", ConflictPolicy::Overwrite, 2_000)
        .expect("cutover");
    assert_eq!(record.revision, 42);
    assert_eq!(service.snapshot_state().generation, 42);
    assert_eq!(record.after_pack_id, "target-pack");
    assert_eq!(cutover.records().len(), 1);
}

// MC-BACKUP-04
#[test]
fn mc_backup_04_a_cutover_can_be_rolled_back() {
    let store = Arc::new(PackStore::in_memory());
    let service = service_at(7);
    let target = export(&seeded(42), &request("target-pack"), None).expect("export");
    store.put(&target).expect("put");

    let cutover = Cutover::new(Arc::clone(&store), Arc::clone(&service));
    let record = cutover
        .cutover("target-pack", ConflictPolicy::Overwrite, 2_000)
        .expect("cutover");
    assert_eq!(service.snapshot_state().generation, 42);

    // The pre-cutover pack exists before the target is applied, so a rollback
    // is possible even if applying the target had failed.
    assert!(store.get(&record.before_pack_id).expect("get").is_some());

    cutover.rollback(&record).expect("rollback");
    let restored = service.snapshot_state();
    assert_eq!(
        restored.generation, 7,
        "rollback restores the prior revision"
    );
    assert_eq!(restored.sequence, 70);

    // A rollback of an unknown pack is a reported not-found, not a silent no-op.
    let mut missing = record.clone();
    missing.before_pack_id = "never-written".into();
    assert!(cutover.rollback(&missing).is_err());
}

// A record written after the cutover does not survive the rollback.
#[test]
fn mc_backup_05_rollback_replaces_rather_than_merges() {
    let store = Arc::new(PackStore::in_memory());
    let service = service_at(3);
    let target = export(&seeded(8), &request("target-pack"), None).expect("export");
    store.put(&target).expect("put");

    let cutover = Cutover::new(Arc::clone(&store), Arc::clone(&service));
    let record = cutover
        .cutover("target-pack", ConflictPolicy::Overwrite, 2_000)
        .expect("cutover");

    // Something changes after the cutover.
    let mut after = service.snapshot_state();
    after.generation = 99;
    after.items.insert("late".into(), json!({ "id": "late" }));
    service.apply_state(&after);

    cutover.rollback(&record).expect("rollback");
    let restored = service.snapshot_state();
    assert_eq!(restored.generation, 3);
    assert!(restored.items.is_empty(), "a rollback is a replacement");
}
