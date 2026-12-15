//! End-to-end canonical migration (FM-006, §29.4): the shipped
//! `canonical_migrations()` chain run against the **real SQLite store**.
//!
//! Paths covered:
//! - positive: a fresh (legacy v1) store migrates to v2 and the v2 step
//!   really stamps the records; the version survives a re-open;
//! - no-op: re-migrating an up-to-date store (and targeting the legacy
//!   version) skips without touching a step;
//! - failure: a store newer than the build is refused and left untouched;
//!   a broken chain is refused and left untouched; a failing step leaves
//!   the recorded version and the data untouched; a non-object canonical
//!   record fails the step closed;
//! - crash-resume: a run that crashed before recording the new version
//!   re-applies v2 idempotently (already-stamped records are not re-written).

use storage_ports::migration::Migration;
use storage_ports::ports::MetadataPort;
use storage_ports::{
    canonical_migrations, migrate, PortResult, SchemaVersionPort, StorageError,
    CANONICAL_SCHEMA_VERSION,
};
use ukma_contracts::ScopeRef;

fn scope() -> ScopeRef {
    ScopeRef {
        tenant_id: "migration".into(),
        project_id: "e2e".into(),
        repo_id: None,
        workspace_id: None,
        agent_id: None,
        session_id: None,
    }
}

fn other_scope() -> ScopeRef {
    ScopeRef {
        tenant_id: "migration-other".into(),
        project_id: "e2e".into(),
        repo_id: None,
        workspace_id: None,
        agent_id: None,
        session_id: None,
    }
}

fn temp_db(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("ukma-migrate-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join(format!("{name}.db"));
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
    }
    path
}

fn steps() -> Vec<&'static dyn Migration> {
    canonical_migrations()
}

/// A migration step that always refuses: the fixture for failure paths.
struct RefusingMigration;

impl Migration for RefusingMigration {
    fn version(&self) -> u32 {
        2
    }

    fn name(&self) -> &'static str {
        "refusing"
    }

    fn apply(&self, _store: &dyn MetadataPort, _scope: &ScopeRef) -> PortResult<()> {
        Err(StorageError::Internal("step refused by fixture".into()))
    }
}

#[test]
fn a_fresh_store_is_legacy_v1_and_migrates_to_v2() {
    let path = temp_db("fresh");
    let store = ukma_adapter_sqlite::SqliteStore::open(&path).unwrap();
    let s = scope();

    // A store written before versioning existed is a v1 canonical store.
    assert_eq!(store.schema_version().unwrap(), 1, "legacy store => v1");

    store
        .put_cas(&s, "cfg:one", serde_json::json!({"name": "one"}), None)
        .unwrap();
    store
        .put_cas(&s, "cfg:two", serde_json::json!({"name": "two"}), None)
        .unwrap();

    let report = migrate(&store, &s, &steps(), CANONICAL_SCHEMA_VERSION).unwrap();
    assert_eq!(report.from, 1);
    assert_eq!(report.to, 2);
    assert!(!report.skipped);
    assert_eq!(
        report.applied,
        vec!["v2:stamp-schema-version"],
        "only v2 runs from v1"
    );

    // The v2 step really stamped the records (CAS at the observed revision).
    let one = store.get(&s, "cfg:one").unwrap().expect("record exists");
    assert_eq!(one.value.get("schema_version"), Some(&serde_json::json!(2)));
    assert_eq!(one.revision, 2, "the stamp is a real CAS bump");
    let two = store.get(&s, "cfg:two").unwrap().expect("record exists");
    assert_eq!(two.value.get("schema_version"), Some(&serde_json::json!(2)));

    // The version is durable: a re-open sees v2.
    drop(store);
    let reopened = ukma_adapter_sqlite::SqliteStore::open(&path).unwrap();
    assert_eq!(reopened.schema_version().unwrap(), 2);
}

#[test]
fn re_migrating_an_up_to_date_store_is_a_no_op() {
    let store = ukma_adapter_sqlite::SqliteStore::open(temp_db("noop")).unwrap();
    let s = scope();
    store
        .put_cas(&s, "cfg:x", serde_json::json!({"schema_version": 2}), None)
        .unwrap();
    migrate(&store, &s, &steps(), CANONICAL_SCHEMA_VERSION).unwrap();

    let report = migrate(&store, &s, &steps(), CANONICAL_SCHEMA_VERSION).unwrap();
    assert!(report.skipped, "an up-to-date store skips");
    assert!(report.applied.is_empty(), "no step may run");
    let entry = store.get(&s, "cfg:x").unwrap().unwrap();
    assert_eq!(entry.revision, 1, "no CAS bump on the skipped run");

    // Targeting the legacy version is a no-op as well.
    let legacy = ukma_adapter_sqlite::SqliteStore::open(temp_db("legacy")).unwrap();
    let report = migrate(&legacy, &s, &steps(), 1).unwrap();
    assert!(report.skipped);
    assert_eq!(report.from, 1);
    assert_eq!(report.to, 1);
}

#[test]
fn a_store_newer_than_the_build_is_refused_and_left_untouched() {
    let store = ukma_adapter_sqlite::SqliteStore::open(temp_db("newer")).unwrap();
    let s = scope();
    store.set_schema_version(99).unwrap();
    match migrate(&store, &s, &steps(), CANONICAL_SCHEMA_VERSION) {
        Err(StorageError::SchemaVersionUnsupported { found, supported }) => {
            assert_eq!(found, 99);
            assert_eq!(supported, CANONICAL_SCHEMA_VERSION);
        }
        other => panic!("expected SchemaVersionUnsupported, got {other:?}"),
    }
    assert_eq!(
        store.schema_version().unwrap(),
        99,
        "a downgraded run would corrupt data; the store is untouched"
    );
}

#[test]
fn a_broken_chain_is_refused_and_left_untouched() {
    let store = ukma_adapter_sqlite::SqliteStore::open(temp_db("broken")).unwrap();
    let s = scope();
    let only_baseline: Vec<&dyn Migration> = vec![&storage_ports::migrations::Baseline];
    match migrate(&store, &s, &only_baseline, CANONICAL_SCHEMA_VERSION) {
        Err(StorageError::MigrationChainBroken { from, next }) => {
            assert_eq!(from, 1, "a legacy store starts at v1");
            assert_eq!(next, 2);
        }
        other => panic!("expected MigrationChainBroken, got {other:?}"),
    }
    assert_eq!(
        store.schema_version().unwrap(),
        1,
        "no version advance on a broken chain"
    );
}

#[test]
fn a_failing_step_leaves_version_and_data_untouched() {
    let store = ukma_adapter_sqlite::SqliteStore::open(temp_db("failing")).unwrap();
    let s = scope();
    store
        .put_cas(&s, "cfg:kept", serde_json::json!({"name": "kept"}), None)
        .unwrap();
    let refusing = RefusingMigration;
    match migrate(&store, &s, &[&refusing], CANONICAL_SCHEMA_VERSION) {
        Err(StorageError::Internal(message)) => {
            assert!(message.contains("refused"), "{message}");
        }
        other => panic!("expected the step failure to surface, got {other:?}"),
    }
    assert_eq!(
        store.schema_version().unwrap(),
        1,
        "the version advances only after the step succeeds"
    );
    let entry = store.get(&s, "cfg:kept").unwrap().unwrap();
    assert_eq!(
        entry.value,
        serde_json::json!({"name": "kept"}),
        "the data is untouched"
    );
    assert_eq!(entry.revision, 1);
}

#[test]
fn a_crash_before_the_version_was_recorded_reapplies_v2_idempotently() {
    let store = ukma_adapter_sqlite::SqliteStore::open(temp_db("crash")).unwrap();
    let s = scope();
    store
        .put_cas(
            &s,
            "cfg:resume",
            serde_json::json!({"name": "resume"}),
            None,
        )
        .unwrap();

    // First run stamps the record and records version 2.
    migrate(&store, &s, &steps(), CANONICAL_SCHEMA_VERSION).unwrap();
    let first = store.get(&s, "cfg:resume").unwrap().unwrap();
    assert_eq!(first.revision, 2);

    // Simulate a crash before the version was durably recorded.
    store.set_schema_version(1).unwrap();

    // The resumed run re-applies v2: the already-stamped record must not be
    // re-written (no second CAS bump).
    let report = migrate(&store, &s, &steps(), CANONICAL_SCHEMA_VERSION).unwrap();
    assert_eq!(report.from, 1);
    assert_eq!(report.to, 2);
    let entry = store.get(&s, "cfg:resume").unwrap().unwrap();
    assert_eq!(
        entry.revision, 2,
        "idempotent replay: no re-CAS on stamped records"
    );
    assert_eq!(
        entry.value.get("schema_version"),
        Some(&serde_json::json!(2))
    );
}

#[test]
fn a_non_object_canonical_record_fails_the_step_closed() {
    let store = ukma_adapter_sqlite::SqliteStore::open(temp_db("scalar")).unwrap();
    let s = scope();
    store
        .put_cas(&s, "raw:scalar", serde_json::json!(42), None)
        .unwrap();
    match migrate(&store, &s, &steps(), CANONICAL_SCHEMA_VERSION) {
        Err(StorageError::InvalidArgument { field, .. }) => {
            assert_eq!(field, "canonical value");
        }
        other => panic!("expected the step to fail closed on a scalar record, got {other:?}"),
    }
    assert_eq!(
        store.schema_version().unwrap(),
        1,
        "a refused step must not advance the version"
    );
}

#[test]
fn a_migration_stamps_only_the_requested_scope() {
    let store = ukma_adapter_sqlite::SqliteStore::open(temp_db("multi")).unwrap();
    let s = scope();
    let other = other_scope();
    store
        .put_cas(&s, "cfg:a", serde_json::json!({"n": "a"}), None)
        .unwrap();
    store
        .put_cas(&other, "cfg:b", serde_json::json!({"n": "b"}), None)
        .unwrap();

    migrate(&store, &s, &steps(), CANONICAL_SCHEMA_VERSION).unwrap();

    assert_eq!(
        store
            .get(&s, "cfg:a")
            .unwrap()
            .unwrap()
            .value
            .get("schema_version"),
        Some(&serde_json::json!(2)),
        "the requested scope is stamped"
    );
    assert_eq!(
        store
            .get(&other, "cfg:b")
            .unwrap()
            .unwrap()
            .value
            .get("schema_version"),
        None,
        "other tenants are not touched by a scoped migration"
    );
}
