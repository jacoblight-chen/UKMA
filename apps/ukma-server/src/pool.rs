//! Bounded connection handling and graceful shutdown (M9-S17).
//!
//! The server has no async runtime, so concurrency is a fixed set of worker
//! threads and a bounded queue between the accept loop and them. That is the
//! whole design decision: a slow request delays at most the workers it occupies,
//! and the queue length — not the arrival rate — decides when the server starts
//! refusing.
//!
//! The properties the plan asks for:
//!
//! - **bounded.** `workers` threads, `queue_capacity` waiting connections,
//!   `max_requests_per_connection` requests on one socket, `idle_timeout` between
//!   them.
//! - **keep-alive.** A connection may carry more than one request, which is what
//!   makes a client's second call cheap.
//! - **graceful.** `shutdown()` stops accepting and lets every worker finish the
//!   connection it already holds, so a request in flight is answered rather than
//!   dropped.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// How many requests one connection may carry before it is closed.
pub const DEFAULT_MAX_REQUESTS_PER_CONNECTION: u32 = 32;

/// How long a kept-alive connection may sit idle before it is closed.
pub const DEFAULT_IDLE_TIMEOUT: Duration = Duration::from_secs(15);

/// Worker and queue bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PoolConfig {
    /// Worker threads.
    pub workers: usize,
    /// Connections that may wait for a worker.
    pub queue_capacity: usize,
    /// Requests per connection before it is closed.
    pub max_requests_per_connection: u32,
    /// Idle timeout between requests on one connection.
    pub idle_timeout: Duration,
}

impl Default for PoolConfig {
    fn default() -> Self {
        Self {
            workers: 8,
            queue_capacity: 256,
            max_requests_per_connection: DEFAULT_MAX_REQUESTS_PER_CONNECTION,
            idle_timeout: DEFAULT_IDLE_TIMEOUT,
        }
    }
}

impl PoolConfig {
    /// A configuration whose values are all at least one, so a zero from a
    /// command line cannot produce a pool that never serves.
    pub fn sanitised(self) -> Self {
        Self {
            workers: self.workers.max(1),
            queue_capacity: self.queue_capacity.max(1),
            max_requests_per_connection: self.max_requests_per_connection.max(1),
            idle_timeout: if self.idle_timeout.is_zero() {
                DEFAULT_IDLE_TIMEOUT
            } else {
                self.idle_timeout
            },
        }
    }
}

/// A bounded queue with a shutdown flag.
///
/// Deliberately not a channel: the queue needs a "how many are waiting" reading
/// that a refusal decision can act on, and it needs to be closed without dropping
/// what is already queued.
#[derive(Debug)]
pub struct Queue<T> {
    inner: Mutex<QueueState<T>>,
    ready: Condvar,
    enqueued: AtomicUsize,
    served: AtomicUsize,
}

#[derive(Debug)]
struct QueueState<T> {
    pending: VecDeque<T>,
    closed: bool,
}

impl<T> Default for QueueState<T> {
    fn default() -> Self {
        Self {
            pending: VecDeque::new(),
            closed: false,
        }
    }
}

/// Why an item was not accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnqueueError {
    /// The queue is at capacity.
    Full,
    /// The queue is closed for shutdown.
    Closed,
}

impl<T> Default for Queue<T> {
    fn default() -> Self {
        Self {
            inner: Mutex::new(QueueState::default()),
            ready: Condvar::new(),
            enqueued: AtomicUsize::new(0),
            served: AtomicUsize::new(0),
        }
    }
}

impl<T> Queue<T> {
    /// An empty, open queue.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add an item if there is room.
    ///
    /// A refusal hands the item back, because the caller usually still wants it:
    /// an HTTP accept loop answers a refused connection with a 503, which it cannot
    /// do if the socket was consumed by the attempt.
    pub fn enqueue(&self, item: T, capacity: usize) -> Result<(), (T, EnqueueError)> {
        let mut state = ukma_types::lock::lock_recover(&self.inner);
        if state.closed {
            return Err((item, EnqueueError::Closed));
        }
        if state.pending.len() >= capacity {
            return Err((item, EnqueueError::Full));
        }
        state.pending.push_back(item);
        self.enqueued.fetch_add(1, Ordering::SeqCst);
        self.ready.notify_one();
        Ok(())
    }

    /// Wait for an item, or `None` once the queue is closed and drained.
    pub fn dequeue(&self) -> Option<T> {
        let mut state = ukma_types::lock::lock_recover(&self.inner);
        loop {
            if let Some(item) = state.pending.pop_front() {
                self.served.fetch_add(1, Ordering::SeqCst);
                return Some(item);
            }
            if state.closed {
                return None;
            }
            state = self.ready.wait(state).expect("queue poisoned");
        }
    }

    /// Close the queue. Items already queued are still served.
    pub fn close(&self) {
        let mut state = ukma_types::lock::lock_recover(&self.inner);
        state.closed = true;
        self.ready.notify_all();
    }

    /// Items waiting.
    pub fn len(&self) -> usize {
        ukma_types::lock::lock_recover(&self.inner).pending.len()
    }

    /// Whether anything is waiting.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Items ever enqueued.
    pub fn enqueued(&self) -> usize {
        self.enqueued.load(Ordering::SeqCst)
    }

    /// Items ever dequeued.
    pub fn served(&self) -> usize {
        self.served.load(Ordering::SeqCst)
    }
}

/// The shutdown flag shared by the accept loop and the workers.
#[derive(Debug, Default)]
pub struct Shutdown {
    flag: AtomicBool,
}

impl Shutdown {
    /// Not yet shutting down.
    pub fn new() -> Self {
        Self::default()
    }

    /// Ask the loop to stop accepting.
    pub fn trigger(&self) {
        self.flag.store(true, Ordering::SeqCst);
    }

    /// Whether shutdown was requested.
    pub fn requested(&self) -> bool {
        self.flag.load(Ordering::SeqCst)
    }
}

/// Keep-alive accounting for one connection.
#[derive(Debug, Clone)]
pub struct ConnectionState {
    config: PoolConfig,
    served: u32,
    closed: bool,
}

impl ConnectionState {
    /// A fresh connection.
    pub fn new(config: PoolConfig) -> Self {
        Self {
            config,
            served: 0,
            closed: false,
        }
    }

    /// The `Connection` header value to answer with.
    pub fn header(&self) -> &'static str {
        if self.closed {
            "close"
        } else {
            "keep-alive"
        }
    }

    /// Record that one request was answered.
    ///
    /// A connection stops being reused when the caller asked to close it, when the
    /// configured request budget is spent, or when the server is shutting down.
    pub fn record_request(&mut self, client_wants_close: bool, shutdown: bool) {
        self.served += 1;
        if client_wants_close || shutdown || self.served >= self.config.max_requests_per_connection
        {
            self.closed = true;
        }
    }

    /// Whether the connection should be reused.
    pub fn reusable(&self) -> bool {
        !self.closed
    }

    /// Requests answered on this connection.
    pub fn served(&self) -> u32 {
        self.served
    }

    /// The idle timeout to apply between requests.
    pub fn idle_timeout(&self) -> Duration {
        self.config.idle_timeout
    }
}

/// Whether a request wants the connection closed.
pub fn wants_close(headers: &BTreeMapLike) -> bool {
    headers
        .get("connection")
        .is_some_and(|value| value.eq_ignore_ascii_case("close"))
}

/// Alias so the signature reads the way the caller thinks about it.
pub type BTreeMapLike = std::collections::BTreeMap<String, String>;

/// A pool of workers over a bounded queue.
///
/// The pool owns the threads; `spawn` returns a handle whose `join` waits for all
/// of them, which is what makes a graceful shutdown observable in a test.
pub struct Pool<T> {
    config: PoolConfig,
    queue: Arc<Queue<T>>,
    shutdown: Arc<Shutdown>,
}

impl<T: Send + 'static> Pool<T> {
    /// A pool with the given configuration.
    pub fn new(config: PoolConfig) -> Self {
        Self {
            config: config.sanitised(),
            queue: Arc::new(Queue::new()),
            shutdown: Arc::new(Shutdown::new()),
        }
    }

    /// The effective configuration.
    pub fn config(&self) -> PoolConfig {
        self.config
    }

    /// The queue, for an accept loop to enqueue into.
    pub fn queue(&self) -> Arc<Queue<T>> {
        Arc::clone(&self.queue)
    }

    /// The shutdown flag.
    pub fn shutdown(&self) -> Arc<Shutdown> {
        Arc::clone(&self.shutdown)
    }

    /// Start `workers` threads running `task` per item.
    pub fn spawn<F>(&self, task: F) -> Vec<std::thread::JoinHandle<()>>
    where
        F: Fn(T) + Send + Sync + 'static,
    {
        let task = Arc::new(task);
        let mut handles = Vec::with_capacity(self.config.workers);
        for index in 0..self.config.workers {
            let queue = Arc::clone(&self.queue);
            let task = Arc::clone(&task);
            let handle = std::thread::Builder::new()
                .name(format!("ukma-http-{index}"))
                .spawn(move || {
                    while let Some(item) = queue.dequeue() {
                        task(item);
                    }
                });
            if let Ok(handle) = handle {
                handles.push(handle);
            }
        }
        handles
    }

    /// Stop accepting and let the workers drain. Returns once every thread is done.
    pub fn shutdown_and_join(&self, handles: Vec<std::thread::JoinHandle<()>>) {
        self.shutdown.trigger();
        self.queue.close();
        for handle in handles {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn a_zero_configuration_is_sanitised_into_a_working_pool() {
        let config = PoolConfig {
            workers: 0,
            queue_capacity: 0,
            max_requests_per_connection: 0,
            idle_timeout: Duration::ZERO,
        }
        .sanitised();
        assert_eq!(config.workers, 1);
        assert_eq!(config.queue_capacity, 1);
        assert_eq!(config.max_requests_per_connection, 1);
        assert_eq!(config.idle_timeout, DEFAULT_IDLE_TIMEOUT);
    }

    #[test]
    fn the_queue_refuses_beyond_its_capacity_instead_of_growing() {
        let queue: Queue<usize> = Queue::new();
        assert!(queue.enqueue(1, 1).is_ok());
        assert_eq!(queue.enqueue(2, 1).unwrap_err(), (2, EnqueueError::Full));
        assert_eq!(queue.len(), 1);
    }

    #[test]
    fn closing_lets_queued_work_finish_and_then_stops_the_worker() {
        let pool: Pool<usize> = Pool::new(PoolConfig {
            workers: 2,
            ..PoolConfig::default()
        });
        let seen = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&seen);
        let handles = pool.spawn(move |_| {
            counter.fetch_add(1, Ordering::SeqCst);
        });
        for index in 0..6 {
            pool.queue().enqueue(index, 64).expect("room");
        }
        pool.shutdown_and_join(handles);
        assert_eq!(seen.load(Ordering::SeqCst), 6, "shutdown dropped work");
        assert_eq!(pool.queue().served(), 6);
        // After shutdown the queue refuses new work, and hands it back.
        assert_eq!(
            pool.queue().enqueue(9, 64).unwrap_err(),
            (9, EnqueueError::Closed)
        );
    }

    #[test]
    fn a_connection_is_reused_until_its_budget_is_spent() {
        let config = PoolConfig {
            max_requests_per_connection: 2,
            ..PoolConfig::default()
        };
        let mut state = ConnectionState::new(config);
        assert_eq!(state.header(), "keep-alive");
        state.record_request(false, false);
        assert!(state.reusable());
        state.record_request(false, false);
        assert!(!state.reusable());
        assert_eq!(state.header(), "close");
        assert_eq!(state.served(), 2);
    }

    #[test]
    fn a_client_that_asks_to_close_or_a_shutdown_closes_the_connection() {
        let config = PoolConfig::default();
        let mut asked = ConnectionState::new(config);
        asked.record_request(true, false);
        assert!(!asked.reusable());

        let mut shutting_down = ConnectionState::new(config);
        shutting_down.record_request(false, true);
        assert!(!shutting_down.reusable());
    }

    #[test]
    fn the_close_header_is_recognised_case_insensitively() {
        let mut headers = BTreeMapLike::new();
        headers.insert("connection".into(), "Close".into());
        assert!(wants_close(&headers));
        headers.insert("connection".into(), "keep-alive".into());
        assert!(!wants_close(&headers));
    }
}
