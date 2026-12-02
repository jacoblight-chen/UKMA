//! Backup/restore drill (P1-T7, §28.3 OPS-001).
//!
//! Verifies the full round-trip:
//! 1. Write canonical data through the SQLite adapter.
//! 2. Take a "snapshot" (checkpoint + file copy).
//! 3. Mutate the live database.
//! 4. Restore from the snapshot (re-open the copy).
//! 5. Verify the restored data matches the pre-mutation state.

use storage_ports::{MetadataPort, OutboxPort};
use ukma_contracts::ScopeRef;

fn scope() -> ScopeRef {
    ScopeRef {
        tenant_id: "drill".into(),
        project_id: "p1".into(),
        repo_id: None,
        workspace_id: None,
        agent_id: None,
        session_id: None,
    }
}

#[test]
fn backup_restore_roundtrip_preserves_canonical_data() {
    let dir = std::env::temp_dir().join(format!("ukma-drill-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let db_path = dir.join("live.db");
    let backup_path = dir.join("backup.db");

    // Clean up from any previous run.
    for path in [&db_path, &backup_path] {
        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_file(format!("{}-wal", path.display()));
        let _ = std::fs::remove_file(format!("{}-shm", path.display()));
    }

    // 1. Write canonical data.
    let store = ukma_adapter_sqlite::SqliteStore::open(&db_path).unwrap();
    let s = scope();
    store
        .put_cas(&s, "mem/item/a", serde_json::json!({"v": 1}), None)
        .unwrap();
    store
        .put_cas(&s, "mem/item/b", serde_json::json!({"v": 2}), None)
        .unwrap();
    store
        .enqueue(
            &s,
            ukma_adapter_sqlite::event("e1", "memory.episode.committed", 1),
        )
        .unwrap();
    store.checkpoint().unwrap();

    // 2. Take a snapshot: copy the database file.
    std::fs::copy(&db_path, &backup_path).unwrap();

    // 3. Mutate the live database.
    store
        .put_cas(&s, "mem/item/c", serde_json::json!({"v": 3}), None)
        .unwrap();
    store.checkpoint().unwrap();
    drop(store);

    // 4. Restore: open the backup copy.
    let restored = ukma_adapter_sqlite::SqliteStore::open(&backup_path).unwrap();

    // 5. Verify: the restored data has a and b but NOT c.
    let a = restored.get(&s, "mem/item/a").unwrap().expect("a exists");
    assert_eq!(a.value, serde_json::json!({"v": 1}));
    let b = restored.get(&s, "mem/item/b").unwrap().expect("b exists");
    assert_eq!(b.value, serde_json::json!({"v": 2}));
    assert!(
        restored.get(&s, "mem/item/c").unwrap().is_none(),
        "c must not exist in the backup"
    );

    // The outbox event is also preserved.
    let pending = restored.pending(&s, "consumer", 10).unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].event_id, "e1");

    // Cleanup.
    drop(restored);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn backup_scheduler_produces_valid_report_after_drill() {
    use storage_router::backup::{BackupAction, BackupPlan, BackupScheduler};

    let plan = BackupPlan::new("backups", 3600, 3);
    let mut scheduler = BackupScheduler::new(plan.clone());

    // First tick: due.
    assert!(matches!(scheduler.tick(1_000), BackupAction::Backup { .. }));
    scheduler.record(1_000, plan.path_for(1_000), 4096);

    // Second tick within interval: idle.
    assert_eq!(scheduler.tick(1_000 + 1_800), BackupAction::Idle);

    // Report reflects state.
    let report: serde_json::Value = serde_json::from_str(&scheduler.report_json(2_000)).unwrap();
    assert_eq!(report["backups"], 1);
    assert_eq!(report["age_secs"], 1_000);
    assert_eq!(report["due"], false);
}
