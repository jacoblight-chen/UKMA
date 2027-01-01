//! ML-B7 (docs/UKMA_L0-L5_Multilingual_Plan.md): diacritic folding in the
//! retrieval path.
//!
//! The card's prerequisite measurement, at the service level: with folding
//! **on**, an accented document meets a plain query (`café` indexed ↔ `cafe`
//! searched, both directions); with folding **off** (the default), retrieval
//! behaves exactly as before — an accented document does *not* meet a plain
//! query. The negative case from the card: folding must not merge words that
//! differ in meaning, so distinct letters (`å`, Danish) are never folded and
//! `ål` still does not meet `al`.

use memory_domain::domain::{
    DetailLevel, EpisodeInput, EpisodeOutcome, EpisodeType, MemoryQuery, SearchMemory, StoreEpisode,
};
use memory_domain::service::MemoryService;
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

const TENANT: &str = "tenant-fold";
const PROJECT: &str = "project-fold";
const SESSION: &str = "session-fold";
const AGENT: &str = "agent-fold";

fn context() -> RequestContext {
    RequestContext {
        request_id: "req-fold".into(),
        trace_id: "trace-fold".into(),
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

fn store(service: &MemoryService, summary: &str) -> String {
    service
        .store_episode(
            &context(),
            &StoreEpisode {
                input: EpisodeInput {
                    session_id: SESSION.into(),
                    agent_id: AGENT.into(),
                    agent_depth: 0,
                    episode_type: EpisodeType::ConversationTurn,
                    summary: summary.to_string(),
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

fn search_count(service: &MemoryService, text: &str) -> usize {
    service
        .search(&context(), &query(text, 10))
        .expect("search")
        .items
        .len()
}

#[test]
fn folding_off_is_the_default_and_changes_nothing() {
    // The historical behaviour: an accented document does not meet a plain
    // query. Folding off must leave retrieval exactly as it was.
    let service = MemoryService::new();
    store(&service, "café menu");
    assert_eq!(
        search_count(&service, "cafe"),
        0,
        "with folding off (the default), `cafe` must not meet `café`"
    );
    assert_eq!(
        search_count(&service, "café"),
        1,
        "the exact query still answers with folding off"
    );
}

#[test]
fn folding_on_makes_an_accented_document_meet_a_plain_query() {
    // The positive case the card asks to measure: `café` indexed, `cafe`
    // queried — and the reverse direction (plain indexed, accented queried),
    // because both sides fold together.
    let service = MemoryService::new().with_diacritic_fold(true);
    store(&service, "café menu");
    store(&service, "plain lunch board");
    assert_eq!(
        search_count(&service, "cafe"),
        1,
        "folding on: `cafe` must meet the indexed `café`"
    );
    assert_eq!(
        search_count(&service, "café"),
        1,
        "folding on: the accented query still answers (fold is idempotent)"
    );
    assert_eq!(
        search_count(&service, "lunch"),
        1,
        "folding on must not disturb the unaccented match"
    );
}

#[test]
fn folding_on_does_not_merge_distinct_letters() {
    // The negative case from the card: folding must not merge words that
    // differ in meaning. `å` (Danish) is a distinct letter, never folded, so
    // `ål` ("eel") still does not meet `al` ("all") — in either direction.
    let service = MemoryService::new().with_diacritic_fold(true);
    store(&service, "ål recipe");
    assert_eq!(
        search_count(&service, "al"),
        0,
        "folding on must not fold `å`: `al` must not meet `ål`"
    );
    assert_eq!(
        search_count(&service, "ål"),
        1,
        "the exact query still answers with folding on"
    );
}

#[test]
fn folding_on_folds_accents_but_keeps_the_rest_of_the_text_intact() {
    // A multi-word, multi-accent sample: every accent folds, the words around
    // them still match, and CJK text passes through untouched. Note the German
    // case: folding maps `Schönbrunn` to its *plain* form `schonbrunn` — the
    // transliteration `schoenbrunn` is a different token and must NOT match
    // (a transliteration table is out of scope; folding is not that).
    let service = MemoryService::new().with_diacritic_fold(true);
    store(&service, "mañana reunión Schönbrunn");
    assert_eq!(search_count(&service, "manana"), 1, "ñ folds to n");
    assert_eq!(search_count(&service, "reunion"), 1, "é folds to e");
    assert_eq!(search_count(&service, "schonbrunn"), 1, "ö folds to o");
    assert_eq!(
        search_count(&service, "schoenbrunn"),
        0,
        "the transliteration is not the folded form — folding is not transliteration"
    );
    store(&service, "訂單系統");
    assert_eq!(search_count(&service, "訂單"), 1, "CJK passes through");
}
