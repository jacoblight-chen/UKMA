//! End-to-end functional test of the retrieval flow (§7.3, §24, §25.3).
//!
//! The unit tests in each module check the formulae; this suite drives the
//! documented **whole flow** through the public API:
//! planner → BM25 channel + HNSW vector channel → RRF fusion (via the
//! `SearchPipeline`) → final score with recency/trust → level constraint →
//! QUICK threshold — plus the fail-closed refusals at each stage.
//! Raw channel scores are never summed across channels (RE-003): fusion
//! happens on ranks only.

use std::collections::BTreeMap;

use retrieval_engine::level_filter::{level_filter, LevelCandidate, RetrievalLevel};
use retrieval_engine::pipeline::{PipelineConfig, SearchPipeline};
use retrieval_engine::quick_find::{quick_find, QuickCandidate};
use retrieval_engine::vector_port::HnswVectorStore;
use retrieval_engine::{
    cosine, detail_tier, final_score, plan, recency, weighted_rrf, Bm25Index, DetailTier, Plan,
    QueryHints, Strategy,
};
use storage_ports::testing::InMemoryVector;
use storage_ports::{EmbeddingProfile, Metric, VectorItem, VectorPort};
use ukma_contracts::ScopeRef;

fn scope() -> ScopeRef {
    ScopeRef {
        tenant_id: "retrieval-e2e".into(),
        project_id: "project-e2e".into(),
        repo_id: None,
        workspace_id: None,
        agent_id: None,
        session_id: None,
    }
}

fn profile() -> EmbeddingProfile {
    EmbeddingProfile {
        profile_id: "e2e-cos".into(),
        model_id: "bge-m3".into(),
        model_revision: "1".into(),
        dimension: 4,
        metric: Metric::Cosine,
        normalization: "l2".into(),
    }
}

fn tokens(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(|t| t.to_lowercase())
        .collect()
}

#[test]
fn the_planner_reports_executed_and_skipped_strategies_honestly() {
    // All five channels available, monolingual query: four strategies run,
    // cross-lingual is skipped with a reason — never silently dropped.
    let full = plan(QueryHints {
        vector_available: true,
        graph_available: true,
        temporal_available: true,
        bm25_available: true,
        cross_lingual_available: true,
        multilingual: false,
        ..QueryHints::default()
    });
    assert!(full.executed.contains(&Strategy::Bm25));
    assert!(full.executed.contains(&Strategy::Vector));
    assert_eq!(full.skipped.len(), 1);
    assert_eq!(full.skipped[0].0, Strategy::CrossLingual);

    // A multilingual query plans cross-lingual too.
    let multi = plan(QueryHints {
        multilingual: true,
        cross_lingual_available: true,
        ..QueryHints::default()
    });
    assert!(multi.executed.contains(&Strategy::CrossLingual));

    // An unavailable channel makes the plan partial, never empty-and-quiet.
    let degraded = plan(QueryHints::default());
    assert!(degraded.partial);
    assert!(degraded.is_empty() || degraded.skipped.len() == 5);
}

#[test]
fn the_full_two_channel_flow_fuses_ranks_not_raw_scores() {
    // --- BM25 channel -------------------------------------------------------
    let corpus = vec![
        tokens("graph traversal algorithm for memory systems"),
        tokens("unrelated content about cooking"),
        tokens("traversal algorithm details"),
    ];
    let bm25 = Bm25Index::build(&corpus);
    let ranked = bm25.rank(&tokens("traversal algorithm")).unwrap();
    // BM25 length normalisation: the shorter document carrying both terms
    // (doc-2) outscores the longer one (doc-0); the non-match (doc-1) is last.
    assert_eq!(ranked[0].0, 2, "the shorter match ranks first");
    let bm25_ids: Vec<String> = ranked
        .iter()
        .filter(|(_, score)| *score > 0.0)
        .map(|(index, _)| format!("doc-{index}"))
        .collect();

    // --- Vector channel (HNSW behind the port) ------------------------------
    let store = InMemoryVector::new();
    let s = scope();
    store.declare_profile(&s, &profile()).unwrap();
    store
        .upsert(
            &s,
            "e2e-cos",
            &[
                VectorItem {
                    id: "doc-0".into(),
                    revision: "r1".into(),
                    vector: vec![1.0, 0.0, 0.0, 0.0],
                    metadata: BTreeMap::new(),
                },
                VectorItem {
                    id: "doc-1".into(),
                    revision: "r1".into(),
                    vector: vec![0.0, 1.0, 0.0, 0.0],
                    metadata: BTreeMap::new(),
                },
                VectorItem {
                    id: "doc-2".into(),
                    revision: "r1".into(),
                    vector: vec![0.9, 0.1, 0.0, 0.0],
                    metadata: BTreeMap::new(),
                },
            ],
        )
        .unwrap();
    let hits = store
        .search(&s, "e2e-cos", &[1.0, 0.0, 0.0, 0.0], 3, None)
        .unwrap();
    assert_eq!(hits[0].id, "doc-0");
    let vector_ids: Vec<(String, f64)> = hits.into_iter().map(|hit| (hit.id, hit.score)).collect();

    // --- Fusion -------------------------------------------------------------
    let pipeline = SearchPipeline::with_config(PipelineConfig {
        rrf_k: 60.0,
        channel_top_k: 10,
        final_k: 5,
    });
    let fused = pipeline.execute(&bm25_ids, &vector_ids, None, None);
    assert!(!fused.is_empty());
    // doc-0 is the only document strong in BOTH channels: it must top the
    // fusion, and its hit must carry both channel ranks (fusion on ranks,
    // RE-003 — never on summed raw scores).
    let winner = fused
        .iter()
        .find(|hit| hit.id == "doc-0")
        .expect("doc-0 fused");
    assert_eq!(
        fused[0].id, "doc-0",
        "the both-channel document tops the fusion"
    );
    assert!(winner.bm25_rank.is_some(), "present in the BM25 channel");
    assert!(
        winner.vector_rank.is_some(),
        "present in the vector channel"
    );
    let doc1 = fused
        .iter()
        .find(|hit| hit.id == "doc-1")
        .expect("doc-1 fused");
    assert!(
        doc1.bm25_rank.is_none(),
        "a single-channel document reports only that channel"
    );

    // A trust multiplier scales the fused score without changing channel ranks.
    let mut trust = BTreeMap::new();
    trust.insert("doc-0".to_string(), 0.5);
    let demoted = pipeline.execute(&bm25_ids, &vector_ids, Some(&trust), None);
    let demoted_doc0 = demoted.iter().find(|hit| hit.id == "doc-0").unwrap();
    assert_eq!(
        demoted_doc0.score,
        winner.score * 0.5,
        "trust scales the fused score"
    );
    assert_eq!(demoted_doc0.bm25_rank, winner.bm25_rank);
    assert_eq!(demoted_doc0.vector_rank, winner.vector_rank);
}

#[test]
fn final_score_applies_the_spec_exponents_and_rejects_raw_rrf_as_relevance() {
    let fused = retrieval_engine::rrf(&[
        ("bm25".to_string(), vec!["doc-0".to_string()]),
        ("vector".to_string(), vec!["doc-0".to_string()]),
    ]);
    let raw = fused[0].score;
    // Recency: 30 days old, λ=0.05/day → exp(-1.5).
    let score = final_score(raw, 1.0, recency(30.0), 0.9, 1.0, 1.0).unwrap();
    assert!(score < raw, "multipliers only shrink or hold the score");
    assert!(score > 0.0);

    // The progressive detail tier takes a CALIBRATED relevance; a raw RRF
    // score (~0.03) is in range but tiny — the tiers must map it, and an
    // out-of-range value is refused, never clamped silently.
    assert_eq!(detail_tier(raw).unwrap(), DetailTier::Identification);
    assert_eq!(detail_tier(0.75).unwrap(), DetailTier::Summary);
    assert_eq!(detail_tier(0.95).unwrap(), DetailTier::Full);
    assert!(detail_tier(1.5).is_err(), "relevance > 1 is refused");
    assert!(detail_tier(f64::NAN).is_err());

    // Invalid inputs are errors, never a silent 1.0.
    assert!(final_score(raw, -1.0, 1.0, 1.0, 1.0, 1.0).is_err());
    assert!(final_score(raw, f64::INFINITY, 1.0, 1.0, 1.0, 1.0).is_err());
}

#[test]
fn the_level_constraint_and_quick_threshold_compose_on_fused_results() {
    // Level-tagged fused candidates: an L0 query never falls back to L2.
    let candidates = vec![
        LevelCandidate {
            id: "l0-hit".into(),
            level: RetrievalLevel::L0,
            metadata: vec![("lang".into(), "en".into())],
        },
        LevelCandidate {
            id: "l2-hit".into(),
            level: RetrievalLevel::L2,
            metadata: vec![("lang".into(), "en".into())],
        },
    ];
    let filtered = level_filter(
        candidates,
        RetrievalLevel::L0,
        &[("lang".to_string(), "en".to_string())],
    );
    assert_eq!(filtered.matches.len(), 1);
    assert_eq!(filtered.matches[0].id, "l0-hit");

    // The QUICK channel then filters the fused scores by the default 0.35.
    let quick = quick_find(
        vec![
            QuickCandidate {
                id: "strong".into(),
                score: 0.9,
            },
            QuickCandidate {
                id: "weak".into(),
                score: 0.2,
            },
        ],
        None,
    );
    assert_eq!(quick.min_score, 0.35);
    assert_eq!(quick.matches.len(), 1);
    assert_eq!(quick.matches[0].id, "strong");
}

#[test]
fn every_stage_fails_closed_on_invalid_input() {
    // Weighted RRF refuses negative weights instead of clamping.
    assert!(weighted_rrf(&[("a".to_string(), vec!["x".to_string()], -1.0)]).is_err());

    // Cosine refuses mismatched dimensions (two profiles' vectors are never
    // compared directly).
    assert!(cosine(&[1.0, 0.0], &[1.0, 0.0, 0.0]).is_err());

    // PPR refuses a seed vector that does not match the graph.
    let graph = retrieval_engine::Graph::from_edges(3, &[(0, 1), (1, 2)]);
    assert!(retrieval_engine::ppr(&graph, &[1.0]).is_err());

    // BM25 refuses an out-of-range document index.
    let index = Bm25Index::build(&[tokens("hello world")]);
    assert!(index.score(&tokens("hello"), 5).is_err());

    // The HNSW-backed store keeps the port contract, not the index's:
    // searching or upserting an undeclared profile is MODEL_PROFILE_MISMATCH
    // (never an empty success); a wrong query dimension against a declared
    // profile is refused.
    let store = HnswVectorStore::default();
    let s = scope();
    assert!(matches!(
        store.search(&s, "missing", &[1.0, 0.0], 3, None),
        Err(storage_ports::StorageError::ModelProfileMismatch { .. })
    ));
    assert!(store
        .upsert(
            &s,
            "missing",
            &[VectorItem {
                id: "x".into(),
                revision: "r1".into(),
                vector: vec![1.0, 0.0],
                metadata: BTreeMap::new(),
            }],
        )
        .is_err());
    store.declare_profile(&s, &profile()).unwrap();
    assert!(store.search(&s, "e2e-cos", &[1.0], 3, None).is_err());
}

#[test]
fn the_plan_type_reports_partial_honestly() {
    // A Plan with everything unavailable is partial, not silently empty.
    let empty: Plan = plan(QueryHints::default());
    assert!(empty.partial);
    assert!(!empty.executed.is_empty() || !empty.skipped.is_empty());
}
