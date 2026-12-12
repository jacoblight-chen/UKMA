//! MC-BACKUP-01..11: scheduled backups, retention and cutover rollback.
//!
//! The end-to-end restore (a real scope with real memories, restored from a
//! pack) lives in `ukma-integration/tests/restore_drill.rs`. This file proves
//! the scheduling and cutover mechanics in isolation.

use std::collections::BTreeMap;
use std::sync::Arc;

use memory_domain::domain::MemoryError;
use memory_domain::persistence::PersistedState;
use memory_domain::service::MemoryService;
use serde_json::json;
use ukma_crypto::Cipher;
use ukma_pack::{
    export, open_entries, ConflictPolicy, ExportRequest, PackDocument, PackKind, PackManifest,
    PackStore,
};
use ukma_worker::backup::{
    entries_in, entry_count, round_trip, BackupSchedule, BackupScheduler, Cutover,
};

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

// A schedule with `encrypt` seals the pack body; only the configured key
// opens it.
#[test]
fn mc_backup_06_a_sealed_backup_round_trips_with_its_cipher() {
    let key = "11".repeat(32);
    let schedule = BackupSchedule {
        interval_secs: 3_600,
        retention: 7,
        encrypt: true,
        owner: "worker-test".into(),
    };
    let store = Arc::new(PackStore::in_memory());
    let scheduler = BackupScheduler::new(Arc::clone(&store), service_at(4), schedule.clone())
        .with_cipher(Cipher::new("backup-key", &key).expect("cipher"));

    let outcome = scheduler.run(1_000).expect("first sealed backup");
    assert!(outcome.ran);
    assert!(outcome.encrypted, "schedule.encrypt seals the pack body");
    assert_eq!(outcome.entries, 4);
    let pack_id = outcome.pack_id.expect("a pack was written");
    let pack = store.get(&pack_id).expect("get").expect("stored");
    assert!(
        pack.manifest.encryption.is_some(),
        "the manifest records the sealing"
    );

    // The same key, independently constructed, opens the body.
    let open_key = Cipher::new("backup-key", &key).expect("reconstructed cipher");
    let entries = open_entries(&pack, Some(&open_key)).expect("the configured key opens the body");
    assert_eq!(entries.len(), 4);

    // A missing key and the wrong key are reported, not silently guessed.
    assert!(
        open_entries(&pack, None).is_err(),
        "a sealed pack without a configured key is an error"
    );
    let wrong = Cipher::new("backup-key", &"22".repeat(32)).expect("wrong cipher");
    assert!(
        open_entries(&pack, Some(&wrong)).is_err(),
        "the wrong key must not open the body"
    );
}

// `Cutover::with_cipher` seals the before-pack, so a rollback stays possible
// in a key-only deployment.
#[test]
fn mc_backup_07_a_sealed_cutover_captures_and_rolls_back() {
    let key = "33".repeat(32);
    let cipher = Cipher::new("cutover-key", &key).expect("cipher");
    let store = Arc::new(PackStore::in_memory());
    let service = service_at(5);

    let target_request = ExportRequest {
        pack_id: "target-pack".to_string(),
        kind: PackKind::Full,
        created_by: "worker-test".into(),
        created_at: 1_000,
        encrypt: true,
        includes_derived: false,
    };
    let target = export(&seeded(42), &target_request, Some(&cipher)).expect("export");
    store.put(&target).expect("put");

    let cutover = Cutover::new(Arc::clone(&store), Arc::clone(&service)).with_cipher(cipher);

    // A sealed target is readable with the configured key.
    assert_eq!(cutover.revision_of("target-pack").expect("revision"), 42);

    let record = cutover
        .cutover("target-pack", ConflictPolicy::Overwrite, 2_000)
        .expect("sealed cutover");
    assert_eq!(record.revision, 42);

    let before = store
        .get(&record.before_pack_id)
        .expect("get")
        .expect("the before-pack is written first");
    assert!(
        before.manifest.encryption.is_some(),
        "with_cipher seals the before-pack"
    );

    cutover.rollback(&record).expect("rollback");
    assert_eq!(service.snapshot_state().generation, 5);
}

// Missing packs are refused as not-found by every reader that takes a
// pack id.
#[test]
fn mc_backup_08_missing_packs_are_refused_as_not_found() {
    let store = Arc::new(PackStore::in_memory());
    let service = service_at(6);
    let cutover = Cutover::new(Arc::clone(&store), Arc::clone(&service));

    let error = cutover
        .cutover("never-written", ConflictPolicy::Overwrite, 2_000)
        .expect_err("a missing pack is an error");
    assert!(
        matches!(&error, MemoryError::NotFound { resource } if resource == "pack/never-written"),
        "the missing pack is reported as not-found: {error:?}"
    );
    assert_eq!(
        service.snapshot_state().generation,
        6,
        "a refused cutover must not move the state"
    );

    assert!(
        matches!(
            cutover.revision_of("never-written"),
            Err(MemoryError::NotFound { .. })
        ),
        "revision_of is not-found for a missing pack"
    );
    assert!(
        matches!(
            entries_in("never-written", &store),
            Err(MemoryError::NotFound { .. })
        ),
        "entries_in is not-found for a missing pack"
    );
}

// A pack that verifies but carries no records is refused without touching
// state.
#[test]
fn mc_backup_09_an_empty_pack_is_refused_without_touching_state() {
    let store = Arc::new(PackStore::in_memory());
    let service = service_at(7);

    let empty = PackDocument {
        manifest: PackManifest {
            spec_version: "1.0.0".to_string(),
            pack_id: "empty-pack".to_string(),
            kind: PackKind::Full,
            created_by: "worker-test".to_string(),
            created_at: 1_000,
            counts: BTreeMap::new(),
            entries: 0,
            digest: PackDocument::digest_of(&[]),
            includes_derived: false,
            encryption: None,
        },
        entries: vec![],
        sealed: None,
    };
    store.put(&empty).expect("put");

    let cutover = Cutover::new(Arc::clone(&store), Arc::clone(&service));
    let error = cutover
        .cutover("empty-pack", ConflictPolicy::Overwrite, 2_000)
        .expect_err("a pack with no records is refused");
    assert!(
        matches!(&error, MemoryError::InvalidArgument { reason, .. } if reason.contains("carries no records to apply")),
        "the refusal names the pack: {error:?}"
    );
    assert_eq!(
        service.snapshot_state().generation,
        7,
        "a refused cutover must not move the state"
    );
}

// The restore-drill helper reproduces the state it exported.
#[test]
fn mc_backup_10_round_trip_reproduces_the_state_it_exported() {
    let mut state = seeded(11);
    state.items.insert("kept".into(), json!({ "id": "kept" }));

    let restored = round_trip(&state, "drill-pack").expect("round trip");
    assert_eq!(restored.generation, 11);
    assert_eq!(restored.sequence, 110);
    assert_eq!(
        restored.items.get("kept"),
        Some(&json!({ "id": "kept" })),
        "a round trip is lossless"
    );
}

// Pack metadata and the state agree on how many records exist.
#[test]
fn mc_backup_11_entry_counts_agree_between_pack_and_state() {
    let store = Arc::new(PackStore::in_memory());
    let base = entry_count(&seeded(12));
    let mut state = seeded(12);
    state
        .items
        .insert("counted".into(), json!({ "id": "counted" }));
    let pack = export(&state, &request("count-pack"), None).expect("export");
    store.put(&pack).expect("put");

    assert_eq!(
        entries_in("count-pack", &store).expect("count"),
        (base + 1) as u64,
        "one item on top of the scalars"
    );
    assert_eq!(
        entry_count(&state),
        base + 1,
        "the state and its pack metadata agree"
    );
}
