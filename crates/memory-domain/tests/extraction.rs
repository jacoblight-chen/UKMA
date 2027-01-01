//! M9-S04 / G-MC3: extraction proposals (ADR-065, MAPI-34..36).
//!
//! The properties that matter:
//! - recording an extraction never edits memory;
//! - a proposal is inert until accepted, and a decision is final;
//! - acceptance goes through the ordinary revision machinery, so an accepted
//!   proposal on an existing claim is an update, not a duplicate;
//! - the diff is a *prediction*, computed without writing;
//! - an extraction is scoped: another tenant cannot see or review it.

use memory_domain::domain::{
    ExtractionDiffRequest, ExtractionProposal, ExtractionReviewDecision, ListMemoryQuery,
    MemoryKind, PageRequest, ReviewExtraction, StoreExtraction,
};
use memory_domain::persistence::MemoryPersistence;
use memory_domain::service::MemoryService;
use memory_domain::MemoryError;
use serde_json::json;
use storage_ports::testing::InMemoryMetadata;
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

const TENANT: &str = "tenant-x";
const PROJECT: &str = "project-x";
const AGENT: &str = "agent-x";

fn context(tenant: &str) -> RequestContext {
    RequestContext {
        request_id: "req-x".into(),
        trace_id: "trace-x".into(),
        scope: ScopeRef {
            tenant_id: tenant.into(),
            project_id: PROJECT.into(),
            repo_id: None,
            workspace_id: None,
            agent_id: Some(AGENT.into()),
            session_id: Some("session-x".into()),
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

/// A context carrying a single `memory:write` scope plus an idempotency key.
fn key_context(tenant: &str, key: &str) -> RequestContext {
    let mut ctx = context(tenant);
    ctx.scopes = vec!["memory:read".to_string(), "memory:write".to_string()];
    ctx.idempotency_key = Some(key.to_string());
    ctx
}

fn proposal(key: &str, content: &str) -> ExtractionProposal {
    ExtractionProposal {
        kind: "semantic".into(),
        key: key.into(),
        payload: match json!({ "content": content }) {
            serde_json::Value::Object(map) => map,
            _ => unreachable!("object literal"),
        },
        confidence: 0.9,
        translation: None,
    }
}

fn store(service: &MemoryService, proposals: Vec<ExtractionProposal>) -> String {
    service
        .store_extraction(
            &context(TENANT),
            &StoreExtraction {
                source: "session".into(),
                session_id: Some("session-x".into()),
                proposals,
            },
        )
        .expect("extraction recorded")
        .extraction_id
}

fn live_items(service: &MemoryService) -> u32 {
    service
        .list_memory(
            &context(TENANT),
            &ListMemoryQuery {
                kinds: Vec::new(),
                page: PageRequest {
                    cursor: None,
                    limit: 100,
                },
                tenant_wide: false,
            },
        )
        .expect("list")
        .total as u32
}

#[test]
fn an_accepted_translation_becomes_searchable_and_is_not_duplicated() {
    use memory_domain::domain::{MemoryQuery, SearchMemory};

    let service = MemoryService::new();
    // An extractor proposes the English claim with an authorized translation.
    let mut first = proposal("sky", "the sky is blue");
    first.translation = Some(memory_domain::extraction::TranslationProposal {
        language: "zh-Hant".into(),
        text: "天空是蓝色的".into(),
        translator_version: "translator-1".into(),
    });
    let extraction = store(&service, vec![first]);
    let receipt = service
        .review_extraction(
            &context(TENANT),
            &ReviewExtraction {
                extraction_id: extraction.clone(),
                decisions: vec![ExtractionReviewDecision {
                    proposal_id: format!("{extraction}:0"),
                    accept: true,
                    reason: None,
                }],
            },
        )
        .expect("review");
    assert_eq!(receipt.applied[0].change, "created");

    // The translation is now a real producer: a query in the translated
    // language retrieves the claim through the index.
    let hits = service
        .search(
            &context(TENANT),
            &SearchMemory {
                query: MemoryQuery {
                    query: "天空".into(),
                    kinds: Vec::new(),
                    language: None,
                    after: None,
                    before: None,
                    min_trust: None,
                    max_results: 10,
                    detail: memory_domain::domain::DetailLevel::Title,
                    max_tokens: 4000,
                    rerank: Some("off".into()),
                    namespaces: Vec::new(),
                    plan: false,
                    tenant_wide: false,
                },
            },
        )
        .expect("search");
    assert_eq!(hits.items.len(), 1, "the translation must be indexed");

    // A second extraction of the same claim carrying a translation of the
    // same language does not duplicate it.
    let mut repeat = proposal("sky", "the sky is very blue");
    repeat.translation = Some(memory_domain::extraction::TranslationProposal {
        language: "zh-Hant".into(),
        text: "天空非常蓝".into(),
        translator_version: "translator-2".into(),
    });
    let second = store(&service, vec![repeat]);
    service
        .review_extraction(
            &context(TENANT),
            &ReviewExtraction {
                extraction_id: second.clone(),
                decisions: vec![ExtractionReviewDecision {
                    proposal_id: format!("{second}:0"),
                    accept: true,
                    reason: None,
                }],
            },
        )
        .expect("review");
    let hits = service
        .search(
            &context(TENANT),
            &SearchMemory {
                query: MemoryQuery {
                    query: "天空".into(),
                    kinds: Vec::new(),
                    language: None,
                    after: None,
                    before: None,
                    min_trust: None,
                    max_results: 10,
                    detail: memory_domain::domain::DetailLevel::Title,
                    max_tokens: 4000,
                    rerank: Some("off".into()),
                    namespaces: Vec::new(),
                    plan: false,
                    tenant_wide: false,
                },
            },
        )
        .expect("search");
    assert_eq!(hits.items.len(), 1, "one claim, not a duplicate");
}

#[test]
fn recording_an_extraction_changes_no_memory() {
    let service = MemoryService::new();
    let before = live_items(&service);
    let extraction = store(&service, vec![proposal("sky", "the sky is blue")]);
    assert_eq!(live_items(&service), before, "recording is inert");
    assert!(!extraction.is_empty());
}

#[test]
fn accepting_creates_then_updates_the_same_claim() {
    let service = MemoryService::new();
    let extraction = store(&service, vec![proposal("sky", "the sky is blue")]);
    let receipt = service
        .review_extraction(
            &context(TENANT),
            &ReviewExtraction {
                extraction_id: extraction.clone(),
                decisions: vec![ExtractionReviewDecision {
                    proposal_id: format!("{extraction}:0"),
                    accept: true,
                    reason: None,
                }],
            },
        )
        .expect("review");
    assert_eq!(receipt.accepted, 1);
    assert_eq!(receipt.applied[0].change, "created");
    assert_eq!(receipt.state, "applied");
    assert_eq!(live_items(&service), 1);

    // A second extraction of the same claim updates that record, not a copy.
    let second = store(&service, vec![proposal("sky", "the sky is very blue")]);
    let receipt = service
        .review_extraction(
            &context(TENANT),
            &ReviewExtraction {
                extraction_id: second.clone(),
                decisions: vec![ExtractionReviewDecision {
                    proposal_id: format!("{second}:0"),
                    accept: true,
                    reason: None,
                }],
            },
        )
        .expect("review");
    assert_eq!(receipt.applied[0].change, "updated");
    assert_eq!(live_items(&service), 1, "the claim was reused");
}

#[test]
fn rejecting_leaves_memory_untouched() {
    let service = MemoryService::new();
    let extraction = store(&service, vec![proposal("sky", "the sky is blue")]);
    let receipt = service
        .review_extraction(
            &context(TENANT),
            &ReviewExtraction {
                extraction_id: extraction.clone(),
                decisions: vec![ExtractionReviewDecision {
                    proposal_id: format!("{extraction}:0"),
                    accept: false,
                    reason: Some("model noise".into()),
                }],
            },
        )
        .expect("review");
    assert_eq!(receipt.rejected, 1);
    assert_eq!(receipt.state, "rejected");
    assert_eq!(live_items(&service), 0);
}

#[test]
fn a_decision_is_final() {
    let service = MemoryService::new();
    let extraction = store(&service, vec![proposal("sky", "the sky is blue")]);
    let decision = ReviewExtraction {
        extraction_id: extraction.clone(),
        decisions: vec![ExtractionReviewDecision {
            proposal_id: format!("{extraction}:0"),
            accept: true,
            reason: None,
        }],
    };
    service
        .review_extraction(&context(TENANT), &decision)
        .expect("first review");
    let error = service
        .review_extraction(&context(TENANT), &decision)
        .expect_err("second review");
    assert!(
        matches!(error, memory_domain::MemoryError::StateConflict { .. }),
        "{error:?}"
    );
    assert_eq!(live_items(&service), 1, "the failed review wrote nothing");
}

#[test]
fn the_diff_predicts_create_update_and_noop() {
    let service = MemoryService::new();
    let extraction = store(&service, vec![proposal("sky", "the sky is blue")]);
    let diff = service
        .extraction_diff(
            &context(TENANT),
            &ExtractionDiffRequest {
                extraction_id: extraction.clone(),
            },
        )
        .expect("diff");
    assert_eq!(diff.entries.len(), 1);
    assert_eq!(diff.entries[0].change, "create");
    assert_eq!(diff.entries[0].before_etag, None);
    assert_eq!(
        live_items(&service),
        0,
        "the diff is a prediction, not a write"
    );

    service
        .review_extraction(
            &context(TENANT),
            &ReviewExtraction {
                extraction_id: extraction.clone(),
                decisions: vec![ExtractionReviewDecision {
                    proposal_id: format!("{extraction}:0"),
                    accept: true,
                    reason: None,
                }],
            },
        )
        .expect("review");

    // Same body again: a noop, and an empty prospective diff once decided.
    let same = store(&service, vec![proposal("sky", "the sky is blue")]);
    let diff = service
        .extraction_diff(
            &context(TENANT),
            &ExtractionDiffRequest {
                extraction_id: same.clone(),
            },
        )
        .expect("diff");
    assert_eq!(diff.entries[0].change, "noop");
    assert!(diff.entries[0].before_etag.is_some());
}

#[test]
fn an_extraction_is_tenant_scoped() {
    let service = MemoryService::new();
    let extraction = store(&service, vec![proposal("sky", "the sky is blue")]);
    let error = service
        .review_extraction(
            &context("tenant-other"),
            &ReviewExtraction {
                extraction_id: extraction,
                decisions: vec![ExtractionReviewDecision {
                    proposal_id: "whatever".into(),
                    accept: true,
                    reason: None,
                }],
            },
        )
        .expect_err("foreign tenant");
    assert!(
        matches!(error, memory_domain::MemoryError::NotFound { .. }),
        "a foreign tenant sees NOT_FOUND, not FORBIDDEN: {error:?}"
    );
}

#[test]
fn a_missing_write_scope_is_forbidden() {
    let service = MemoryService::new();
    let extraction = store(&service, vec![proposal("sky", "the sky is blue")]);
    let mut read_only = context(TENANT);
    read_only.scopes = vec!["memory:read".into()];
    let error = service
        .review_extraction(
            &read_only,
            &ReviewExtraction {
                extraction_id: extraction,
                decisions: vec![ExtractionReviewDecision {
                    proposal_id: "whatever".into(),
                    accept: true,
                    reason: None,
                }],
            },
        )
        .expect_err("read-only reviewer");
    assert!(
        matches!(error, memory_domain::MemoryError::Forbidden { .. }),
        "{error:?}"
    );
}

#[test]
fn an_oversized_extraction_is_a_resource_limit() {
    let service = MemoryService::new();
    let proposals = (0..65)
        .map(|index| proposal(&format!("k{index}"), "body"))
        .collect();
    let error = service
        .store_extraction(
            &context(TENANT),
            &StoreExtraction {
                source: "session".into(),
                session_id: None,
                proposals,
            },
        )
        .expect_err("too many proposals");
    assert!(
        matches!(error, memory_domain::MemoryError::ResourceLimit { .. }),
        "{error:?}"
    );
}

#[test]
fn an_out_of_range_confidence_is_rejected() {
    let service = MemoryService::new();
    let mut bad = proposal("sky", "body");
    bad.confidence = 1.5;
    let error = service
        .store_extraction(
            &context(TENANT),
            &StoreExtraction {
                source: "session".into(),
                session_id: None,
                proposals: vec![bad],
            },
        )
        .expect_err("bad confidence");
    assert!(
        matches!(error, memory_domain::MemoryError::InvalidArgument { .. }),
        "{error:?}"
    );
}

#[test]
fn an_unknown_kind_is_rejected() {
    let service = MemoryService::new();
    let mut bad = proposal("sky", "body");
    bad.kind = "telepathic".into();
    let error = service
        .store_extraction(
            &context(TENANT),
            &StoreExtraction {
                source: "session".into(),
                session_id: None,
                proposals: vec![bad],
            },
        )
        .expect_err("unknown kind");
    assert!(
        matches!(error, memory_domain::MemoryError::InvalidArgument { .. }),
        "{error:?}"
    );
}

#[test]
fn an_accepted_proposal_keeps_its_kind() {
    let service = MemoryService::new();
    let mut procedural = proposal("deploy", "run the deploy script");
    procedural.kind = MemoryKind::Procedural.as_str().to_string();
    let extraction = store(&service, vec![procedural]);
    service
        .review_extraction(
            &context(TENANT),
            &ReviewExtraction {
                extraction_id: extraction.clone(),
                decisions: vec![ExtractionReviewDecision {
                    proposal_id: format!("{extraction}:0"),
                    accept: true,
                    reason: None,
                }],
            },
        )
        .expect("review");
    let listed = service
        .list_memory(
            &context(TENANT),
            &ListMemoryQuery {
                kinds: vec![MemoryKind::Procedural],
                page: PageRequest {
                    cursor: None,
                    limit: 10,
                },
                tenant_wide: false,
            },
        )
        .expect("list");
    assert_eq!(listed.total, 1, "the item keeps the proposed kind");
}

fn review(extraction: &str, accept: bool, reason: Option<&str>) -> ReviewExtraction {
    ReviewExtraction {
        extraction_id: extraction.to_string(),
        decisions: vec![ExtractionReviewDecision {
            proposal_id: format!("{extraction}:0"),
            accept,
            reason: reason.map(str::to_string),
        }],
    }
}

// -- Idempotent replay of `memory.review_extraction` --------------------------

/// Positive: the same key + params replays the stored receipt byte-identical
/// without re-applying the decisions.
#[test]
fn a_review_replay_returns_the_identical_receipt_without_reapplying() {
    let service = MemoryService::new();
    let extraction = store(&service, vec![proposal("sky", "the sky is blue")]);
    let first = service
        .review_extraction(
            &key_context(TENANT, "k-replay"),
            &review(&extraction, true, None),
        )
        .expect("review");
    assert_eq!(first.accepted, 1);

    let replay = service
        .review_extraction(
            &key_context(TENANT, "k-replay"),
            &review(&extraction, true, None),
        )
        .expect("replay");
    assert_eq!(first, replay, "the replay must be byte-identical");
    assert_eq!(live_items(&service), 1, "a replay must not re-apply");
}

/// Negative: the same key with different decisions is a conflict.
#[test]
fn the_same_key_with_different_decisions_conflicts() {
    let service = MemoryService::new();
    let extraction = store(&service, vec![proposal("sky", "the sky is blue")]);
    service
        .review_extraction(
            &key_context(TENANT, "k-conflict"),
            &review(&extraction, true, None),
        )
        .expect("first review");
    let error = service
        .review_extraction(
            &key_context(TENANT, "k-conflict"),
            &review(&extraction, false, Some("no")),
        )
        .expect_err("different decisions under the same key");
    assert!(
        matches!(error, MemoryError::IdempotencyConflict { .. }),
        "expected an idempotency conflict, got {error:?}"
    );
}

/// Authorization: a read-only caller is forbidden and does not consume the key,
/// so a write-scoped caller can still use it.
#[test]
fn a_forbidden_review_does_not_consume_the_key() {
    let service = MemoryService::new();
    let extraction = store(&service, vec![proposal("sky", "the sky is blue")]);
    let mut ctx = context(TENANT);
    ctx.scopes = vec!["memory:read".to_string()];
    ctx.idempotency_key = Some("k-frozen".to_string());
    let error = service
        .review_extraction(&ctx, &review(&extraction, true, None))
        .expect_err("read-only cannot review");
    assert!(
        matches!(error, MemoryError::Forbidden { .. }),
        "expected Forbidden, got {error:?}"
    );
    assert!(
        !service
            .snapshot_state()
            .idempotency
            .contains_key("k-frozen"),
        "a forbidden call must not consume the key"
    );
    let receipt = service
        .review_extraction(
            &key_context(TENANT, "k-frozen"),
            &review(&extraction, true, None),
        )
        .expect("review after the forbidden attempt");
    assert_eq!(receipt.accepted, 1);
}

/// Version/persistence: the stored receipt survives a save + reload, so a replay
/// after a restart returns the identical receipt.
#[test]
fn a_review_replay_survives_a_persistence_round_trip() {
    let service = MemoryService::new();
    let extraction = store(&service, vec![proposal("sky", "the sky is blue")]);
    let first = service
        .review_extraction(
            &key_context(TENANT, "k-persist"),
            &review(&extraction, true, None),
        )
        .expect("review");
    assert_eq!(first.accepted, 1);

    let snapshot = service.snapshot_state();
    let port = InMemoryMetadata::new();
    let scope = ScopeRef {
        tenant_id: TENANT.into(),
        project_id: PROJECT.into(),
        repo_id: None,
        workspace_id: None,
        agent_id: None,
        session_id: None,
    };
    let persistence = MemoryPersistence::new(scope);
    persistence.save(&port, &snapshot).expect("saved");
    let loaded = persistence.load(&port).expect("loaded").expect("state");

    let restored = MemoryService::new();
    restored.apply_state(&loaded);
    let replay = restored
        .review_extraction(
            &key_context(TENANT, "k-persist"),
            &review(&extraction, true, None),
        )
        .expect("replay after a restart");
    assert_eq!(
        first, replay,
        "the replay must be byte-identical after a reload"
    );
    assert_eq!(live_items(&restored), 1, "a replay must not re-apply");
}

/// Failure: an operation that fails (an already-decided proposal) does not
/// consume the key, so a corrected retry can still proceed.
#[test]
fn a_failed_review_does_not_consume_the_key() {
    let service = MemoryService::new();
    let extraction = store(&service, vec![proposal("sky", "the sky is blue")]);
    service
        .review_extraction(
            &key_context(TENANT, "k-consume"),
            &review(&extraction, true, None),
        )
        .expect("first review decides the proposal");
    let error = service
        .review_extraction(
            &key_context(TENANT, "k-fail"),
            &review(&extraction, true, None),
        )
        .expect_err("an already-decided proposal cannot be reviewed again");
    assert!(
        matches!(error, MemoryError::StateConflict { .. }),
        "expected StateConflict, got {error:?}"
    );
    assert!(
        !service.snapshot_state().idempotency.contains_key("k-fail"),
        "a failed review must not consume the key"
    );
}

/// ML-A6 (2027-01-01 fix): the review-time cache feed carries the proposal's
/// `translator_version` into the cache key (it used to be hard-coded, so two
/// translator versions collided), and `translation_cache_warm` rebuilds the
/// derived cache from the canonical approved translation at the same key —
/// no LLM, no review re-run.
#[test]
fn the_translation_cache_feed_keeps_the_version_and_warm_rebuilds_it() {
    use memory_domain::jobs::JobKind;
    use memory_domain::language::TranslationCacheKey;
    use memory_domain::service::{MemoryClock, SystemClock, TranslationCachePort};
    use memory_domain::translation_cache::InMemoryTranslationCache;
    use sha2::Digest;
    use std::sync::Arc;

    let content = "the sky is blue";
    let cache = Arc::new(InMemoryTranslationCache::new());
    let service = MemoryService::new().with_translation_cache(cache.clone());
    let mut first = proposal("sky", content);
    first.translation = Some(memory_domain::extraction::TranslationProposal {
        language: "zh-Hant".into(),
        text: "天空是藍色的".into(),
        translator_version: "translator-9".into(),
    });
    let extraction = store(&service, vec![first]);
    let receipt = service
        .review_extraction(&context(TENANT), &review(&extraction, true, None))
        .expect("review");
    let etag = receipt.applied[0].etag.clone();
    let now = SystemClock.now();
    // The key the review path should have written: source text hash, the
    // decided source language (`the` + `is` ⇒ `en`), the proposal's target
    // language AND its translator version, the ACL scope and the head etag.
    let digest = sha2::Sha256::digest(content.as_bytes());
    let text_hash = format!(
        "sha256:{}",
        digest
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    );
    let key = TranslationCacheKey::new(
        text_hash,
        "en",
        "zh-Hant",
        "translator-9",
        format!("{TENANT}␟{PROJECT}"),
        &etag,
    )
    .expect("complete key");
    assert_eq!(
        cache.get(&key, now).expect("cache read").as_deref(),
        Some("天空是藍色的"),
        "the review feed must key by the proposal's translator_version (not a constant)"
    );

    // A fresh cache on the same service state: a warm rebuilds the entry from
    // the canonical `translations[]` at the very same key.
    let fresh = Arc::new(InMemoryTranslationCache::new());
    let service = service.with_translation_cache(fresh.clone());
    let report = service
        .run_maintenance(JobKind::TranslationCacheWarm, now)
        .expect("warm runs");
    assert!(
        report.touched >= 1,
        "the canonical approved translation must be offered as a seed: {report:?}"
    );
    assert_eq!(
        fresh.get(&key, now).expect("cache read").as_deref(),
        Some("天空是藍色的"),
        "a warm must reproduce the review-time key from the canonical record"
    );

    // Failure path: a translation without a translator version cannot be
    // keyed — it is skipped, never stored under a fabricated version.
    let mut unversioned = proposal("sky2", "another claim entirely");
    unversioned.translation = Some(memory_domain::extraction::TranslationProposal {
        language: "zh-Hant".into(),
        text: "另一個主張".into(),
        translator_version: String::new(),
    });
    let extraction = store(&service, vec![unversioned]);
    let decided = service
        .review_extraction(
            &context(TENANT),
            &ReviewExtraction {
                extraction_id: extraction.clone(),
                decisions: vec![ExtractionReviewDecision {
                    proposal_id: format!("{extraction}:0"),
                    accept: true,
                    reason: None,
                }],
            },
        )
        .expect("the review itself still succeeds");
    assert_eq!(decided.applied[0].change, "created");
    // The canonical attachment is the record; the cache simply holds nothing
    // it cannot key.
    assert_eq!(
        fresh.len(),
        1,
        "no entry was fabricated for the unversioned translation"
    );
}
