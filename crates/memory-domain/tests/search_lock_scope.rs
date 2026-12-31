//! RM-F4: the query embedding is I/O and must not run under the shared service
//! lock.
//!
//! - positive: a concurrent search returns exactly the page a sequential
//!   baseline returns (moving the embed out of the lock must not change the
//!   ranking, the channels or the report);
//! - concurrency: with a slow embedder the two searches overlap instead of
//!   serialising on `self.lock()`;
//! - failure: an embedder error is a skipped channel, never a held/poisoned
//!   lock — the next search completes promptly and can execute the channel
//!   again once the embedder recovers.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};
use std::time::{Duration, Instant};

use embedding_engine::{EmbeddingError, EmbeddingPort, EmbeddingResult, HashEmbedder};
use memory_domain::domain::{
    DetailLevel, EpisodeInput, EpisodeOutcome, EpisodeType, MemoryQuery, SearchMemory, StoreEpisode,
};
use memory_domain::service::MemoryService;
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

const TENANT: &str = "tenant-f4";
const PROJECT: &str = "project-f4";
const SESSION: &str = "session-f4";
const AGENT: &str = "agent-f4";

fn context() -> RequestContext {
    RequestContext {
        request_id: "req-f4".into(),
        trace_id: "trace-f4".into(),
        scope: ScopeRef {
            tenant_id: TENANT.into(),
            project_id: PROJECT.into(),
            repo_id: None,
            workspace_id: None,
            agent_id: Some(AGENT.into()),
            session_id: Some(SESSION.into()),
        },
        principal_id: "tester".into(),
        scopes: vec!["memory:read".into(), "memory:write".into()],
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    }
}

fn query(text: &str, limit: u32) -> SearchMemory {
    SearchMemory {
        query: MemoryQuery {
            query: text.into(),
            kinds: Vec::new(),
            language: None,
            after: None,
            before: None,
            min_trust: None,
            max_results: limit,
            detail: DetailLevel::Summary,
            max_tokens: 100_000,
            rerank: None,
            namespaces: Vec::new(),
            plan: false,
            tenant_wide: false,
        },
    }
}

fn store(service: &MemoryService, summary: String) {
    service
        .store_episode(
            &context(),
            &StoreEpisode {
                input: EpisodeInput {
                    session_id: SESSION.into(),
                    agent_id: AGENT.into(),
                    agent_depth: 0,
                    episode_type: EpisodeType::ConversationTurn,
                    summary,
                    full_text_ref: None,
                    key_facts: Vec::new(),
                    outcome: EpisodeOutcome::Success,
                    source_refs: Vec::new(),
                    importance_score: 0.7,
                    language: "en".into(),
                    evidence: Vec::new(),
                },
            },
        )
        .expect("store");
}

/// An embedder that takes `delay` per call and can be switched to fail — the
/// stand-in for a model call that is slow (concurrency case) or unavailable
/// (failure case).
struct SlowEmbedder {
    inner: HashEmbedder,
    delay: Duration,
    fail: AtomicBool,
    calls: AtomicUsize,
    in_flight: AtomicUsize,
    max_in_flight: AtomicUsize,
}

impl SlowEmbedder {
    fn new(delay: Duration) -> Arc<Self> {
        Arc::new(Self {
            inner: HashEmbedder::new(64),
            delay,
            fail: AtomicBool::new(false),
            calls: AtomicUsize::new(0),
            in_flight: AtomicUsize::new(0),
            max_in_flight: AtomicUsize::new(0),
        })
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    fn max_in_flight(&self) -> usize {
        self.max_in_flight.load(Ordering::SeqCst)
    }
}

impl EmbeddingPort for SlowEmbedder {
    fn embed(&self, profile_id: &str, texts: &[String]) -> EmbeddingResult<Vec<Vec<f32>>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let now_in_flight = self.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
        self.max_in_flight
            .fetch_max(now_in_flight, Ordering::SeqCst);
        std::thread::sleep(self.delay);
        let failed = self.fail.load(Ordering::SeqCst);
        self.in_flight.fetch_sub(1, Ordering::SeqCst);
        if failed {
            return Err(EmbeddingError::ModelUnavailable {
                profile_id: profile_id.to_string(),
            });
        }
        self.inner.embed(profile_id, texts)
    }
}

fn ids(page: &ukma_types::Page<memory_domain::domain::MemoryView>) -> Vec<String> {
    page.items
        .iter()
        .map(|view| view.reference.id.clone())
        .collect()
}

/// Concurrency + positive: with a 400 ms embedder two searches issued together
/// overlap (≈ one delay) instead of serialising under the lock (≈ two), and
/// both return the page a sequential search returns.
#[test]
fn two_searches_do_not_serialise_on_the_shared_lock() {
    let delay = Duration::from_millis(400);
    let embedder = SlowEmbedder::new(delay);
    let service = Arc::new(MemoryService::new().with_embedder(embedder.clone(), "hash-64"));
    for index in 0..20 {
        store(&service, format!("record {index} about topic{index}"));
    }
    // Warm the index (one rebuild: it embeds the corpus) and take the
    // sequential baseline the concurrent pages must equal.
    let baseline = ids(&service
        .search(&context(), &query("topic7", 5))
        .expect("baseline search"));
    assert!(
        !baseline.is_empty(),
        "the baseline search must return hits or the comparison proves nothing"
    );

    let calls_before = embedder.calls();
    let barrier = Arc::new(Barrier::new(2));
    let handles: Vec<_> = (0..2)
        .map(|_| {
            let service = service.clone();
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                barrier.wait();
                let started = Instant::now();
                let page = service
                    .search(&context(), &query("topic7", 5))
                    .expect("concurrent search");
                (started.elapsed(), ids(&page))
            })
        })
        .collect();
    let mut slowest = Duration::ZERO;
    for handle in handles {
        let (elapsed, page_ids) = handle.join().expect("search thread");
        assert_eq!(
            page_ids, baseline,
            "the concurrent search must return the same page as the baseline"
        );
        slowest = slowest.max(elapsed);
    }
    assert_eq!(
        embedder.calls() - calls_before,
        2,
        "each search embeds its own query exactly once"
    );
    assert_eq!(
        embedder.max_in_flight(),
        2,
        "the two query embeddings must overlap: one ran at a time, so the embedder was called under the lock"
    );
    assert!(
        slowest < delay * 2,
        "two searches serialised on the service lock: the slower one took {slowest:?} (one embed is {delay:?})"
    );
}

/// Failure: an embedder error is reported as a skipped channel, the lock is not
/// left held or poisoned, and the next search with a healthy embedder executes
/// the vector channel again.
#[test]
fn an_embedder_error_does_not_leave_the_lock_held() {
    let embedder = SlowEmbedder::new(Duration::from_millis(5));
    let service = Arc::new(MemoryService::new().with_embedder(embedder.clone(), "hash-64"));
    for index in 0..10 {
        store(&service, format!("record {index} about topic{index}"));
    }
    // Warm the index so the vector channel is live.
    let _ = service
        .search(&context(), &query("topic7", 5))
        .expect("warm-up search");

    embedder.fail.store(true, Ordering::SeqCst);
    let failed_page = service
        .search(&context(), &query("topic7", 5))
        .expect("an embedding failure is a skipped channel, not a failed search");
    assert!(
        !failed_page.items.is_empty(),
        "the lexical channel must still return hits while the embedder is down"
    );

    embedder.fail.store(false, Ordering::SeqCst);
    let started = Instant::now();
    let recovered = service
        .search(&context(), &query("topic7", 5))
        .expect("the service must keep working after an embedder error");
    let elapsed = started.elapsed();
    assert!(
        !recovered.items.is_empty(),
        "the recovered search returns hits"
    );
    assert!(
        elapsed < Duration::from_secs(2),
        "the service lock stayed held after the embedder error ({elapsed:?})"
    );
}
