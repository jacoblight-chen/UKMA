//! M9-S05: maintenance algorithms (ADR-066).
//!
//! The worker drives these; the tests assert the two properties that make the
//! worker's retry logic safe — every algorithm is idempotent, and the ones that
//! only report do not mutate.

use std::sync::Arc;

use memory_domain::domain::{
    BeginReconsolidation, EpisodeInput, EpisodeOutcome, EpisodeType, MemoryKind, Ref, StoreEpisode,
};
use memory_domain::jobs::JobKind;
use memory_domain::service::{FixedClock, MemoryService, TranslationCachePort};
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

const TENANT: &str = "tenant-m";
const PROJECT: &str = "project-m";
const SESSION: &str = "session-m";
const AGENT: &str = "agent-m";

fn context() -> RequestContext {
    RequestContext {
        request_id: "req-m".into(),
        trace_id: "trace-m".into(),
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
        idempotency_key: Some("idem-m".into()),
        expected_etag: None,
        delegation_token: None,
    }
}

fn service_at(now: i64) -> Arc<MemoryService> {
    Arc::new(MemoryService::new().with_clock(Arc::new(FixedClock::new(now))))
}

fn store_episode(
    service: &MemoryService,
    summary: &str,
    body: &str,
) -> memory_domain::domain::ChangeReceipt {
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
                    key_facts: vec![body.into()],
                    outcome: EpisodeOutcome::Success,
                    importance_score: 0.7,
                    evidence: Vec::new(),
                    source_refs: Vec::new(),
                    language: String::new(),
                },
            },
        )
        .expect("episode stored")
}

#[test]
fn availability_and_gaps_agree() {
    let service = MemoryService::new();
    let mut available = 0;
    for kind in JobKind::ALL {
        let is_available = service.maintenance_available(kind);
        let gap = service.maintenance_gap(kind);
        assert_eq!(
            is_available,
            gap.is_none(),
            "{} must either run or explain itself",
            kind.as_str()
        );
        if is_available {
            available += 1;
        }
    }
    // The default service wires no ports, so the two port-gated kinds and the
    // watch-refresh kind (a loud refusal in the domain, ADR-084) are
    // unavailable; the other seven always run.
    assert_eq!(available, 7, "seven of the ten kinds are implemented");
    assert_eq!(
        service.maintenance_gap(JobKind::Consolidation),
        Some("consolidation needs a ConsolidationPort; the domain never calls a model (ADR-065)")
    );
    assert_eq!(
        service.maintenance_gap(JobKind::TranslationCacheWarm),
        Some(
            "no TranslationCachePort is attached: attach InMemoryTranslationCache (or a \
             model-backed cache) to enable this kind (ML-A6)"
        )
    );
}

/// ML-A6 (supersedes the OP-C1 pin): an implementation now exists
/// (`InMemoryTranslationCache`), but a service with **no cache attached**
/// still refuses the kind loudly. This pins the three halves: the gap names
/// what is missing (an attached cache), the run refuses with
/// `CapabilityUnavailable` rather than succeeding as a no-op, and the seam
/// works the moment a host attaches a port.
#[test]
fn translation_cache_warm_is_unavailable_without_an_attached_cache() {
    let service = MemoryService::new();
    assert!(!service.maintenance_available(JobKind::TranslationCacheWarm));
    let gap = service
        .maintenance_gap(JobKind::TranslationCacheWarm)
        .expect("the kind must explain itself");
    assert!(gap.contains("no TranslationCachePort is attached"), "{gap}");
    let refusal = service
        .run_maintenance(JobKind::TranslationCacheWarm, 1_700_000_100)
        .expect_err("an unwired port must refuse, never no-op");
    assert!(
        matches!(
            refusal,
            memory_domain::MemoryError::CapabilityUnavailable { .. }
        ),
        "{refusal:?}"
    );
    assert!(
        refusal.to_string().contains("TranslationCachePort"),
        "{refusal}"
    );

    // Positive: a host that does attach a port gets the job it asks for.
    struct CountingCache;
    impl memory_domain::service::TranslationCachePort for CountingCache {
        fn warm(
            &self,
            language: &str,
            _now: i64,
            _seeds: &[memory_domain::service::TranslationSeed],
        ) -> memory_domain::domain::Result<u64> {
            Ok(language.len() as u64)
        }
    }
    let wired = MemoryService::new().with_translation_cache(Arc::new(CountingCache));
    assert!(wired.maintenance_available(JobKind::TranslationCacheWarm));
    assert!(wired
        .maintenance_gap(JobKind::TranslationCacheWarm)
        .is_none());
    let report = wired
        .run_maintenance(JobKind::TranslationCacheWarm, 1_700_000_100)
        .expect("a wired port makes the kind runnable");
    assert_eq!(report.touched, 2, "{report:?}");
}

/// ML-A6 (positive): the shipped in-process cache makes the kind runnable on
/// a default service — an empty cache warms to zero, never an error, and the
/// report names the working language it warmed.
#[test]
fn the_in_memory_translation_cache_makes_the_kind_runnable() {
    let cache = Arc::new(memory_domain::translation_cache::InMemoryTranslationCache::new());
    let service = MemoryService::new().with_translation_cache(cache.clone());
    assert!(service.maintenance_available(JobKind::TranslationCacheWarm));
    let report = service
        .run_maintenance(JobKind::TranslationCacheWarm, 1_700_000_100)
        .expect("an attached cache makes the kind runnable");
    assert_eq!(report.touched, 0, "an empty cache warms to zero");
    assert!(report.summary.contains("translation entries"), "{report:?}");
    // A put entry then warms as a count for its source language.
    let key = memory_domain::language::TranslationCacheKey::new(
        "sha256:abc",
        "en",
        "zh",
        "review-extraction-v1",
        "tenant-a␟project-b",
        "rev-1",
    )
    .expect("complete key");
    cache.put(&key, "訂單", 1_700_000_000).expect("put");
    let report = service
        .run_maintenance(JobKind::TranslationCacheWarm, 1_700_000_100)
        .expect("second run");
    assert_eq!(report.touched, 1, "{report:?}");
    assert!(report.summary.contains("`en`"), "{report:?}");
}

#[test]
fn a_maintenance_run_is_idempotent() {
    let service = service_at(1_700_000_000);
    store_episode(&service, "the build uses sqlite", "sqlite");
    for kind in JobKind::ALL {
        if !service.maintenance_available(kind) {
            continue;
        }
        let first = service
            .run_maintenance(kind, 1_700_000_100)
            .expect("first run");
        let second = service
            .run_maintenance(kind, 1_700_000_100)
            .expect("second run");
        assert_eq!(
            first.touched,
            second.touched,
            "{} must reach the same answer twice",
            kind.as_str()
        );
        assert!(
            first.checkpoint.is_some(),
            "{} records a checkpoint",
            kind.as_str()
        );
    }
}

#[test]
fn the_entropy_scan_reports_without_mutating() {
    let service = service_at(1_700_000_000);
    // Highly repetitive body above the candidate threshold.
    let body = "the same sentence about the deployment pipeline. ".repeat(64);
    store_episode(&service, "a long redundant note", &body);
    let before = service
        .memory_stats(&context(), &memory_domain::domain::GetMemoryStats)
        .expect("stats");
    let report = service
        .run_maintenance(JobKind::EntropyCandidateScan, 1_700_000_100)
        .expect("scan");
    assert!(report.touched >= 1, "{report:?}");
    let after = service
        .memory_stats(&context(), &memory_domain::domain::GetMemoryStats)
        .expect("stats");
    assert_eq!(
        before.total, after.total,
        "a scan never creates or removes records"
    );
    assert_eq!(before.total, after.total);
}

#[test]
fn an_unavailable_kind_reports_the_missing_port() {
    let service = service_at(1_700_000_000);
    for kind in [JobKind::Consolidation, JobKind::TranslationCacheWarm] {
        let error = service
            .run_maintenance(kind, 1_700_000_100)
            .expect_err("no algorithm");
        assert!(
            matches!(
                error,
                memory_domain::MemoryError::CapabilityUnavailable { .. }
            ),
            "{}: {error:?}",
            kind.as_str()
        );
    }
}

#[test]
fn the_reconsolidation_closer_only_closes_due_windows() {
    let clock = Arc::new(FixedClock::new(1_700_000_000));
    let service = Arc::new(MemoryService::new().with_clock(clock.clone()));
    let receipt = store_episode(&service, "the sky is blue", "blue");
    let reference = Ref::new(&receipt.resource_id, MemoryKind::Episodic, &receipt.etag);
    let etag = service
        .retrieve(
            &context(),
            &memory_domain::domain::RetrieveMemory {
                memory: reference.clone(),
                detail: memory_domain::domain::DetailLevel::Title,
                max_tokens: 1000,
            },
        )
        .map(|view| view.version)
        .expect("retrieve");

    service
        .begin_reconsolidation(
            &context(),
            &BeginReconsolidation {
                fact: Ref::new(&reference.id, MemoryKind::Episodic, &etag),
                expected_etag: etag.clone(),
                window_hours: Some(1.0),
            },
        )
        .expect("window opened");

    // One hour later the window is still open: nothing is closed.
    clock.advance(3_600);
    let early = service
        .run_maintenance(JobKind::ReconsolidationClose, 1_700_003_600)
        .expect("close");
    assert_eq!(early.touched, 0, "{early:?}");

    // Past the labile period the window closes, exactly once.
    let late = service
        .run_maintenance(JobKind::ReconsolidationClose, 1_700_000_000 + 7_200)
        .expect("close");
    assert_eq!(late.touched, 1, "{late:?}");
    let again = service
        .run_maintenance(JobKind::ReconsolidationClose, 1_700_000_000 + 7_201)
        .expect("close");
    assert_eq!(again.touched, 0, "closing twice is a no-op");
}

#[test]
fn the_retention_ladder_reports_stages_without_mutating() {
    let service = service_at(1_700_000_000);
    let receipt = store_episode(&service, "a sub-agent episode", "body");

    // Young episode: full text stage, nothing due.
    let early = service
        .retention_ladder_scan(1_700_000_000 + 3_600)
        .expect("scan");
    assert_eq!(early.touched, 0, "{early:?}");
    assert!(early.summary.contains("1 full"), "{early:?}");

    // Past 24h: facts-only stage; the scan reports but never mutates.
    let before = service
        .memory_stats(&context(), &memory_domain::domain::GetMemoryStats)
        .expect("stats");
    let mid = service
        .retention_ladder_scan(1_700_000_000 + 25 * 3_600)
        .expect("scan");
    assert_eq!(mid.touched, 1, "{mid:?}");
    assert!(mid.summary.contains("1 facts-only"), "{mid:?}");
    let after = service
        .memory_stats(&context(), &memory_domain::domain::GetMemoryStats)
        .expect("stats");
    assert_eq!(
        before.total, after.total,
        "the ladder scan is advisory and never mutates"
    );

    // Past 7 days and never referenced: purge candidate.
    let late = service
        .retention_ladder_scan(1_700_000_000 + 8 * 7 * 24 * 3_600)
        .expect("scan");
    assert!(late.summary.contains("1 purge candidates"), "{late:?}");

    // A re-reference past the horizon retains the record instead.
    service
        .mark_episode_referenced(&receipt.resource_id, 1_700_000_000 + 8 * 7 * 24 * 3_600 - 1)
        .expect("mark referenced");
    let retained = service
        .retention_ladder_scan(1_700_000_000 + 8 * 7 * 24 * 3_600)
        .expect("scan");
    assert!(
        retained.summary.contains("1 retained by reference"),
        "{retained:?}"
    );
    assert!(
        retained.summary.contains("0 purge candidates"),
        "{retained:?}"
    );
}

#[test]
fn mark_referenced_refuses_unknown_records_and_future_instants() {
    let service = service_at(1_700_000_000);
    let receipt = store_episode(&service, "an episode", "body");

    // Unknown id: NOT_FOUND, never a silent no-op.
    let error = service
        .mark_episode_referenced("mem:does:not:exist", 1_700_000_000)
        .expect_err("unknown record");
    assert_eq!(error.code(), "NOT_FOUND");

    // An instant before creation is refused (InvalidInstant maps to the
    // INVALID_ARGUMENT wire code).
    let error = service
        .mark_episode_referenced(&receipt.resource_id, 1_699_999_999)
        .expect_err("before creation");
    assert_eq!(error.code(), "INVALID_ARGUMENT");
}
