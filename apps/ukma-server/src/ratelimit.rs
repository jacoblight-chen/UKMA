//! Per-principal request budget (M9-S17).
//!
//! A token bucket per principal, refilled at a fixed rate. The properties that
//! matter for a server:
//!
//! - **bounded memory.** The bucket map is capped and evicted oldest-first, so a
//!   client that sends a million distinct principal headers cannot grow it without
//!   limit;
//! - **no lock held across a request.** The decision is taken under the lock and
//!   the request runs outside it;
//! - **a stated retry delay.** A refusal says how long to wait, because a 429
//!   without `retry-after` just invites a hot loop.

use std::collections::BTreeMap;
use std::sync::Mutex;

/// Retry delay advertised on a refusal, in seconds.
pub const RETRY_AFTER_SECONDS: u64 = 1;

/// Largest number of principals the limiter will track.
///
/// Beyond this the least-recently-seen principal is forgotten rather than refused:
/// the limiter protects the server from one noisy client, it is not an identity
/// store.
pub const MAX_TRACKED_PRINCIPALS: usize = 4_096;

/// What the limiter decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RateDecision {
    /// Whether the request may proceed.
    pub allowed: bool,
    /// Tokens left after the decision.
    pub remaining: u32,
}

impl RateDecision {
    /// Whether the refusal should advertise a retry delay.
    pub fn retry_after(&self) -> Option<u64> {
        if self.allowed {
            None
        } else {
            Some(RETRY_AFTER_SECONDS)
        }
    }
}

#[derive(Debug, Clone)]
struct Bucket {
    tokens: f64,
    last_refill: i64,
}

/// A token bucket per principal.
#[derive(Debug)]
pub struct RateLimiter {
    capacity: f64,
    /// Tokens added per second.
    refill_per_second: f64,
    buckets: Mutex<BTreeMap<String, Bucket>>,
}

impl RateLimiter {
    /// A limiter allowing `capacity` burst requests and `refill_per_second`
    /// sustained.
    pub fn new(capacity: u32, refill_per_second: f64) -> Self {
        Self {
            capacity: capacity.max(1) as f64,
            refill_per_second: refill_per_second.max(0.0),
            buckets: Mutex::new(BTreeMap::new()),
        }
    }

    /// The default budget: a burst of 120, one request per second sustained.
    ///
    /// Chosen so an interactive client (an agent, an editor, the studio) never
    /// notices it and a runaway loop is stopped inside two minutes.
    pub fn standard() -> Self {
        Self::new(120, 1.0)
    }

    /// Spend one token for `principal` at `now` (seconds since the epoch).
    pub fn check(&self, principal: &str, now: i64) -> RateDecision {
        let mut buckets = ukma_types::lock::lock_recover(&self.buckets);
        if !buckets.contains_key(principal) && buckets.len() >= MAX_TRACKED_PRINCIPALS {
            if let Some(oldest) = buckets
                .iter()
                .min_by_key(|(_, bucket)| bucket.last_refill)
                .map(|(principal, _)| principal.clone())
            {
                buckets.remove(&oldest);
            }
        }
        let bucket = buckets.entry(principal.to_string()).or_insert(Bucket {
            tokens: self.capacity,
            last_refill: now,
        });
        let elapsed = (now - bucket.last_refill).max(0) as f64;
        bucket.tokens = (bucket.tokens + elapsed * self.refill_per_second).min(self.capacity);
        bucket.last_refill = now;
        if bucket.tokens >= 1.0 {
            bucket.tokens -= 1.0;
            RateDecision {
                allowed: true,
                remaining: bucket.tokens.floor() as u32,
            }
        } else {
            RateDecision {
                allowed: false,
                remaining: 0,
            }
        }
    }

    /// How many principals are tracked. Exposed so a test can prove the cap.
    pub fn tracked(&self) -> usize {
        ukma_types::lock::lock_recover(&self.buckets).len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn a_burst_is_allowed_then_refused() {
        let limiter = RateLimiter::new(3, 1.0);
        for _ in 0..3 {
            assert!(limiter.check("p", 1_000).allowed);
        }
        let refused = limiter.check("p", 1_000);
        assert!(!refused.allowed);
        assert_eq!(refused.retry_after(), Some(RETRY_AFTER_SECONDS));
    }

    #[test]
    fn a_refused_caller_is_allowed_again_after_a_second() {
        let limiter = RateLimiter::new(1, 1.0);
        assert!(limiter.check("p", 1_000).allowed);
        assert!(!limiter.check("p", 1_000).allowed);
        assert!(limiter.check("p", 1_001).allowed);
    }

    #[test]
    fn principals_do_not_share_a_budget() {
        let limiter = RateLimiter::new(1, 0.0);
        assert!(limiter.check("a", 10).allowed);
        assert!(!limiter.check("a", 10).allowed);
        assert!(limiter.check("b", 10).allowed);
    }

    #[test]
    fn the_tracked_map_is_capped_by_evicting_the_oldest_principal() {
        let limiter = RateLimiter::new(1, 0.0);
        for index in 0..MAX_TRACKED_PRINCIPALS {
            limiter.check(&format!("p{index}"), 1_000 + index as i64);
        }
        assert_eq!(limiter.tracked(), MAX_TRACKED_PRINCIPALS);
        limiter.check("newcomer", 9_999);
        assert_eq!(
            limiter.tracked(),
            MAX_TRACKED_PRINCIPALS,
            "the map must stay bounded"
        );
    }

    /// OP-A3: a panic while the bucket lock is held must not turn the limiter
    /// into a 500-generator — the next request is still rate-limited normally.
    #[test]
    fn a_poisoned_bucket_lock_does_not_break_the_limiter() {
        let limiter = Arc::new(RateLimiter::new(1, 0.0));
        let held = Arc::clone(&limiter);
        let panicked = std::thread::spawn(move || {
            let _guard = held.buckets.lock().expect("first lock");
            panic!("the holder panics on purpose");
        })
        .join();
        assert!(panicked.is_err(), "the holder must have panicked");

        // The limiter still decides (the lock is recovered, not refused).
        assert!(
            limiter.check("p", 1_000).allowed,
            "the budget is fresh after the recovery"
        );
        assert!(
            !limiter.check("p", 1_000).allowed,
            "and the limiter still counts: the second call is over budget"
        );
    }
}
