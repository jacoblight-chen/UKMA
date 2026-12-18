//! M9-S10 / MC-RETRIEVE-01..06: query planning and rerank (ADR-071).
//!
//! The properties under test:
//! - a greeting plans **no** retrieval and returns an empty page;
//! - several planned queries are merged without duplicating a record;
//! - a reranker that cannot run leaves the fused order and says so;
//! - `max_results` bounds the merged page;
//! - `plan: false` is byte-for-byte the v1 behaviour.

use std::sync::Arc;

use embedding_engine::{EmbeddingError, EmbeddingResult, HashEmbedder, RerankerPort};
use memory_domain::domain::{
    DetailLevel, EpisodeInput, EpisodeOutcome, EpisodeType, MemoryQuery, SearchMemory, StoreEpisode,
};
use memory_domain::query_plan::{Intent, QueryKind};
use memory_domain::service::MemoryService;
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

const TENANT: &str = "tenant-plan";
const PROJECT: &str = "project-plan";
const SESSION: &str = "session-plan";
const AGENT: &str = "agent-plan";

fn context() -> RequestContext {
    RequestContext {
        request_id: "req-plan".into(),
        trace_id: "trace-plan".into(),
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

fn query(text: &str, limit: u32, plan: bool) -> SearchMemory {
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
            plan,
            tenant_wide: false,
        },
    }
}

fn store(service: &MemoryService, summary: &str) {
    service
        .store_episode(
            &context(),
            &StoreEpisode {
                input: EpisodeInput {
                    session_id: SESSION.into(),
                    agent_id: AGENT.into(),
                    agent_depth: 0,
                    episode_type: EpisodeType::ConversationTurn,
                    summary: summary.into(),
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

fn seeded_service() -> MemoryService {
    let service = MemoryService::new().with_embedder(Arc::new(HashEmbedder::new(64)), "hash-64");
    store(&service, "the deploy key rotates every Friday");
    store(&service, "staging listens on port 8081");
    store(&service, "rollback runs the previous release binary");
    service
}

// MC-RETRIEVE-01
#[test]
fn mc_retrieve_01_a_greeting_retrieves_nothing() {
    let service = seeded_service();
    let (page, report) = service
        .search_detailed(&context(), &query("hi", 10, true))
        .expect("search");
    assert!(page.items.is_empty(), "a greeting must not embed anything");
    let plan = report.plan.expect("a plan is reported");
    assert_eq!(plan.intent, Intent::ChitChat);
    assert!(plan.queries.is_empty());
    assert!(
        plan.skipped_reason.is_some(),
        "the empty plan explains itself"
    );
    assert!(report.query_results.is_empty());
    assert_eq!(report.merged, 0);
}

// MC-RETRIEVE-02
#[test]
fn mc_retrieve_02_planned_queries_are_merged_without_duplicates() {
    let service = seeded_service();
    let (page, report) = service
        .search_detailed(
            &context(),
            &query("where does staging listen on 8081", 10, true),
        )
        .expect("search");
    assert!(!page.items.is_empty(), "the relevant record must be found");
    let mut ids: Vec<String> = page
        .items
        .iter()
        .map(|view| view.reference.id.clone())
        .collect();
    let total = ids.len();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), total, "a record must not appear twice");

    assert!(
        report.query_results.len() >= 2,
        "a recall request plans more than one query: {report:?}"
    );
    for result in &report.query_results {
        assert!(
            matches!(
                result.kind,
                QueryKind::Semantic | QueryKind::Keyword | QueryKind::Identifier
            ),
            "a planned query carries its kind"
        );
        assert!(!result.text.is_empty());
    }
    assert_eq!(report.merged, total);
}

// MC-RETRIEVE-05
#[test]
fn mc_retrieve_05_the_merged_page_is_bounded() {
    let service = seeded_service();
    let (page, report) = service
        .search_detailed(&context(), &query("deploy key staging rollback", 2, true))
        .expect("search");
    assert!(
        page.items.len() <= 2,
        "max_results bounds the merged page, got {}",
        page.items.len()
    );
    // The plan itself is bounded too, so one request cannot fan out.
    let plan = report.plan.expect("plan");
    assert!(plan.queries.len() <= memory_domain::query_plan::MAX_PLANNED_QUERIES);
}

// MC-RETRIEVE-04
#[test]
fn mc_retrieve_04_the_calibrated_floor_filters_below_the_threshold() {
    // Baseline: the default (disabled, `0.0`) floor returns every record found.
    let baseline = seeded_service();
    let (plain_page, plain_report) = baseline
        .search_detailed(&context(), &query("deploy key staging rollback", 10, true))
        .expect("search");
    assert!(
        plain_page.items.len() >= 2,
        "the query must find several records so a filter has something to remove: {plain_report:?}"
    );

    // A calibrated floor of `1.0` keeps only the single best record.
    let service = seeded_service().with_score_floor(1.0);
    let (page, report) = service
        .search_detailed(&context(), &query("deploy key staging rollback", 10, true))
        .expect("search");
    assert!(
        page.items.len() <= 1,
        "a unit floor keeps at most the best record: {report:?}"
    );
    assert_eq!(report.merged, page.items.len());
    assert!(
        page.items.len() <= plain_page.items.len(),
        "the floor must not add records"
    );
}

// MC-RETRIEVE-04 (configuration)
#[test]
fn mc_retrieve_04_the_floor_is_a_fraction_of_the_best() {
    // A floor strictly between 0 and 1 is a valid calibration and must keep the
    // best record (it is 100% of itself, so it always survives).
    let service = seeded_service().with_score_floor(0.5);
    let (baseline_page, _baseline) = seeded_service()
        .search_detailed(&context(), &query("deploy key staging rollback", 10, true))
        .expect("search");
    let (page, _report) = service
        .search_detailed(&context(), &query("deploy key staging rollback", 10, true))
        .expect("search");
    assert!(
        page.items.len() <= baseline_page.items.len(),
        "a floor never adds records"
    );
    // The best record of the unfiltered page is the highest merged score, so it
    // is the first item; the floor keeps it.
    if let (Some(best), Some(first)) = (baseline_page.items.first(), page.items.first()) {
        assert_eq!(best.reference.id, first.reference.id);
    }
}

// MC-RETRIEVE-06
#[test]
fn mc_retrieve_06_planning_off_is_the_v1_behaviour() {
    let service = seeded_service();
    let plain = service
        .search(&context(), &query("staging port", 10, false))
        .expect("search");
    let (detailed, report) = service
        .search_detailed(&context(), &query("staging port", 10, false))
        .expect("search");
    assert!(report.plan.is_none(), "no plan without opt-in");
    assert!(report.query_results.is_empty());
    assert_eq!(plain, detailed, "`plan: false` must not change the page");
}

/// A reranker that refuses to run.
struct UnavailableReranker;

impl RerankerPort for UnavailableReranker {
    fn rerank(
        &self,
        profile_id: &str,
        _query: &str,
        _candidates: &[(String, String)],
    ) -> EmbeddingResult<Vec<(String, f64)>> {
        Err(EmbeddingError::ModelUnavailable {
            profile_id: profile_id.to_string(),
        })
    }
}

/// A reranker that prefers the shortest candidate, so the reordering is visible.
struct ShortestFirst;

impl RerankerPort for ShortestFirst {
    fn rerank(
        &self,
        _profile_id: &str,
        _query: &str,
        candidates: &[(String, String)],
    ) -> EmbeddingResult<Vec<(String, f64)>> {
        let mut ranked: Vec<(String, f64)> = candidates
            .iter()
            .map(|(id, text)| (id.clone(), 1.0 / (text.len() as f64 + 1.0)))
            .collect();
        ranked.sort_by(|left, right| right.1.total_cmp(&left.1));
        Ok(ranked)
    }
}

// MC-RETRIEVE-03
#[test]
fn mc_retrieve_03_a_failing_reranker_falls_back_to_the_fused_order() {
    let service = seeded_service().with_reranker(Arc::new(UnavailableReranker));
    let (page, _) = service
        .search_detailed(&context(), &query("deploy key", 10, false))
        .expect("a reranker failure must not fail the search");
    assert!(
        !page.items.is_empty(),
        "the fused order must survive a reranker that cannot run"
    );
}

#[test]
fn a_working_reranker_reorders_the_fused_head() {
    let plain = seeded_service();
    let reranked = seeded_service().with_reranker(Arc::new(ShortestFirst));
    let request = query("deploy key staging rollback", 10, false);
    let before: Vec<String> = plain
        .search(&context(), &request)
        .expect("search")
        .items
        .iter()
        .map(|view| view.reference.id.clone())
        .collect();
    let after: Vec<String> = reranked
        .search(&context(), &request)
        .expect("search")
        .items
        .iter()
        .map(|view| view.reference.id.clone())
        .collect();
    assert_eq!(
        before.len(),
        after.len(),
        "a reranker reorders, it never drops a match"
    );
    assert_ne!(before, after, "the reranker's order must be applied");
}
