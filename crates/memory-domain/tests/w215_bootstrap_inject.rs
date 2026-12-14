//! W-2.15 (ADR-INT-009): `namespace.bootstrap_inject` static-injection-set
//! golden.
//!
//! The injection set is the bootstrap file set (AGENTS / TOOLS / IDENTITY)
//! plus profile, skill catalog, memory catalog and SOUL. The profile, skill
//! catalog and memory catalog share a 4000-token budget (truncated
//! deterministically on overflow); **SOUL is appended in full and is
//! out-of-budget** (it never counts toward `budget_used`). The SOUL is read
//! from `soul.md` with a 5s timeout; on timeout it falls back to the local
//! `soul.md` (`SoulSource::LocalFallback`); if that is empty there is no
//! SOUL block (`SoulSource::Absent`).

use std::sync::Arc;

use memory_domain::domain::{BootstrapInject, MemoryError};
use memory_domain::service::{BootstrapSource, FixedClock, MemoryService, SoulSource};
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

/// A controlled source of the static injection content.
#[derive(Clone)]
struct FakeSource {
    agents: Option<String>,
    tools: Option<String>,
    identity: Option<String>,
    profile: Option<String>,
    skill_catalog: Option<String>,
    memory_catalog: Option<String>,
    soul: SoulSource,
}

impl BootstrapSource for FakeSource {
    fn agents(&self) -> Option<String> {
        self.agents.clone()
    }
    fn tools(&self) -> Option<String> {
        self.tools.clone()
    }
    fn identity(&self) -> Option<String> {
        self.identity.clone()
    }
    fn profile(&self) -> Option<String> {
        self.profile.clone()
    }
    fn skill_catalog(&self) -> Option<String> {
        self.skill_catalog.clone()
    }
    fn memory_catalog(&self) -> Option<String> {
        self.memory_catalog.clone()
    }
    fn soul(&self) -> SoulSource {
        self.soul.clone()
    }
}

/// A context carrying `namespace:write` (the scope the op requires).
fn ctx(scopes: Vec<&str>) -> RequestContext {
    RequestContext {
        request_id: "req-w215".into(),
        trace_id: "tr-w215".into(),
        scope: ScopeRef {
            tenant_id: "t1".into(),
            project_id: "p1".into(),
            repo_id: None,
            workspace_id: None,
            agent_id: Some("a1".into()),
            session_id: None,
        },
        principal_id: "user".into(),
        scopes: scopes.into_iter().map(|s| s.to_string()).collect(),
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    }
}

fn req(namespace_ref: &str, budget: u32) -> BootstrapInject {
    BootstrapInject {
        namespace_ref: namespace_ref.to_string(),
        budget,
        expected_etag: None,
    }
}

/// A source with every bootstrap block present and comfortably in-budget.
fn full_source(soul: SoulSource) -> FakeSource {
    FakeSource {
        agents: Some("agents".to_string()),
        tools: Some("tools".to_string()),
        identity: Some("identity".to_string()),
        profile: Some("profile".to_string()),
        skill_catalog: Some("skill".to_string()),
        memory_catalog: Some("memory".to_string()),
        soul,
    }
}

/// (a) With SOUL (remote read succeeded): the `soul` block is appended
/// last, out-of-budget, and `soul_provenance` is `remote`.
#[test]
fn with_soul_remote_is_appended_out_of_budget() {
    let service = MemoryService::new()
        .with_clock(Arc::new(FixedClock::new(0)))
        .with_bootstrap_source(Arc::new(full_source(SoulSource::Remote(
            "soul content".to_string(),
        ))));
    let ctx = ctx(vec!["namespace:write"]);
    let res = service
        .bootstrap_inject(&ctx, &req("viking://~/bootstrap", 4000))
        .unwrap();
    assert!(res.injected);
    assert_eq!(res.soul_provenance, "remote");
    // Order: agents, tools, identity, profile, skill_catalog, memory_catalog,
    // soul (7 blocks).
    assert_eq!(res.blocks.len(), 7);
    assert_eq!(res.blocks[0].name, "agents");
    assert_eq!(res.blocks[6].name, "soul");
    assert_eq!(res.blocks[6].content, "soul content");
    assert!(!res.blocks[6].in_budget);
    // The in-budget blocks carry the budget flag.
    assert!(res.blocks[3].in_budget);
    // budget_used counts only the in-budget blocks (2 + 2 + 2 = 6).
    assert_eq!(res.budget_used, 6);
}

/// (b) Without SOUL (absent): no `soul` block, `soul_provenance` is `absent`,
/// and the other blocks are still present.
#[test]
fn without_soul_absent_has_no_soul_block() {
    let service = MemoryService::new()
        .with_clock(Arc::new(FixedClock::new(0)))
        .with_bootstrap_source(Arc::new(full_source(SoulSource::Absent)));
    let ctx = ctx(vec!["namespace:write"]);
    let res = service
        .bootstrap_inject(&ctx, &req("viking://~/bootstrap", 4000))
        .unwrap();
    assert!(res.injected);
    assert_eq!(res.soul_provenance, "absent");
    // 6 blocks (no soul).
    assert_eq!(res.blocks.len(), 6);
    assert!(
        !res.blocks.iter().any(|block| block.name == "soul"),
        "no soul block when absent"
    );
}

/// (c) Timeout fallback: `soul.md` timed out and the local fallback has
/// content → the `soul` block is present and `soul_provenance` is
/// `local_fallback`.
#[test]
fn timeout_fallback_produces_local_soul_provenance() {
    let service = MemoryService::new()
        .with_clock(Arc::new(FixedClock::new(0)))
        .with_bootstrap_source(Arc::new(full_source(SoulSource::LocalFallback(
            "local soul".to_string(),
        ))));
    let ctx = ctx(vec!["namespace:write"]);
    let res = service
        .bootstrap_inject(&ctx, &req("viking://~/bootstrap", 4000))
        .unwrap();
    assert!(res.injected);
    assert_eq!(res.soul_provenance, "local_fallback");
    let soul = res
        .blocks
        .iter()
        .find(|block| block.name == "soul")
        .unwrap();
    assert_eq!(soul.content, "local soul");
    assert!(!soul.in_budget);
}

/// (d) Budget: oversized profile / skill catalog / memory catalog → the
/// in-budget blocks are truncated and `budget_used` saturates at the budget.
#[test]
fn budget_truncates_in_budget_blocks() {
    let source = FakeSource {
        agents: None,
        tools: None,
        identity: None,
        profile: Some("p".repeat(40_000)),
        skill_catalog: Some("s".repeat(40_000)),
        memory_catalog: Some("m".repeat(40_000)),
        soul: SoulSource::Absent,
    };
    let service = MemoryService::new()
        .with_clock(Arc::new(FixedClock::new(0)))
        .with_bootstrap_source(Arc::new(source));
    let ctx = ctx(vec!["namespace:write"]);
    let res = service
        .bootstrap_inject(&ctx, &req("viking://~/bootstrap", 4000))
        .unwrap();
    assert!(res.injected);
    // budget_used saturates at the budget (4000).
    assert_eq!(res.budget_used, 4000);
    // The profile is truncated to the first 4000 tokens (16000 chars).
    let profile = res
        .blocks
        .iter()
        .find(|block| block.name == "profile")
        .unwrap();
    assert_eq!(profile.content.len(), 16_000);
    assert!(profile.content.chars().all(|c| c == 'p'));
    // The later in-budget blocks get no remaining budget (empty content).
    let skill = res
        .blocks
        .iter()
        .find(|block| block.name == "skill_catalog")
        .unwrap();
    assert!(skill.content.is_empty());
}

/// (e) An empty `namespace_ref` is a named refusal.
#[test]
fn empty_namespace_ref_is_named_refusal() {
    let service = MemoryService::new()
        .with_clock(Arc::new(FixedClock::new(0)))
        .with_bootstrap_source(Arc::new(full_source(SoulSource::Absent)));
    let ctx = ctx(vec!["namespace:write"]);
    let err = service.bootstrap_inject(&ctx, &req("", 4000)).unwrap_err();
    match err {
        MemoryError::InvalidArgument { field, .. } => assert_eq!(field, "namespace_ref"),
        other => panic!("expected InvalidArgument, got {other:?}"),
    }
}

/// (f) Missing `namespace:write` scope is a named refusal.
#[test]
fn missing_scope_is_forbidden() {
    let service = MemoryService::new()
        .with_clock(Arc::new(FixedClock::new(0)))
        .with_bootstrap_source(Arc::new(full_source(SoulSource::Absent)));
    let ctx = ctx(vec!["memory:read"]);
    let err = service
        .bootstrap_inject(&ctx, &req("viking://~/bootstrap", 4000))
        .unwrap_err();
    match err {
        MemoryError::Forbidden { .. } => {}
        other => panic!("expected Forbidden, got {other:?}"),
    }
}

/// (g) Without a source wired, the injection set is empty (`injected: false`).
#[test]
fn absent_source_yields_empty_injection() {
    let service = MemoryService::new().with_clock(Arc::new(FixedClock::new(0)));
    let ctx = ctx(vec!["namespace:write"]);
    let res = service
        .bootstrap_inject(&ctx, &req("viking://~/bootstrap", 4000))
        .unwrap();
    assert!(!res.injected);
    assert!(res.blocks.is_empty());
    assert_eq!(res.soul_provenance, "absent");
}

/// (h) An idempotent replay (same key + same content) returns the stored
/// receipt (empty blocks, the stored revision/etag, `injected: true`).
#[test]
fn idempotent_replay_returns_stored_receipt() {
    let service = MemoryService::new()
        .with_clock(Arc::new(FixedClock::new(0)))
        .with_bootstrap_source(Arc::new(full_source(SoulSource::Absent)));
    let mut ctx = ctx(vec!["namespace:write"]);
    ctx.idempotency_key = Some("idem-w215".into());
    let request = req("viking://~/bootstrap", 4000);
    let first = service.bootstrap_inject(&ctx, &request).unwrap();
    assert!(first.injected);
    assert!(!first.blocks.is_empty());
    let replay = service.bootstrap_inject(&ctx, &request).unwrap();
    assert!(replay.injected);
    assert!(replay.blocks.is_empty());
    assert_eq!(replay.revision, first.revision);
    assert_eq!(replay.etag, first.etag);
}

/// (i) A `expected_etag` that does not match the current etag is a named
/// refusal (optimistic-concurrency CAS).
#[test]
fn etag_mismatch_is_named_refusal() {
    let service = MemoryService::new()
        .with_clock(Arc::new(FixedClock::new(0)))
        .with_bootstrap_source(Arc::new(full_source(SoulSource::Absent)));
    let ctx = ctx(vec!["namespace:write"]);
    // First injection establishes the resource's etag.
    let _ = service
        .bootstrap_inject(&ctx, &req("viking://~/bootstrap", 4000))
        .unwrap();
    // A second injection with a mismatching expected_etag is refused.
    let mismatch = BootstrapInject {
        namespace_ref: "viking://~/bootstrap".to_string(),
        budget: 4000,
        expected_etag: Some("bogus".to_string()),
    };
    let err = service.bootstrap_inject(&ctx, &mismatch).unwrap_err();
    match err {
        MemoryError::EtagMismatch { .. } => {}
        other => panic!("expected EtagMismatch, got {other:?}"),
    }
}
