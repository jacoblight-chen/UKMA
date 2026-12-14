//! W-3.19 acceptance — shared daemon multi-project policy: the LRU golden
//! (eviction beyond 8 projects + 10 min idle), the dual-writer refusal
//! (O_EXCL + handover proofs), and the read-only fallback.

use ukma_cli::setup::daemon_lru::{
    fallback_decision, AcquireResult, EngineMode, HandoverResult, LockState, ProjectLru,
    WriterLock, MAX_CACHED_PROJECTS, PROJECT_IDLE_SECS,
};

#[test]
fn the_lru_evicts_beyond_eight_projects() {
    // The plan values: 8 projects, 10 min idle.
    assert_eq!(MAX_CACHED_PROJECTS, 8);
    assert_eq!(PROJECT_IDLE_SECS, 600);
    let mut lru = ProjectLru::new();
    // 9 distinct projects (all touched recently, none idle).
    for i in 0..9 {
        lru.touch(format!("p{i}"), i as u64);
    }
    assert_eq!(lru.len(), 9, "the 9th project is held until the tick");
    // The tick enforces the capacity from the coldest end: `p0` goes.
    let evicted = lru.tick(100);
    assert_eq!(evicted, vec!["p0".to_string()]);
    assert_eq!(lru.len(), 8);
    // A re-touched project is the hot end and survives the next overflow.
    lru.touch("p1", 200);
    lru.touch("p9", 300);
    assert_eq!(
        lru.tick(400),
        vec!["p2".to_string()],
        "p1 was re-touched, so the coldest is p2"
    );
}

#[test]
fn an_idle_project_is_evicted_after_ten_minutes() {
    let mut lru = ProjectLru::new();
    lru.touch("a", 0);
    // 599 s: still warm.
    assert_eq!(lru.tick(599), Vec::<String>::new());
    // 600 s: exactly one idle window: evicted.
    assert_eq!(lru.tick(600), vec!["a".to_string()]);
    assert!(lru.is_empty());
}

#[test]
fn a_second_writer_is_refused_and_handover_requires_the_proofs() {
    let mut lock = WriterLock::new();
    // O_EXCL: the first writer creates the lock.
    assert_eq!(lock.try_acquire("w1"), AcquireResult::Acquired);
    // Dual-writer refusal: the second writer cannot acquire.
    assert_eq!(lock.try_acquire("w2"), AcquireResult::RefusedHeld);
    // A handover while the holder is alive is refused.
    assert_eq!(lock.handover("w2", true, true), HandoverResult::NotStale);
    // The PPID watchdog proves the holder dead: the lock is stale.
    lock.watchdog(false);
    assert_eq!(
        lock.state(),
        &LockState::Stale {
            holder: "w1".to_string()
        }
    );
    // Without both proofs the handover is still refused.
    assert_eq!(
        lock.handover("w2", false, true),
        HandoverResult::ChallengeFailed
    );
    assert_eq!(
        lock.handover("w2", true, false),
        HandoverResult::IdentityFailed
    );
    // With both proofs the candidate takes over.
    assert_eq!(lock.handover("w2", true, true), HandoverResult::Transferred);
    assert_eq!(
        lock.state(),
        &LockState::Held {
            holder: "w2".to_string()
        }
    );
    // ...and the next third writer is refused again.
    assert_eq!(lock.try_acquire("w3"), AcquireResult::RefusedHeld);
}

#[test]
fn a_refused_or_busy_writer_degrades_to_read_only() {
    // Acquired and idle: the shared read/write engine.
    assert_eq!(
        fallback_decision(AcquireResult::Acquired, false),
        EngineMode::Shared
    );
    // Acquired but busy: read-only fallback.
    assert_eq!(
        fallback_decision(AcquireResult::Acquired, true),
        EngineMode::ReadOnly
    );
    // Refused (another writer holds the lock): read-only fallback.
    assert_eq!(
        fallback_decision(AcquireResult::RefusedHeld, false),
        EngineMode::ReadOnly
    );
    assert_eq!(
        fallback_decision(AcquireResult::RefusedHeld, true),
        EngineMode::ReadOnly
    );
}
