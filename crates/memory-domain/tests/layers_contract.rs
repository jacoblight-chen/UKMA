//! `memory.layers` (MAPI-50) contract tests ??tripstream C1 (ADR-090).
//!
//! The L0/L1/L2 layered context contract on `memory.*`: L0/L1 are the
//! deterministic sidecar derivation (ADR-067), L2 is the record body.

use std::sync::Arc;

use context_engine::Reserves;
use memory_domain::domain::{
    ContextLevel, EpisodeInput, EpisodeOutcome, EpisodeType, Evidence, MemoryLayers, Ref,
    StoreEpisode,
};
use memory_domain::service::{
    FixedClock, MemoryService, SCOPE_FOLD, SCOPE_FORGET, SCOPE_MANAGE, SCOPE_PROCEDURE_REVIEW,
    SCOPE_PROCEDURE_WRITE, SCOPE_READ, SCOPE_REVIEW, SCOPE_WRITE,
};
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

fn context(tenant: &str, scopes: &[&str]) -> RequestContext {
    RequestContext {
        request_id: "req-1".into(),
        trace_id: "trace-1".into(),
        scope: ScopeRef {
            tenant_id: tenant.to_string(),
            project_id: "project-b".into(),
            repo_id: None,
            workspace_id: Some("task-1".into()),
            agent_id: Some("agent-main".into()),
            session_id: Some("s1".into()),
        },
        principal_id: "principal".into(),
        scopes: scopes.iter().map(|scope| (*scope).to_string()).collect(),
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    }
}

fn service() -> (MemoryService, Arc<FixedClock>) {
    let clock = Arc::new(FixedClock::new(1_000_000_000));
    let service = MemoryService::new()
        .with_reserves(Reserves::new(16_384, 4_096, 2_048, 1_024))
        .with_clock(clock.clone());
    (service, clock)
}

fn write_ctx() -> RequestContext {
    context("tenant-a", &[SCOPE_READ, SCOPE_WRITE])
}

fn store(service: &MemoryService, ctx: &RequestContext, summary: &str) -> String {
    service
        .store_episode(
            ctx,
            &StoreEpisode {
                input: EpisodeInput {
                    session_id: "s1".into(),
                    agent_id: "agent-main".into(),
                    agent_depth: 0,
                    episode_type: EpisodeType::ConversationTurn,
                    summary: summary.to_string(),
                    full_text_ref: None,
                    key_facts: vec!["order shipped".to_string()],
                    outcome: EpisodeOutcome::Success,
                    source_refs: vec!["artifact:sha256:aa".to_string()],
                    importance_score: 0.6,
                    language: "en".into(),
                    evidence: vec![Evidence {
                        evidence_id: "e1".into(),
                        source_ref: "artifact:sha256:aa".into(),
                        confidence: 0.9,
                        source_group: "doc-a".into(),
                    }],
                },
            },
        )
        .expect("episode should be stored")
        .resource_id
}

fn layers(memory_id: &str) -> MemoryLayers {
    MemoryLayers {
        memory: Ref::new(memory_id, memory_domain::domain::MemoryKind::Episodic, "1"),
        level: None,
    }
}

#[test]
fn layers_none_level_returns_all_three() {
    let (service, _clock) = service();
    let ctx = write_ctx();
    let id = store(
        &service,
        &ctx,
        "The order was shipped on Monday after the carrier picked it up.",
    );
    let result = service
        .memory_layers(&ctx, &layers(&id))
        .expect("layers must be readable");
    assert!(result.abstract_line.is_some(), "L0 must be present");
    assert!(result.overview.is_some(), "L1 must be present");
    assert!(result.content.is_some(), "L2 must be present");
    assert!(
        result.freshness.is_some(),
        "the sidecar freshness block must be present"
    );
}

#[test]
fn layers_abstract_returns_only_l0() {
    let (service, _clock) = service();
    let ctx = write_ctx();
    let id = store(&service, &ctx, "The order was shipped.");
    let mut request = layers(&id);
    request.level = Some(ContextLevel::Abstract);
    let result = service.memory_layers(&ctx, &request).expect("L0 read");
    assert!(result.abstract_line.is_some(), "L0 must be present");
    assert!(
        result.overview.is_none(),
        "L1 must be withheld for an L0 request"
    );
    assert!(
        result.content.is_none(),
        "L2 must be withheld for an L0 request"
    );
}

#[test]
fn layers_detail_returns_only_l2() {
    let (service, _clock) = service();
    let ctx = write_ctx();
    let id = store(&service, &ctx, "The order was shipped.");
    let mut request = layers(&id);
    request.level = Some(ContextLevel::Detail);
    let result = service.memory_layers(&ctx, &request).expect("L2 read");
    assert!(
        result.abstract_line.is_none(),
        "L0 must be withheld for an L2 request"
    );
    assert!(
        result.overview.is_none(),
        "L1 must be withheld for an L2 request"
    );
    assert!(result.content.is_some(), "L2 must be present");
    assert!(
        result.freshness.is_none(),
        "no sidecar ??no freshness block"
    );
}

#[test]
fn layers_l0_is_one_line_and_bounded() {
    let (service, _clock) = service();
    let ctx = write_ctx();
    let long = "a ".repeat(300).trim().to_string();
    let id = store(&service, &ctx, &long);
    let result = service.memory_layers(&ctx, &layers(&id)).expect("layers");
    let l0 = result.abstract_line.expect("L0 present");
    assert!(
        l0.chars().count() <= 201,
        "L0 is bounded to 200 chars (+1 marker), got {} chars",
        l0.chars().count()
    );
    assert!(!l0.contains('\n'), "L0 is one line");
    assert!(!l0.ends_with(' '), "L0 has no trailing space");
}

#[test]
fn layers_l1_is_bounded() {
    let (service, _clock) = service();
    let ctx = write_ctx();
    let long = "word ".repeat(400).trim().to_string();
    let id = store(&service, &ctx, &long);
    let result = service.memory_layers(&ctx, &layers(&id)).expect("layers");
    let l1 = result.overview.expect("L1 present");
    assert!(
        l1.chars().count() <= 1_001,
        "L1 is bounded to 1000 chars (+1 marker), got {} chars",
        l1.chars().count()
    );
}

#[test]
fn layers_a_missing_record_is_not_found() {
    let (service, _clock) = service();
    let ctx = write_ctx();
    let error = service
        .memory_layers(&ctx, &layers("missing-1"))
        .expect_err("a missing record must fail");
    assert_eq!(error.code(), "NOT_FOUND");
}

#[test]
fn layers_cross_scope_is_denied() {
    let (service, _clock) = service();
    let owner = context("tenant-a", &[SCOPE_READ, SCOPE_WRITE]);
    let id = store(&service, &owner, "The order was shipped.");
    let foreign = context("tenant-b", &[SCOPE_READ]);
    let error = service
        .memory_layers(&foreign, &layers(&id))
        .expect_err("a foreign tenant must be denied");
    assert_eq!(error.code(), "CROSS_SCOPE_DENIED");
}

#[test]
fn layers_without_the_scope_is_forbidden() {
    let (service, _clock) = service();
    let ctx = context("tenant-a", &[]);
    let error = service
        .memory_layers(&ctx, &layers("any"))
        .expect_err("the scope is required");
    assert_eq!(error.code(), "FORBIDDEN");
}
