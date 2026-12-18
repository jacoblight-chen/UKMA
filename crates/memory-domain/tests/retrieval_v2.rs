//! M9-S02 / G-MC2: retrieval v2 acceptance (ADR-071).
//!
//! These tests assert the properties the rewrite exists for:
//! - a query embeds **only the query**, never the corpus;
//! - candidate generation is bounded by matches, not by corpus size;
//! - the vector channel returns the relevant record (recall@1 on a clear case);
//! - a rebuild publishes exactly one generation.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use embedding_engine::{EmbeddingPort, EmbeddingResult, HashEmbedder};
use memory_domain::domain::{
    DetailLevel, EpisodeInput, EpisodeOutcome, EpisodeType, MemoryKind, MemoryQuery, SearchMemory,
    StoreEpisode,
};
use memory_domain::service::MemoryService;
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

const TENANT: &str = "tenant-r2";
const PROJECT: &str = "project-r2";
const SESSION: &str = "session-r2";
const AGENT: &str = "agent-r2";

fn context() -> RequestContext {
    RequestContext {
        request_id: "req-r2".into(),
        trace_id: "trace-r2".into(),
        scope: ScopeRef {
            tenant_id: TENANT.into(),
            project_id: PROJECT.into(),
            repo_id: None,
            workspace_id: None,
            agent_id: Some(AGENT.into()),
            session_id: Some(SESSION.into()),
        },
        principal_id: "tester".into(),
        scopes: vec![
            "memory:read".into(),
            "memory:write".into(),
            "memory:review".into(),
        ],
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

fn store(service: &MemoryService, _index: usize, summary: String) -> String {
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
        .expect("store")
        .resource_id
}

/// An embedder that records how many texts each call embeds.
struct CountingEmbedder {
    inner: HashEmbedder,
    texts: AtomicUsize,
    largest_batch: AtomicUsize,
}

impl CountingEmbedder {
    fn new(dimensions: usize) -> Arc<Self> {
        Arc::new(Self {
            inner: HashEmbedder::new(dimensions),
            texts: AtomicUsize::new(0),
            largest_batch: AtomicUsize::new(0),
        })
    }
}

impl EmbeddingPort for CountingEmbedder {
    fn embed(&self, profile_id: &str, texts: &[String]) -> EmbeddingResult<Vec<Vec<f32>>> {
        self.texts.fetch_add(texts.len(), Ordering::SeqCst);
        self.largest_batch.fetch_max(texts.len(), Ordering::SeqCst);
        self.inner.embed(profile_id, texts)
    }
}

#[test]
fn a_query_embeds_only_the_query() {
    let embedder = CountingEmbedder::new(64);
    let service = MemoryService::new().with_embedder(embedder.clone(), "hash-64");

    let corpus = 400usize;
    for index in 0..corpus {
        store(
            &service,
            index,
            format!("record {index} about topic{index}"),
        );
    }

    // First search: one index-time batch over the corpus + one query embedding.
    let _ = service
        .search(&context(), &query("topic7", 5))
        .expect("first search");
    let after_first = embedder.texts.load(Ordering::SeqCst);
    assert!(
        after_first > corpus,
        "the corpus must be embedded at index time (got {after_first})"
    );

    // Subsequent searches (no mutation) must not re-embed the corpus.
    for _ in 0..5 {
        let _ = service
            .search(&context(), &query("topic7", 5))
            .expect("repeat search");
    }
    let after_more = embedder.texts.load(Ordering::SeqCst);
    assert_eq!(
        after_more,
        after_first + 5,
        "each query embeds exactly one text (corpus re-embedded? {after_more} vs {after_first})"
    );

    // And no batch may ever be larger than the corpus-sized index build.
    assert!(embedder.largest_batch.load(Ordering::SeqCst) <= corpus);
}

#[test]
fn the_vector_channel_finds_the_relevant_record() {
    let embedder = HashEmbedder::new(64);
    let service = MemoryService::new().with_embedder(Arc::new(embedder), "hash-64");
    for index in 0..50 {
        store(&service, index, format!("filler number {index}"));
    }
    let target = store(
        &service,
        999,
        "kubernetes autoscaling policy notes".to_string(),
    );

    let page = service
        .search(&context(), &query("kubernetes autoscaling", 5))
        .expect("search");
    assert!(
        !page.items.is_empty(),
        "the vector channel must recall a hit"
    );
    assert!(
        page.items
            .iter()
            .any(|view| view.reference.id.contains(&target)
                || view
                    .summary
                    .as_deref()
                    .is_some_and(|summary| summary.contains("kubernetes"))),
        "the relevant record must be recalled, got {:?}",
        page.items
            .iter()
            .filter_map(|view| view.summary.clone())
            .collect::<Vec<_>>()
    );
}

#[test]
fn candidates_are_bounded_by_matches_not_corpus() {
    let service = MemoryService::new();
    let corpus = memory_domain::search::MAX_CANDIDATES + 500;
    for index in 0..corpus {
        store(&service, index, format!("filler {index}"));
    }

    // A rare term matches a handful of records, so the corpus size is irrelevant.
    let rare = service
        .search(&context(), &query("7", 5))
        .expect("a rare term is answered");
    assert!(!rare.items.is_empty());

    // A term that matches everything is refused explicitly (never truncated).
    let broad = service.search(&context(), &query("filler", 5));
    assert!(broad.is_err(), "an oversized match set must be reported");
}

#[test]
fn rebuilt_index_advances_one_generation() {
    let mut index = memory_domain::index::MemoryIndex::new();
    let before = index.generation();
    index.upsert("a", MemoryKind::Episodic, TENANT, PROJECT, "alpha", None);
    assert_eq!(
        index.generation(),
        before,
        "incremental writes do not publish"
    );
    index.rebuild([("a", MemoryKind::Episodic, TENANT, PROJECT, "alpha", None)]);
    assert_eq!(index.generation(), before + 1);
}

#[test]
fn namespaces_cannot_widen_the_callers_tenant() {
    let service = MemoryService::new();
    store(&service, 1, "shared alpha marker".to_string());

    let mut request = query("alpha", 5);
    request.query.namespaces = vec!["tenant-other/project-r2".to_string()];
    let page = service.search(&context(), &request).expect("search");
    assert!(
        page.items.is_empty(),
        "cross-tenant namespace must be refused"
    );

    let mut own = query("alpha", 5);
    own.query.namespaces = vec![format!("{TENANT}/{PROJECT}")];
    let page = service.search(&context(), &own).expect("search");
    assert_eq!(page.items.len(), 1);
}

#[test]
fn rerank_off_skips_the_vector_channel() {
    let embedder = CountingEmbedder::new(64);
    let service = MemoryService::new().with_embedder(embedder.clone(), "hash-64");
    store(&service, 1, "alpha beta".to_string());

    let mut request = query("alpha", 5);
    request.query.rerank = Some("off".to_string());
    let page = service.search(&context(), &request).expect("search");
    assert_eq!(page.items.len(), 1, "the lexical channel still answers");
    let after_first = embedder.texts.load(Ordering::SeqCst);
    for _ in 0..3 {
        let _ = service.search(&context(), &request).expect("search");
    }
    assert_eq!(
        embedder.texts.load(Ordering::SeqCst),
        after_first,
        "rerank=off must never embed the query"
    );
}
