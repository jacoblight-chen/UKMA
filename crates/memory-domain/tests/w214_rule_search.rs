//! W-2.14 (ADR-INT-002): `memory.rule_search` recall threshold golden.
//!
//! The recall (fuzzy) arm recalls a rule only when its score is at or
//! above the recall threshold (configurable, default 0.65). The
//! deterministic (full-match) arm scores 1.0 and always passes a valid
//! threshold. **Active-only**: the recall runs over the compiled rules in
//! `state.rules` (the active set). A threshold outside `[0, 1]` is a named
//! refusal (`INVALID_ARGUMENT`).

use std::sync::Arc;

use embedding_engine::{EmbeddingPort, EmbeddingResult};
use memory_domain::domain::{CompileRule, MemoryError, RuleSearch, RuleSearchQuery};
use memory_domain::service::MemoryService;
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

/// A context that may read (`rule_search`) and manage (`rule_compile`).
fn ctx() -> RequestContext {
    RequestContext {
        request_id: "req-w214".into(),
        trace_id: "tr-w214".into(),
        scope: ScopeRef {
            tenant_id: "t1".into(),
            project_id: "p1".into(),
            repo_id: None,
            workspace_id: None,
            agent_id: Some("a1".into()),
            session_id: None,
        },
        principal_id: "user".into(),
        scopes: vec!["memory:read".into(), "memory:manage".into()],
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    }
}

/// An embedder with controlled vectors: every text embeds to `[1,0]`
/// except `q_mid` → `[1,1]` (cosine ≈ 0.707 with the rule) and
/// `q_low` → `[0,1]` (orthogonal, cosine 0.0).
struct ThresholdEmbedder;
impl EmbeddingPort for ThresholdEmbedder {
    fn embed(&self, _profile_id: &str, texts: &[String]) -> EmbeddingResult<Vec<Vec<f32>>> {
        Ok(texts
            .iter()
            .map(|text| match text.as_str() {
                "q_mid" => vec![1.0, 1.0],
                "q_low" => vec![0.0, 1.0],
                _ => vec![1.0, 0.0],
            })
            .collect())
    }
}

/// Compile one rule whose clause is undecidable for a query without `kind`
/// (so the deterministic arm cannot full-match; only the fuzzy arm runs).
fn compile_rule(service: &MemoryService, ctx: &RequestContext, name: &str) {
    service
        .rule_compile(
            ctx,
            &CompileRule {
                name: name.to_string(),
                expression: "kind == special".to_string(),
                action: "act".to_string(),
                skill_ref: None,
            },
        )
        .expect("the rule compiles");
}

fn search(text: &str, threshold: f64) -> RuleSearch {
    RuleSearch {
        query: RuleSearchQuery {
            kind: None,
            language: None,
            summary: None,
            content: None,
            id: None,
            trust: None,
            text: Some(text.to_string()),
        },
        max_results: 10,
        threshold,
    }
}

#[test]
fn score_at_or_above_threshold_is_recalled() {
    let service = MemoryService::new().with_embedder(Arc::new(ThresholdEmbedder), "hash-2");
    let ctx = ctx();
    compile_rule(&service, &ctx, "r");
    // The rule embeds to `[1,0]`; the default `q_high` also embeds to
    // `[1,0]` → cosine 1.0 ≥ 0.65 → recalled.
    let res = service.rule_search(&ctx, &search("q_high", 0.65)).unwrap();
    assert_eq!(res.mode, "hybrid");
    assert_eq!(res.hits.len(), 1);
    assert_eq!(res.hits[0].rule_id, "rule:r");
    assert!((res.hits[0].score - 1.0).abs() < 1e-9);
}

#[test]
fn score_below_threshold_is_not_recalled() {
    let service = MemoryService::new().with_embedder(Arc::new(ThresholdEmbedder), "hash-2");
    let ctx = ctx();
    compile_rule(&service, &ctx, "r");
    // The rule embeds to `[1,0]`; `q_low` embeds to `[0,1]` → cosine
    // 0.0 < 0.65 → not recalled (an empty result, not an error).
    let res = service.rule_search(&ctx, &search("q_low", 0.65)).unwrap();
    assert_eq!(res.hits.len(), 0);
}

#[test]
fn threshold_is_configurable_and_moves_the_outcome() {
    let service = MemoryService::new().with_embedder(Arc::new(ThresholdEmbedder), "hash-2");
    let ctx = ctx();
    compile_rule(&service, &ctx, "r");
    // The rule embeds to `[1,0]`; `q_mid` embeds to `[1,1]` → cosine
    // ≈ 0.707. A lower threshold recalls it; a higher one does not.
    let above = service.rule_search(&ctx, &search("q_mid", 0.65)).unwrap();
    assert_eq!(above.hits.len(), 1);
    let below = service.rule_search(&ctx, &search("q_mid", 0.75)).unwrap();
    assert_eq!(below.hits.len(), 0);
}

#[test]
fn out_of_range_threshold_is_named_refusal() {
    let service = MemoryService::new().with_embedder(Arc::new(ThresholdEmbedder), "hash-2");
    let ctx = ctx();
    let err = service
        .rule_search(&ctx, &search("q_high", 1.5))
        .unwrap_err();
    match err {
        MemoryError::InvalidArgument { field, .. } => assert_eq!(field, "threshold"),
        other => panic!("expected InvalidArgument, got {other:?}"),
    }
}
