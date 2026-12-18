//! Contract tests for the tenant-wide (superuser) read flag (MAPI-31).
//!
//! `tenant_wide` widens the per-session sandbox check to tenant/project so the
//! admin / HTTP server (a `None`-scoped reader) can read episodic and working
//! records from every sandbox in the tenant. The flag is gated on the elevated
//! `memory:tenant_admin` scope, so normal readers keep strict per-session
//! isolation (§26.4, §34.3) and a non-privileged caller can never widen the view
//! by simply setting the flag.

use memory_domain::domain::{
    DetailLevel, EpisodeInput, EpisodeOutcome, EpisodeType, Evidence, ListMemoryQuery, MemoryError,
    MemoryQuery, PageRequest, SearchMemory, StoreEpisode,
};
use memory_domain::service::{FixedClock, MemoryService, SCOPE_TENANT_ADMIN};
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

fn service() -> MemoryService {
    MemoryService::new()
        .with_reserves(context_engine::Reserves::new(16_384, 4_096, 2_048, 1_024))
        .with_clock(std::sync::Arc::new(FixedClock::new(1_000_000_000)))
}

/// A reader context. `none_scoped` models the admin / HTTP server, whose
/// `ScopeRef` carries no session and no agent (apps/ukma-server hardcodes them
/// to `None`). `granted` are the scopes the caller has been granted.
fn reader(tenant: &str, granted: &[&str], none_scoped: bool) -> RequestContext {
    let mut ctx = RequestContext {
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
        scopes: granted.iter().map(|scope| scope.to_string()).collect(),
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    };
    if none_scoped {
        ctx.scope.session_id = None;
        ctx.scope.agent_id = None;
    }
    ctx
}

/// Store an episodic record into the `s1` / `agent-main` sandbox of `tenant` and
/// return its id.
fn store_episode(service: &MemoryService, tenant: &str, summary: &str) -> String {
    let ctx = reader(tenant, &["memory:read", "memory:write"], false);
    service
        .store_episode(
            &ctx,
            &StoreEpisode {
                input: EpisodeInput {
                    session_id: "s1".into(),
                    agent_id: "agent-main".into(),
                    agent_depth: 0,
                    episode_type: EpisodeType::ConversationTurn,
                    summary: summary.to_string(),
                    full_text_ref: None,
                    key_facts: vec!["fact".to_string()],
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
        .expect("episode is stored")
        .resource_id
}

fn search(query: &str, tenant_wide: bool) -> SearchMemory {
    SearchMemory {
        query: MemoryQuery {
            query: query.into(),
            kinds: Vec::new(),
            language: None,
            after: None,
            before: None,
            min_trust: None,
            max_results: 10,
            detail: DetailLevel::Title,
            max_tokens: 100,
            rerank: None,
            namespaces: Vec::new(),
            plan: false,
            tenant_wide,
        },
    }
}

fn list(tenant_wide: bool) -> ListMemoryQuery {
    ListMemoryQuery {
        kinds: Vec::new(),
        page: PageRequest {
            cursor: None,
            limit: 100,
        },
        tenant_wide,
    }
}

#[test]
fn tenant_wide_search_widens_sandbox_only_for_authorized_readers() {
    let service = service();
    let id = store_episode(&service, "tenant-a", "the parser shipped");

    // (a) A `None`-scoped reader WITH `memory:tenant_admin` + `tenant_wide`
    //     sees the episode from the `s1` / `agent-main` sandbox.
    let admin = reader("tenant-a", &["memory:read", SCOPE_TENANT_ADMIN], true);
    let found = service
        .search(&admin, &search("shipped", true))
        .expect("an elevated tenant-wide search is allowed");
    assert!(
        found.items.iter().any(|view| view.reference.id == id),
        "tenant-wide admin must see the episode from another sandbox"
    );

    // (a-neg) The same reader without `tenant_wide` stays sandboxed, so a
    //     `None`-scoped reader cannot see the episode by default.
    let scoped = service
        .search(&admin, &search("shipped", false))
        .expect("a normal search is always allowed");
    assert!(
        scoped.items.iter().all(|view| view.reference.id != id),
        "a None-scoped reader without tenant_wide must stay sandboxed"
    );

    // (b) A `None`-scoped reader WITHOUT the elevated scope is denied.
    let unprivileged_admin = reader("tenant-a", &["memory:read"], true);
    let error = service
        .search(&unprivileged_admin, &search("shipped", true))
        .expect_err("tenant_wide without the elevated scope must be denied");
    assert!(
        matches!(error, MemoryError::Forbidden { .. }),
        "the denial must be an authorization FORBIDDEN, not a silent visibility gap"
    );

    // (c) A normal sandboxed reader (s1 / agent-main) with `tenant_wide` but
    //     without the elevated scope is denied, even though the episode is in
    //     its own sandbox — the gate is on the scope grant, not on visibility.
    let normal = reader("tenant-a", &["memory:read"], false);
    let error = service
        .search(&normal, &search("shipped", true))
        .expect_err("a non-privileged reader's tenant_wide must be denied");
    assert!(
        matches!(error, MemoryError::Forbidden { .. }),
        "the security gate must hold even when the item is in the reader's own sandbox"
    );
}

#[test]
fn tenant_wide_list_widens_sandbox_only_for_authorized_readers() {
    let service = service();
    store_episode(&service, "tenant-a", "the parser shipped");

    // (a) A `None`-scoped reader WITH `memory:tenant_admin` + `tenant_wide`
    //     counts the episode from the other sandbox.
    let admin = reader("tenant-a", &["memory:read", SCOPE_TENANT_ADMIN], true);
    let page = service
        .list_memory(&admin, &list(true))
        .expect("an elevated tenant-wide list is allowed");
    assert_eq!(
        page.total, 1,
        "tenant-wide admin list must count the other-sandbox episode"
    );

    // (a-neg) The same reader without `tenant_wide` stays sandboxed and sees none.
    let scoped = service
        .list_memory(&admin, &list(false))
        .expect("a normal list is always allowed");
    assert_eq!(
        scoped.total, 0,
        "a None-scoped reader without tenant_wide must stay sandboxed"
    );

    // (b) A `None`-scoped reader WITHOUT the elevated scope is denied.
    let unprivileged = reader("tenant-a", &["memory:read"], true);
    let error = service
        .list_memory(&unprivileged, &list(true))
        .expect_err("tenant_wide without the elevated scope must be denied");
    assert!(matches!(error, MemoryError::Forbidden { .. }));
}
