//! The shared daemon's multi-project policy (plan W-3.19; ADR-INT-012 / §3.1).
//!
//! Three pure, deterministic mechanisms (time is an explicit `u64` seconds
//! parameter — no clock, no filesystem):
//!
//! 1. **`ProjectLru`** — the multi-project warm cache: at most
//!    [`MAX_CACHED_PROJECTS`] (8) projects, each evicted after
//!    [`PROJECT_IDLE_SECS`] (600 = 10 min) without activity.
//! 2. **`WriterLock`** — the hardened single-writer lock: an O_EXCL acquire
//!    (a second writer is refused while the lock exists), a PPID watchdog
//!    (the holder's parent process is gone → the lock becomes `Stale`), and
//!    a writer handover (only from `Stale`, and only when both the
//!    challenge and the identity proofs pass).
//! 3. **`EngineMode`** — the read-only fallback: a client that cannot acquire
//!    the writer lock, or whose writer is busy, degrades to the read-only
//!    engine.
//!
//! The existing per-project daemon (`super::daemon`) keeps its handle-file +
//! listener-bind lock; these are the policies the shared (multi-project)
//! daemon upgrade adds on top. Nothing here talks to a database or changes
//! the wire-level API (ADR-021).

/// The shared daemon's warm cache holds at most 8 projects.
pub const MAX_CACHED_PROJECTS: usize = 8;
/// A cached project is evicted after 10 min (600 s) without activity.
pub const PROJECT_IDLE_SECS: u64 = 600;

/// A multi-project warm cache with LRU ordering and idle eviction.
#[derive(Debug, Clone, Default)]
pub struct ProjectLru {
    /// `(project id, last access second)` — front = coldest (LRU),
    /// back = hottest (MRU).
    entries: Vec<(String, u64)>,
}

impl ProjectLru {
    /// An empty cache.
    pub fn new() -> Self {
        Self::default()
    }

    /// The number of cached projects.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the cache is empty.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Record an access to `project` at second `now`: insert it, or move it
    /// to the hot end (LRU semantics — any access refreshes recency).
    pub fn touch(&mut self, project: impl Into<String>, now: u64) {
        let id = project.into();
        self.entries.retain(|(p, _)| p != &id);
        self.entries.push((id, now));
    }

    /// The last access second of `project`, if cached (refreshes recency).
    pub fn get(&mut self, project: &str, now: u64) -> Option<u64> {
        if self.entries.iter().any(|(p, _)| p == project) {
            self.touch(project, now);
            Some(now)
        } else {
            None
        }
    }

    /// One policy tick at second `now`: evict idle projects (no access for
    /// [`PROJECT_IDLE_SECS`]) first, then enforce the
    /// [`MAX_CACHED_PROJECTS`] capacity from the coldest end. Returns the
    /// evicted project ids, idle evictions first.
    pub fn tick(&mut self, now: u64) -> Vec<String> {
        let mut evicted: Vec<String> = Vec::new();
        let mut kept: Vec<(String, u64)> = Vec::new();
        for (id, last) in self.entries.drain(..) {
            // Saturating: a backwards clock never looks idle.
            if now.saturating_sub(last) >= PROJECT_IDLE_SECS {
                evicted.push(id);
            } else {
                kept.push((id, last));
            }
        }
        while kept.len() > MAX_CACHED_PROJECTS {
            let (id, _) = kept.remove(0);
            evicted.push(id);
        }
        self.entries = kept;
        evicted
    }
}

/// The state of the hardened single-writer lock.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum LockState {
    /// No writer: the lock file does not exist.
    #[default]
    Free,
    /// `holder` holds the lock (O_EXCL created it).
    Held {
        /// The holder id.
        holder: String,
    },
    /// The PPID watchdog proved `holder`'s parent is gone: the lock is
    /// reclaimable by a handover.
    Stale {
        /// The dead holder id.
        holder: String,
    },
}

/// The outcome of an O_EXCL acquire.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AcquireResult {
    /// The candidate created the lock and became the holder.
    Acquired,
    /// The lock already exists: a second writer is refused.
    RefusedHeld,
}

/// The outcome of a writer handover.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandoverResult {
    /// The candidate took over the lock.
    Transferred,
    /// The lock is not stale (free, or the holder is still alive): refused.
    NotStale,
    /// The challenge (token exchange) failed.
    ChallengeFailed,
    /// The identity proof failed.
    IdentityFailed,
}

/// The client engine mode after the writer-lock attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineMode {
    /// The shared read/write engine: the lock is ours and the writer is free.
    Shared,
    /// The read-only fallback engine: the lock is held by another writer, or
    /// the writer is busy.
    ReadOnly,
}

/// The hardened single-writer lock state machine.
#[derive(Debug, Clone, Default)]
pub struct WriterLock {
    state: LockState,
}

impl WriterLock {
    /// A free lock (no lock file).
    pub fn new() -> Self {
        Self {
            state: LockState::Free,
        }
    }

    /// The current state.
    pub fn state(&self) -> &LockState {
        &self.state
    }

    /// An O_EXCL acquire: succeeds only while free (an
    /// `open(O_CREAT | O_EXCL)` fails when the file exists).
    pub fn try_acquire(&mut self, candidate: &str) -> AcquireResult {
        match self.state {
            LockState::Free => {
                self.state = LockState::Held {
                    holder: candidate.to_string(),
                };
                AcquireResult::Acquired
            }
            LockState::Held { .. } | LockState::Stale { .. } => AcquireResult::RefusedHeld,
        }
    }

    /// The PPID watchdog: when the holder's parent process is gone
    /// (`holder_alive == false`), a held lock becomes `Stale` (reclaimable);
    /// a free lock is untouched.
    pub fn watchdog(&mut self, holder_alive: bool) {
        if !holder_alive {
            let current = std::mem::replace(&mut self.state, LockState::Free);
            self.state = match current {
                LockState::Held { holder } => LockState::Stale { holder },
                other => other,
            };
        }
    }

    /// A writer handover: allowed only from `Stale` (the watchdog proved the
    /// holder dead), and only when both the challenge and the identity
    /// proofs pass. The candidate becomes the new holder.
    pub fn handover(
        &mut self,
        candidate: &str,
        challenge_ok: bool,
        identity_ok: bool,
    ) -> HandoverResult {
        if !matches!(self.state, LockState::Stale { .. }) {
            return HandoverResult::NotStale;
        }
        if !challenge_ok {
            return HandoverResult::ChallengeFailed;
        }
        if !identity_ok {
            return HandoverResult::IdentityFailed;
        }
        self.state = LockState::Held {
            holder: candidate.to_string(),
        };
        HandoverResult::Transferred
    }
}

/// Decide the client engine mode: an unacquired lock (another writer holds
/// it) or a busy writer degrades the client to the read-only engine.
pub fn fallback_decision(acquired: AcquireResult, writer_busy: bool) -> EngineMode {
    if acquired == AcquireResult::Acquired && !writer_busy {
        EngineMode::Shared
    } else {
        EngineMode::ReadOnly
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lru_bound_and_idle_constants_are_the_plan_values() {
        assert_eq!(MAX_CACHED_PROJECTS, 8);
        assert_eq!(PROJECT_IDLE_SECS, 600);
    }

    #[test]
    fn touch_updates_recency_and_inserts_new_projects() {
        let mut lru = ProjectLru::new();
        lru.touch("a", 0);
        lru.touch("b", 1);
        lru.touch("a", 2); // `a` becomes the hot end
        assert_eq!(lru.len(), 2);
        // Capacity pressure evicts the coldest first: `b`.
        lru.touch("c", 3);
        lru.touch("d", 4);
        lru.touch("e", 5);
        lru.touch("f", 6);
        lru.touch("g", 7);
        lru.touch("h", 8);
        assert_eq!(lru.tick(9), Vec::<String>::new(), "8 projects: no eviction");
        lru.touch("i", 10); // the 9th project
        let evicted = lru.tick(11);
        assert_eq!(evicted, vec!["b".to_string()]);
        assert_eq!(lru.len(), 8);
    }

    #[test]
    fn an_idle_project_is_evicted_after_ten_minutes() {
        let mut lru = ProjectLru::new();
        lru.touch("a", 0);
        // 599 s: still warm.
        assert_eq!(lru.tick(599), Vec::<String>::new());
        // 600 s: exactly one idle window: evicted.
        assert_eq!(lru.tick(600), vec!["a".to_string()]);
        // A backwards clock never looks idle.
        lru.touch("a", 100);
        assert_eq!(lru.tick(50), Vec::<String>::new());
    }

    #[test]
    fn a_second_writer_is_refused_while_the_lock_is_held() {
        let mut lock = WriterLock::new();
        assert_eq!(lock.try_acquire("w1"), AcquireResult::Acquired);
        assert_eq!(lock.try_acquire("w2"), AcquireResult::RefusedHeld);
        // The watchdog with a live holder changes nothing.
        lock.watchdog(true);
        assert_eq!(
            lock.state(),
            &LockState::Held {
                holder: "w1".to_string()
            }
        );
        // The watchdog with a dead holder makes the lock stale.
        lock.watchdog(false);
        assert_eq!(
            lock.state(),
            &LockState::Stale {
                holder: "w1".to_string()
            }
        );
        // Even a stale lock is not a plain acquire (handover only).
        assert_eq!(lock.try_acquire("w2"), AcquireResult::RefusedHeld);
    }

    #[test]
    fn handover_requires_the_stale_state_and_both_proofs() {
        let mut lock = WriterLock::new();
        lock.try_acquire("w1");
        // Not stale: refused, whatever the proofs say.
        assert_eq!(lock.handover("w2", true, true), HandoverResult::NotStale);
        lock.watchdog(false);
        assert_eq!(
            lock.handover("w2", false, true),
            HandoverResult::ChallengeFailed
        );
        assert_eq!(
            lock.handover("w2", true, false),
            HandoverResult::IdentityFailed
        );
        assert_eq!(lock.handover("w2", true, true), HandoverResult::Transferred);
        assert_eq!(
            lock.state(),
            &LockState::Held {
                holder: "w2".to_string()
            }
        );
    }

    #[test]
    fn the_read_only_fallback_triggers_on_a_refused_or_busy_writer() {
        assert_eq!(
            fallback_decision(AcquireResult::Acquired, false),
            EngineMode::Shared
        );
        assert_eq!(
            fallback_decision(AcquireResult::Acquired, true),
            EngineMode::ReadOnly
        );
        assert_eq!(
            fallback_decision(AcquireResult::RefusedHeld, false),
            EngineMode::ReadOnly
        );
        assert_eq!(
            fallback_decision(AcquireResult::RefusedHeld, true),
            EngineMode::ReadOnly
        );
    }
}
