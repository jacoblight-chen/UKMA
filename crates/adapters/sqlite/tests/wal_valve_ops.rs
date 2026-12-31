//! W-3.10 (U7) goldens — the WAL valve: three-state backpressure + fail-closed
//! and the at-rest size after a checkpoint-and-trim.
//!
//! Honest boundary: no checkpoint / WAL op is registered in the frozen 291-op
//! registry (SCHEMA_CLOSED), so these exercise the storage-adapter-layer valve
//! (`WalValve`) and its `SqliteStore` I/O wiring — not an operation.

use storage_ports::MetadataPort;
use tempfile::tempdir;
use ukma_adapter_sqlite::{SqliteStore, ValveState, WalValve, WalValveConfig};
use ukma_contracts::ScopeRef;

fn scope() -> ScopeRef {
    ScopeRef {
        tenant_id: "tenant-a".into(),
        project_id: "project-a".into(),
        repo_id: None,
        workspace_id: None,
        agent_id: None,
        session_id: None,
    }
}

fn open_store() -> (SqliteStore, tempfile::TempDir) {
    let dir = tempdir().expect("tempdir");
    let path = dir.path().join("wal_valve.db");
    let store = SqliteStore::open(&path).expect("open");
    (store, dir)
}

/// A small config so the golden observes transitions without allocating gigabytes.
fn small_config() -> WalValveConfig {
    WalValveConfig {
        soft_threshold_bytes: 16,
        hard_multiplier: 2,
        at_rest_target_bytes: 512 * 1024,
    }
}

#[test]
fn backpressure_three_state_golden() {
    let mut valve = WalValve::new(small_config());
    // Nominal: below soft (hard = 32).
    let nominal = valve.observe(0, 0);
    assert_eq!(nominal.state, ValveState::Nominal);
    assert!(nominal.allow_write);
    assert!(!nominal.should_checkpoint);
    // Soft: at/above soft, below hard — a soft rate-limit (writes flow).
    let soft = valve.observe(16, 0);
    assert_eq!(soft.state, ValveState::SoftThrottle);
    assert!(soft.allow_write);
    assert!(soft.should_checkpoint);
    // Hard: at/above hard — backpressure (writes blocked).
    let hard = valve.observe(32, 0);
    assert_eq!(hard.state, ValveState::HardBackpressure);
    assert!(!hard.allow_write);
    assert!(hard.should_checkpoint);
}

#[test]
fn fail_closed_when_a_forced_checkpoint_cannot_drain() {
    let mut valve = WalValve::new(small_config());
    valve.observe(32, 0);
    assert_eq!(valve.state(), ValveState::HardBackpressure);
    // The forced checkpoint could not drain below hard.
    valve.record_checkpoint_outcome(false, 32);
    assert_eq!(valve.state(), ValveState::FailClosed);
    // FailClosed is sticky and refuses writes.
    let stuck = valve.observe(20, 0);
    assert_eq!(stuck.state, ValveState::FailClosed);
    assert!(!stuck.allow_write);
    // A clean (drained, below soft) observation is the reset.
    let reset = valve.observe(0, 0);
    assert_eq!(reset.state, ValveState::Nominal);
    assert!(reset.allow_write);
}

#[test]
fn the_io_path_feeds_the_valve() {
    let (store, _dir) = open_store();
    let scope = scope();
    let mut valve = WalValve::new(small_config());

    // After open + checkpoint, the WAL is drained to 0 → Nominal.
    store.checkpoint().expect("checkpoint");
    let wal_after_open = store.wal_size();
    assert_eq!(
        wal_after_open, 0,
        "a TRUNCATE checkpoint drains the WAL to 0"
    );
    let nominal = valve.observe(store.wal_size(), store.at_rest_size());
    assert_eq!(nominal.state, ValveState::Nominal);
    assert!(nominal.allow_write);

    // One write grows the WAL past the hard threshold (32 bytes) → backpressure.
    store
        .put_cas(&scope, "wal-valve/io", serde_json::json!({ "n": 1 }), None)
        .expect("put");
    let wal_after_write = store.wal_size();
    assert!(
        wal_after_write >= 32,
        "a WAL frame is at least a 32-byte header"
    );
    let hard = valve.observe(wal_after_write, store.at_rest_size());
    assert_eq!(hard.state, ValveState::HardBackpressure);
    assert!(!hard.allow_write);
    assert!(hard.should_checkpoint);

    // checkpoint_and_trim drains the WAL → back to Nominal.
    let report = store
        .checkpoint_and_trim(None)
        .expect("checkpoint_and_trim");
    assert_eq!(
        report.wal_after, 0,
        "the WAL is truncated after the checkpoint"
    );
    assert!(report.wal_after < report.wal_before);
    assert!(
        !report.trimmed,
        "the small at-rest file is below the default target"
    );
    let nominal = valve.observe(store.wal_size(), store.at_rest_size());
    assert_eq!(nominal.state, ValveState::Nominal);
    assert!(nominal.allow_write);
}

#[test]
fn at_rest_size_after_trim_golden() {
    let (store, _dir) = open_store();
    let scope = scope();

    // Inflate the at-rest (main) file: 200 keys × ~8KB ≈ 1.6MB.
    let blob = "x".repeat(8192);
    for i in 0..200 {
        store
            .put_cas(
                &scope,
                &format!("wal-valve/inflate-{i}"),
                serde_json::json!({ "blob": blob }),
                None,
            )
            .expect("put");
    }
    store.checkpoint().expect("checkpoint");
    let inflated = store.at_rest_size();
    assert!(
        inflated > 512 * 1024,
        "the at-rest file inflated past the 512KB target (got {inflated} bytes)"
    );

    // Overwrite with small values: the live data is now tiny, but the at-rest
    // file keeps the freed pages (high-water mark) until a VACUUM reclaims them.
    for i in 0..200 {
        store
            .put_cas(
                &scope,
                &format!("wal-valve/inflate-{i}"),
                serde_json::json!(0),
                None,
            )
            .expect("put");
    }
    store.checkpoint().expect("checkpoint");
    let before_trim = store.at_rest_size();
    assert!(
        before_trim > 512 * 1024,
        "the at-rest file stays inflated before the trim (got {before_trim} bytes)"
    );

    // checkpoint_and_trim: at_rest > 512KB target → a VACUUM trim runs.
    let report = store
        .checkpoint_and_trim(Some(512 * 1024))
        .expect("checkpoint_and_trim");
    assert!(
        report.trimmed,
        "the at-rest file exceeded the target, so a VACUUM ran"
    );
    assert!(
        report.at_rest_after < report.at_rest_before,
        "the VACUUM reclaimed freed pages"
    );
    assert!(
        report.at_rest_after <= 512 * 1024,
        "the at-rest size after the trim is at or below the target (got {} bytes)",
        report.at_rest_after
    );
    // The live data is still readable after the trim.
    let entry = store.get(&scope, "wal-valve/inflate-0").expect("get");
    assert!(
        entry.is_some(),
        "the trimmed store still serves its live data"
    );
}

#[test]
fn wal_valve_snapshot_reports_real_sizes() {
    let (store, _dir) = open_store();
    store.checkpoint().expect("checkpoint");
    let snapshot = store.wal_valve_snapshot();
    assert_eq!(
        snapshot.wal_before, snapshot.wal_after,
        "a snapshot runs no checkpoint"
    );
    assert_eq!(snapshot.at_rest_before, snapshot.at_rest_after);
    assert!(!snapshot.trimmed);
    assert_eq!(
        snapshot.wal_before, 0,
        "the WAL is drained after the checkpoint"
    );
}

#[test]
fn the_documented_production_thresholds_are_256mb_2x_64mb() {
    let config = WalValveConfig::default();
    assert_eq!(config.soft_threshold_bytes, 256 * 1024 * 1024);
    assert_eq!(config.hard_multiplier, 2);
    assert_eq!(config.at_rest_target_bytes, 64 * 1024 * 1024);
    assert_eq!(config.hard_threshold_bytes(), 512 * 1024 * 1024);
    let valve = WalValve::with_defaults();
    assert_eq!(valve.state(), ValveState::Nominal);
}

#[test]
fn the_valve_tick_runs_the_checkpoint_it_schedules() {
    let (store, _dir) = open_store();
    let sc = scope();
    let mut valve = WalValve::new(small_config());
    // Enough writes to push the WAL past the small soft threshold.
    for index in 0..200 {
        store
            .put_cas(
                &sc,
                &format!("k{index}"),
                serde_json::json!({ "blob": "x".repeat(2048) }),
                None,
            )
            .unwrap();
    }
    assert!(
        store.wal_size() > small_config().soft_threshold_bytes,
        "the test needs a WAL above the soft threshold"
    );

    // The tick observes, sees SoftThrottle, checkpoints, and reports Nominal.
    let decision = store.wal_valve_tick_with(&mut valve).expect("tick");
    assert_eq!(decision.state, ValveState::Nominal, "{decision:?}");
    assert!(decision.allow_write);
    assert!(
        store.wal_size() < small_config().soft_threshold_bytes,
        "the scheduled checkpoint drained the WAL"
    );
}
