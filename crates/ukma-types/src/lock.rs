//! What a poisoned lock means in this workspace (OP-A1).
//!
//! Rust poisons a [`Mutex`] when a thread panics while holding it. The default
//! reaction — writing `expect` (or `unwrap`) on the guard the lock returns —
//! turns that one panic into a *permanent* outage: every later caller panics
//! too, so the whole domain stops answering. That happened here once (a single
//! malformed string in `code.list_routes` panicked while the domain mutex was
//! held; afterwards every `code.*` call panicked, while the lock-free `health`
//! endpoint stayed green).
//!
//! This module is the one place that decides what a poisoned lock means:
//!
//! - **recover** the guard (`PoisonError::into_inner`) instead of refusing it;
//! - **count** the recovery in a process-wide counter so it is never silent
//!   (ADR-022 / INV-06: a degraded state is reported, not hidden);
//! - **clear** the poison afterwards, so the *next* caller takes a healthy lock
//!   and the incident is counted once rather than on every future call.
//!
//! Why recovering is acceptable here: every critical section in this workspace
//! is a single map/vector/struct assignment or a single push/remove, so the
//! worst case after a panic is "this one write did not happen", not a broken
//! cross-field invariant. If a future critical section *does* carry a
//! multi-field invariant, it must use a transactional update or validate its
//! state on entry — do not relax this helper, and do not add a second policy.
//!
//! Callers that must not block (a probe, a metrics read) use
//! [`try_lock_recover`], which reports contention as `None` and still recovers
//! a poisoned lock.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, TryLockError};

/// The operator-facing text for a recovered lock. A host may surface it (a
/// response warning, a log line, a health field) — the recovery is counted so
/// it can never pass unobserved.
pub const POISON_RECOVERED: &str =
    "a lock was recovered after a panic in an earlier holder; that write may not have landed";

static POISON_RECOVERED_COUNT: AtomicU64 = AtomicU64::new(0);

/// Take the lock, recovering the guard when an earlier holder panicked.
///
/// A healthy lock behaves exactly like [`Mutex::lock`] without the `Result`.
/// A poisoned lock is recovered, counted (see [`poison_recovered_count`]) and
/// cleared, so only the first caller after the panic sees the recovery.
pub fn lock_recover<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => {
            POISON_RECOVERED_COUNT.fetch_add(1, Ordering::Relaxed);
            let guard = poisoned.into_inner();
            // The incident is counted and the lock is healthy again: without
            // this, every later caller would re-enter the recovery path.
            mutex.clear_poison();
            guard
        }
    }
}

/// Non-blocking [`lock_recover`]: `None` when another thread holds the lock.
///
/// A poisoned lock is still recovered (and counted) — poisoning is not
/// "busy", so it must never be reported as contention.
pub fn try_lock_recover<T>(mutex: &Mutex<T>) -> Option<MutexGuard<'_, T>> {
    match mutex.try_lock() {
        Ok(guard) => Some(guard),
        Err(TryLockError::Poisoned(poisoned)) => {
            POISON_RECOVERED_COUNT.fetch_add(1, Ordering::Relaxed);
            let guard = poisoned.into_inner();
            mutex.clear_poison();
            Some(guard)
        }
        Err(TryLockError::WouldBlock) => None,
    }
}

/// How many times a poisoned lock has been recovered in this process.
///
/// The counter is process-wide and monotonic: a host can snapshot it per
/// request, per health probe or per dispatch and report the delta.
pub fn poison_recovered_count() -> u64 {
    POISON_RECOVERED_COUNT.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::sync::Arc;
    use std::time::Duration;

    /// The counter is process-wide, so the tests that assert on it must not
    /// overlap (the test harness runs them on several threads by default).
    static SERIAL: Mutex<()> = Mutex::new(());

    fn serial() -> MutexGuard<'static, ()> {
        SERIAL
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Poison `mutex` by panicking while holding it.
    fn poison(mutex: &Arc<Mutex<u32>>) {
        let held = Arc::clone(mutex);
        let panicked = std::thread::spawn(move || {
            let _guard = held.lock().expect("first lock");
            panic!("poison the mutex on purpose");
        })
        .join();
        assert!(panicked.is_err(), "the holder must have panicked");
        assert!(mutex.is_poisoned(), "the mutex must be poisoned now");
    }

    /// Positive: a healthy lock is taken with no recovery, no count, no clear.
    #[test]
    fn a_healthy_lock_is_taken_without_counting() {
        let _serial = serial();
        let mutex = Mutex::new(0u32);
        let before = poison_recovered_count();
        {
            let mut guard = lock_recover(&mutex);
            *guard = 41;
        }
        assert_eq!(poison_recovered_count(), before, "no recovery happened");
        assert_eq!(*lock_recover(&mutex), 41, "the write landed");
    }

    /// Negative + failure path: a poisoned lock is recovered, counted once, and
    /// the next caller takes a *healthy* lock (the poison was cleared).
    #[test]
    fn a_poisoned_lock_is_recovered_counted_once_and_cleared() {
        let _serial = serial();
        let mutex = Arc::new(Mutex::new(7u32));
        poison(&mutex);
        let before = poison_recovered_count();

        {
            let mut guard = lock_recover(&mutex);
            assert_eq!(
                *guard, 7,
                "the value written before the panic is still readable"
            );
            *guard = 8;
        }
        assert_eq!(
            poison_recovered_count(),
            before + 1,
            "the recovery is counted exactly once"
        );
        assert!(
            !mutex.is_poisoned(),
            "the recovery cleared the poison, so later callers are unaffected"
        );
        // A second caller: a plain `lock()` succeeds and nothing is counted.
        assert_eq!(*mutex.lock().expect("healthy lock"), 8);
        assert_eq!(poison_recovered_count(), before + 1);
    }

    /// Contention vs poisoning: `try_lock_recover` returns `None` when another
    /// thread holds the lock, and still recovers a poisoned one.
    #[test]
    fn try_lock_recover_reports_contention_and_recovers_poison() {
        let _serial = serial();
        let mutex = Arc::new(Mutex::new(0u32));

        // Contention: another thread holds the lock until we let it go.
        let held = Arc::clone(&mutex);
        let (locked_tx, locked_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let holder = std::thread::spawn(move || {
            let _guard = held.lock().expect("holder lock");
            locked_tx.send(()).expect("signal held");
            let _ = release_rx.recv_timeout(Duration::from_secs(5));
        });
        locked_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("held");
        assert!(
            try_lock_recover(&mutex).is_none(),
            "a held lock is contention, not poisoning"
        );
        release_tx.send(()).expect("release");
        holder.join().expect("holder thread");

        // Poisoning: reported as a recovery, never as contention.
        poison(&mutex);
        let before = poison_recovered_count();
        let guard = try_lock_recover(&mutex).expect("a poisoned lock is recovered");
        drop(guard);
        assert_eq!(poison_recovered_count(), before + 1);
        assert!(!mutex.is_poisoned(), "cleared like the blocking variant");
    }

    /// Concurrency: many threads taking one lock never recover a healthy lock,
    /// and every write of the last writer is observable afterwards.
    #[test]
    fn concurrent_holders_never_trigger_a_recovery() {
        let _serial = serial();
        let mutex = Arc::new(Mutex::new(0u32));
        let before = poison_recovered_count();
        let mut threads = Vec::new();
        for _ in 0..8 {
            let held = Arc::clone(&mutex);
            threads.push(std::thread::spawn(move || {
                for _ in 0..100 {
                    let mut guard = lock_recover(&held);
                    *guard += 1;
                }
            }));
        }
        for thread in threads {
            thread.join().expect("worker thread");
        }
        assert_eq!(
            poison_recovered_count(),
            before,
            "a healthy lock must never be counted as recovered"
        );
        assert_eq!(*lock_recover(&mutex), 800, "every increment landed");
    }
}
