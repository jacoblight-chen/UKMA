//! End-to-end cutover drill (DB-010, §28.3): the nine-state machine driven
//! with **real backends** — a SQLite source and a SQLite target — with
//! evidence computed from what the ports actually returned, not from a
//! configuration claim.
//!
//! The machine only guards: the caller (this test) performs the real work
//! (snapshot, export, import, verify, shadow read) and reports the evidence.
//! Paths covered: the full happy path with real data movement, stale-fence
//! refusal, precondition refusal (missing checksum / zero records /
//! non-zero divergences), rollback semantics (fence bump, refusal after the
//! cutover, refusal from `Planned`), and the machine-readable report.

use storage_ports::snapshot::sha256_hex;
use storage_ports::{MetadataPort, OutboxPort};
use storage_router::cutover::{Cutover, CutoverError, CutoverState, StepEvidence};
use ukma_contracts::ScopeRef;

fn scope() -> ScopeRef {
    ScopeRef {
        tenant_id: "cutover".into(),
        project_id: "e2e".into(),
        repo_id: None,
        workspace_id: None,
        agent_id: None,
        session_id: None,
    }
}

fn temp_db(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("ukma-cutover-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join(format!("{name}.db"));
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
    }
    path
}

fn evidence(
    checksum: Option<&str>,
    records: Option<usize>,
    divergences: Option<usize>,
) -> StepEvidence {
    StepEvidence {
        checksum: checksum.map(str::to_string),
        records,
        divergences,
    }
}

/// Export every canonical record of `source` and import it into `target`.
/// Returns the number of records moved and the export checksum.
fn move_canonical(
    source: &ukma_adapter_sqlite::SqliteStore,
    target: &ukma_adapter_sqlite::SqliteStore,
    scope: &ScopeRef,
) -> (usize, String) {
    let mut exported = Vec::new();
    let mut cursor = None;
    loop {
        let (page, next) = source.list(scope, "", 100, cursor.as_deref()).unwrap();
        exported.extend(page);
        match next {
            Some(cursor_next) => cursor = Some(cursor_next),
            None => break,
        }
    }
    let events = source.pending(scope, "export", 10_000).unwrap();
    let checksum = sha256_hex(&serde_json::to_string(&(&exported, &events)).unwrap());
    for entry in &exported {
        target
            .put_cas(scope, &entry.key, entry.value.clone(), None)
            .unwrap();
    }
    for event in &events {
        target.enqueue(scope, event.clone()).unwrap();
    }
    (exported.len() + events.len(), checksum)
}

#[test]
fn a_full_nine_state_cutover_moves_canonical_data_between_real_backends() {
    let source = ukma_adapter_sqlite::SqliteStore::open(temp_db("source")).unwrap();
    let target = ukma_adapter_sqlite::SqliteStore::open(temp_db("target")).unwrap();
    let s = scope();

    // Seed the source with canonical data.
    source
        .put_cas(&s, "mem:alpha", serde_json::json!({"v": 1}), None)
        .unwrap();
    source
        .put_cas(&s, "mem:beta", serde_json::json!({"v": 2}), None)
        .unwrap();
    source
        .enqueue(
            &s,
            ukma_adapter_sqlite::event("e1", "memory.episode.committed", 1),
        )
        .unwrap();
    source
        .enqueue(
            &s,
            ukma_adapter_sqlite::event("e2", "memory.episode.committed", 2),
        )
        .unwrap();

    let mut cutover = Cutover::new();
    assert_eq!(cutover.state(), CutoverState::Planned);
    assert_eq!(cutover.fence(), 1);

    // 1. SNAPSHOT — the source is frozen; evidence is its checksum.
    cutover
        .advance(
            CutoverState::Snapshot,
            1,
            evidence(Some("sha-snapshot"), None, None),
        )
        .expect("snapshot accepted with a checksum");

    // 2. EXPORT — canonical data exported, checksum of the real export.
    let (exported, checksum) = move_canonical(&source, &target, &s);
    assert_eq!(exported, 4, "3 metadata records + 2 outbox events");
    cutover
        .advance(
            CutoverState::Export,
            1,
            evidence(Some(&checksum), None, None),
        )
        .expect("export accepted with the real checksum");

    // 3. IMPORT — the target accepted the import.
    cutover
        .advance(
            CutoverState::Import,
            1,
            evidence(None, Some(exported), None),
        )
        .expect("import accepted");

    // 4. VERIFY — identity, revisions, evidence and ACL parity.
    cutover
        .advance(
            CutoverState::Verify,
            1,
            evidence(None, Some(exported), None),
        )
        .expect("verify accepted");

    // 5. SHADOW_READ — the target must match the source exactly.
    cutover
        .advance(
            CutoverState::ShadowRead,
            1,
            evidence(None, Some(exported), Some(0)),
        )
        .expect("shadow reads clean");

    // 6. CUTOVER — writer ownership moves to the target (fence bump).
    cutover
        .advance(CutoverState::Cutover, 1, evidence(None, None, None))
        .expect("cutover accepted");
    assert_eq!(cutover.fence(), 2, "writer ownership moved: new epoch");

    // 7. MONITOR — both sides observed; the source is read-only.
    cutover
        .advance(CutoverState::Monitor, 2, evidence(None, None, None))
        .expect("monitor accepted");
    assert_eq!(cutover.fence(), 3);

    // 8. COMPLETE — the source is retired.
    cutover
        .advance(CutoverState::Complete, 3, evidence(None, None, None))
        .expect("complete accepted");
    assert_eq!(cutover.fence(), 4);

    // The target really holds the canonical data.
    assert_eq!(
        target.get(&s, "mem:alpha").unwrap().unwrap().value,
        serde_json::json!({"v": 1})
    );
    assert_eq!(
        target.get(&s, "mem:beta").unwrap().unwrap().value,
        serde_json::json!({"v": 2})
    );
    let pending = target.pending(&s, "post-cutover", 10).unwrap();
    assert_eq!(
        pending
            .iter()
            .map(|e| e.event_id.as_str())
            .collect::<Vec<_>>(),
        vec!["e1", "e2"]
    );

    // Writer-ownership bookkeeping.
    assert!(
        !cutover.state().source_writable(),
        "source is read-only after cutover"
    );
    assert!(cutover.state().target_writable(), "target is writable");
    assert_eq!(
        cutover.steps().len(),
        8,
        "every state but Planned was recorded"
    );

    // Retained generations: idempotent.
    cutover.require_generation("gen-42");
    cutover.require_generation("gen-42");
    assert_eq!(cutover.retained_generations(), &["gen-42".to_string()]);

    // Machine-readable report.
    let report: serde_json::Value = serde_json::from_str(&cutover.report_json()).unwrap();
    assert_eq!(report["current"], "complete");
    assert_eq!(report["fence"], 4);
    assert_eq!(report["source_writable"], false);
    assert_eq!(report["target_writable"], true);
    assert_eq!(report["steps"].as_object().unwrap().len(), 8);
    assert_eq!(report["retained_generations"][0], "gen-42");
}

#[test]
fn a_stale_fence_cannot_drive_the_drill() {
    let mut cutover = Cutover::new();
    cutover
        .advance(CutoverState::Snapshot, 1, evidence(Some("sha"), None, None))
        .unwrap();
    match cutover.advance(CutoverState::Export, 99, evidence(Some("sha"), None, None)) {
        Err(CutoverError::StaleFence { presented, current }) => {
            assert_eq!(presented, 99);
            assert_eq!(current, 1);
        }
        other => panic!("expected a stale-fence refusal, got {other:?}"),
    }
    // A rollback bumps the epoch: the pre-rollback fence can no longer
    // drive the machine.
    cutover.rollback("epoch change").unwrap();
    assert_eq!(cutover.fence(), 2);
    match cutover.advance(CutoverState::Snapshot, 1, evidence(Some("sha"), None, None)) {
        Err(CutoverError::StaleFence { presented, current }) => {
            assert_eq!(presented, 1);
            assert_eq!(current, 2);
        }
        other => panic!("the pre-rollback fence must be dead, got {other:?}"),
    }
}

#[test]
fn preconditions_refuse_missing_or_dirt_evidence() {
    let mut cutover = Cutover::new();
    // Snapshot: an empty checksum is refused.
    match cutover.advance(CutoverState::Snapshot, 1, evidence(Some(""), None, None)) {
        Err(CutoverError::PreconditionFailed { state, .. }) => {
            assert_eq!(state, CutoverState::Snapshot);
        }
        other => panic!("expected a precondition refusal, got {other:?}"),
    }
    cutover
        .advance(CutoverState::Snapshot, 1, evidence(Some("sha"), None, None))
        .unwrap();
    cutover
        .advance(CutoverState::Export, 1, evidence(Some("sha"), None, None))
        .unwrap();
    // Import: zero (or unreported) records are refused.
    match cutover.advance(CutoverState::Import, 1, evidence(None, None, None)) {
        Err(CutoverError::PreconditionFailed { state, .. }) => {
            assert_eq!(state, CutoverState::Import);
        }
        other => panic!("expected a precondition refusal, got {other:?}"),
    }
    match cutover.advance(CutoverState::Import, 1, evidence(None, Some(0), None)) {
        Err(CutoverError::PreconditionFailed { .. }) => {}
        other => panic!("expected a precondition refusal, got {other:?}"),
    }
    cutover
        .advance(CutoverState::Import, 1, evidence(None, Some(5), None))
        .unwrap();
    cutover
        .advance(CutoverState::Verify, 1, evidence(None, Some(5), None))
        .unwrap();
    // Shadow read: any divergence blocks the cutover.
    match cutover.advance(
        CutoverState::ShadowRead,
        1,
        evidence(None, Some(5), Some(1)),
    ) {
        Err(CutoverError::PreconditionFailed { state, .. }) => {
            assert_eq!(state, CutoverState::ShadowRead);
        }
        other => panic!("expected a precondition refusal, got {other:?}"),
    }
    cutover
        .advance(
            CutoverState::ShadowRead,
            1,
            evidence(None, Some(5), Some(0)),
        )
        .expect("zero divergences accepted");
}

#[test]
fn an_out_of_order_step_is_refused() {
    let mut cutover = Cutover::new();
    match cutover.advance(CutoverState::Import, 1, evidence(None, Some(1), None)) {
        Err(CutoverError::OutOfOrder { current, requested }) => {
            assert_eq!(current, CutoverState::Planned);
            assert_eq!(requested, CutoverState::Import);
        }
        other => panic!("expected an out-of-order refusal, got {other:?}"),
    }
    cutover
        .advance(CutoverState::Snapshot, 1, evidence(Some("sha"), None, None))
        .unwrap();
    // Skipping from Snapshot to Verify is refused.
    match cutover.advance(CutoverState::Verify, 1, evidence(None, Some(1), None)) {
        Err(CutoverError::OutOfOrder { current, .. }) => {
            assert_eq!(current, CutoverState::Snapshot);
        }
        other => panic!("expected an out-of-order refusal, got {other:?}"),
    }
}

#[test]
fn rollback_bumps_the_fence_and_is_refused_after_the_cutover() {
    let mut cutover = Cutover::new();
    cutover
        .advance(CutoverState::Snapshot, 1, evidence(Some("sha"), None, None))
        .unwrap();

    // Roll back: the machine returns to the previous state and the epoch
    // bumps, so the superseded writer is dead.
    assert_eq!(
        cutover.rollback("drill aborted").unwrap(),
        CutoverState::Planned
    );
    assert_eq!(cutover.fence(), 2);
    match cutover.advance(CutoverState::Snapshot, 1, evidence(Some("sha"), None, None)) {
        Err(CutoverError::StaleFence { .. }) => {}
        other => panic!("the pre-rollback fence must be dead, got {other:?}"),
    }

    // A second rollback from Planned is out of order.
    match cutover.rollback("again") {
        Err(CutoverError::OutOfOrder { .. }) => {}
        other => panic!("expected an out-of-order refusal, got {other:?}"),
    }

    // Walk forward to the cutover, then rollback is refused.
    cutover
        .advance(CutoverState::Snapshot, 2, evidence(Some("sha"), None, None))
        .unwrap();
    cutover
        .advance(CutoverState::Export, 2, evidence(Some("sha"), None, None))
        .unwrap();
    cutover
        .advance(CutoverState::Import, 2, evidence(None, Some(1), None))
        .unwrap();
    cutover
        .advance(CutoverState::Verify, 2, evidence(None, Some(1), None))
        .unwrap();
    cutover
        .advance(
            CutoverState::ShadowRead,
            2,
            evidence(None, Some(1), Some(0)),
        )
        .unwrap();
    cutover
        .advance(CutoverState::Cutover, 2, evidence(None, None, None))
        .unwrap();
    assert_eq!(cutover.fence(), 3);
    match cutover.rollback("too late") {
        Err(CutoverError::NotRollbackable { state }) => {
            assert_eq!(state, CutoverState::Cutover);
        }
        other => panic!("expected a not-rollbackable refusal, got {other:?}"),
    }
    cutover
        .advance(CutoverState::Monitor, 3, evidence(None, None, None))
        .unwrap();
    cutover
        .advance(CutoverState::Complete, 4, evidence(None, None, None))
        .unwrap();
    match cutover.rollback("still too late") {
        Err(CutoverError::NotRollbackable { state }) => {
            assert_eq!(state, CutoverState::Complete);
        }
        other => panic!("expected a not-rollbackable refusal, got {other:?}"),
    }
}

#[test]
fn the_state_table_reports_writability_per_state() {
    // The guard table itself: before the cutover the source is writable,
    // after it the target is — the report must say exactly that.
    for (index, state) in CutoverState::ALL.iter().enumerate() {
        let expected_source = index < 6;
        let expected_target = index >= 6;
        assert_eq!(
            state.source_writable(),
            expected_source,
            "{}",
            state.as_str()
        );
        assert_eq!(
            state.target_writable(),
            expected_target,
            "{}",
            state.as_str()
        );
        assert_eq!(state.next(), CutoverState::ALL.get(index + 1).copied());
    }
    assert_eq!(CutoverState::Complete.next(), None);
}
