//! M9-S06: L0/L1 sidecars and progressive disclosure (ADR-067).
//!
//! The properties that matter:
//! - `abstract` / `overview` answer from a deterministic sidecar, never the body;
//! - the text is reproducible, so a refresh cannot silently change an answer;
//! - a caller sees only its own records, and `skipped` says so.

use memory_domain::domain::{
    DetailLevel, EpisodeInput, EpisodeOutcome, EpisodeType, MemoryKind, Ref, RefreshSummary,
    RetrieveMemory, StoreEpisode,
};
use memory_domain::service::MemoryService;
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

const TENANT: &str = "tenant-l0";
const PROJECT: &str = "project-l0";
const SESSION: &str = "session-l0";
const AGENT: &str = "agent-l0";

fn context(tenant: &str) -> RequestContext {
    context_with_key(tenant, "idem-l0")
}

fn context_with_key(tenant: &str, key: &str) -> RequestContext {
    RequestContext {
        request_id: "req-l0".into(),
        trace_id: "trace-l0".into(),
        scope: ScopeRef {
            tenant_id: tenant.into(),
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
        idempotency_key: Some(key.to_string()),
        expected_etag: None,
        delegation_token: None,
    }
}

fn store(service: &MemoryService, summary: &str) -> Ref {
    // Each store is its own request: the same key with a different payload is an
    // idempotency conflict, by design.
    let key = format!("idem-l0-{summary}");
    let receipt = service
        .store_episode(
            &context_with_key(TENANT, &key),
            &StoreEpisode {
                input: EpisodeInput {
                    session_id: SESSION.into(),
                    agent_id: AGENT.into(),
                    agent_depth: 0,
                    episode_type: EpisodeType::ConversationTurn,
                    summary: summary.into(),
                    full_text_ref: None,
                    key_facts: vec!["the build uses sqlite".into()],
                    outcome: EpisodeOutcome::Success,
                    importance_score: 0.8,
                    evidence: Vec::new(),
                    source_refs: Vec::new(),
                    language: String::new(),
                },
            },
        )
        .expect("episode stored");
    Ref::new(receipt.resource_id, MemoryKind::Episodic, receipt.etag)
}

fn retrieve(
    service: &MemoryService,
    reference: &Ref,
    detail: DetailLevel,
) -> memory_domain::MemoryView {
    service
        .retrieve(
            &context(TENANT),
            &RetrieveMemory {
                memory: reference.clone(),
                detail,
                max_tokens: 100_000,
            },
        )
        .expect("retrieve")
}

#[test]
fn each_detail_level_answers_from_its_own_sidecar() {
    let service = MemoryService::new();
    let reference = store(&service, "the deployment pipeline is slow.");

    let title = retrieve(&service, &reference, DetailLevel::Title);
    assert!(title.summary.is_none());
    assert!(title.abstract_line.is_none());
    assert!(title.content.is_none());

    let abstract_view = retrieve(&service, &reference, DetailLevel::Abstract);
    let line = abstract_view.abstract_line.clone().expect("L0");
    assert!(line.starts_with("the deployment pipeline is slow"));
    assert!(line.chars().count() <= memory_domain::ABSTRACT_MAX_CHARS + 1);
    assert!(abstract_view.content.is_none(), "L0 never returns the body");
    assert!(abstract_view.freshness.expect("coverage").is_current());

    let overview = retrieve(&service, &reference, DetailLevel::Overview);
    let text = overview.overview.clone().expect("L1");
    assert!(
        text.contains("the build uses sqlite"),
        "L1 includes key facts"
    );
    assert!(text.chars().count() <= memory_domain::OVERVIEW_MAX_CHARS + 1);
    assert!(overview.content.is_none(), "L1 never returns the body");

    let full = retrieve(&service, &reference, DetailLevel::Full);
    assert!(full.content.is_some());
}

#[test]
fn a_refresh_is_reproducible_and_only_bumps_the_generation() {
    let service = MemoryService::new();
    let _reference = store(&service, "the sky is blue");

    let first = service
        .refresh_summary(
            &context(TENANT),
            &RefreshSummary {
                memory_ids: Vec::new(),
                max_records: None,
            },
        )
        .expect("refresh");
    assert_eq!(first.summaries.len(), 1);
    assert_eq!(first.skipped, 0);
    assert_eq!(first.summaries[0].generation, 1);

    let second = service
        .refresh_summary(
            &context(TENANT),
            &RefreshSummary {
                memory_ids: Vec::new(),
                max_records: None,
            },
        )
        .expect("refresh");
    assert_eq!(second.summaries[0].generation, 2);
    assert_eq!(
        second.summaries[0].abstract_line, first.summaries[0].abstract_line,
        "the generator is deterministic"
    );
    assert_eq!(second.summaries[0].overview, first.summaries[0].overview);
}

#[test]
fn a_refresh_skips_records_outside_the_caller_scope() {
    let service = MemoryService::new();
    let reference = store(&service, "the sky is blue");
    let receipt = service
        .refresh_summary(
            &context("tenant-other"),
            &RefreshSummary {
                memory_ids: vec![reference.id.clone()],
                max_records: None,
            },
        )
        .expect("refresh");
    assert!(receipt.summaries.is_empty(), "no cross-tenant sidecar");
    assert_eq!(receipt.skipped, 1, "the skip is reported, not hidden");
}

#[test]
fn a_write_scope_is_required_to_refresh() {
    let service = MemoryService::new();
    let mut read_only = context(TENANT);
    read_only.scopes = vec!["memory:read".into()];
    let error = service
        .refresh_summary(
            &read_only,
            &RefreshSummary {
                memory_ids: Vec::new(),
                max_records: None,
            },
        )
        .expect_err("read-only caller");
    assert!(
        matches!(error, memory_domain::MemoryError::Forbidden { .. }),
        "{error:?}"
    );
}

#[test]
fn the_refresh_honours_its_record_cap() {
    let service = MemoryService::new();
    for index in 0..3 {
        store(&service, &format!("episode {index}"));
    }
    let receipt = service
        .refresh_summary(
            &context(TENANT),
            &RefreshSummary {
                memory_ids: Vec::new(),
                max_records: Some(2),
            },
        )
        .expect("refresh");
    assert_eq!(receipt.summaries.len(), 2);
}
