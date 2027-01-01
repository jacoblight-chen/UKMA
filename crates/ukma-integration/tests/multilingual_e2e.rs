//! MEM-006 (§17.1) and FO-005 (§29.4): multilingual (zh/en/ja) memory.
//!
//! * Queries and synonyms are correctly distinguished: per-language queries
//!   only match their own language, and cross-lingual synonyms of the same
//!   proposition are not conflated into false contradictions; a genuine
//!   contradiction (same canonical subject + predicate, incompatible object)
//!   is flagged.
//! * A multilingual fold preserves the key cross-lingual propositions and the
//!   original language text verbatim (the extractive digest of this build
//!   keeps every fact and evidence reference, §28.3).

use std::sync::Arc;

use serde_json::{json, Value};
use ukma_contracts::RequestContext;
use ukma_integration::{
    ctx, env, env_with_documents, env_with_services, episode, etag_of, sandbox,
};
use ukma_mcp::Services;

/// Canonical concept id shared by the cross-lingual facts (§25.4: canonical
/// concept id + original utterances, the original is never overwritten).
const CONCEPT: &str = "concept:order-42";

/// `memory.propose_fact` for one language/predicate/object.
fn propose(
    env: &ukma_integration::Env,
    ctx: &RequestContext,
    language: &str,
    predicate: &str,
    object: &str,
) -> Value {
    env.ok(
        "memory.propose_fact",
        ctx,
        json!({
            "input": {
                "subject": { "id": CONCEPT, "kind": "semantic", "revision": "\"1\"" },
                "predicate": predicate,
                "object": object,
                "language": language,
                "evidence": [{
                    "evidence_id": format!("ev-{language}-{predicate}-{object}"),
                    "source_ref": "artifact:sha256:aa",
                    "confidence": 0.9,
                    "source_group": "group-1"
                }],
                "confidence": 0.8
            }
        }),
    )
}

/// `memory.find_conflicts` for the stored fact, returning the item views.
fn find_conflicts(env: &ukma_integration::Env, ctx: &RequestContext, fact: &Value) -> Vec<Value> {
    let page = env.ok(
        "memory.find_conflicts",
        ctx,
        json!({ "fact": fact, "max_results": 20 }),
    );
    page["items"].as_array().expect("items").clone()
}

/// MEM-006: zh/en/ja queries and synonyms are correctly distinguished.
#[test]
fn mem006_zh_en_ja_queries_and_synonyms_are_correctly_distinguished() {
    let (env, _) = env_with_documents(Vec::new());
    let context = ctx();
    let memory_ctx = sandbox(context.clone(), "s-ml", "agent-ml");

    // 1. Per-language queries: a query in one language matches only the
    //    record of that language (zh/en/ja tokenisations do not cross-match).
    let samples = [
        ("zh", "订单已按序发货"),
        ("en", "the order shipped in order"),
        ("ja", "注文は順次発送された"),
    ];
    for (language, text) in samples {
        let mut body = episode("s-ml", "agent-ml", text);
        body["input"]["language"] = json!(language);
        env.ok("memory.store_episode", &memory_ctx, body);
    }
    for (language, text) in samples {
        let found = env.ok(
            "memory.search",
            &memory_ctx,
            json!({
                "query": {
                    "query": text,
                    "kinds": [],
                    "language": language,
                    "after": null,
                    "before": null,
                    "min_trust": null,
                    "max_results": 20,
                    "detail": "title",
                    "max_tokens": 512
                }
            }),
        );
        let items = found["items"].as_array().expect("items");
        assert_eq!(
            items.len(),
            1,
            "a {language}-scoped query matches only the {language} record: {found}"
        );
        assert_eq!(items[0]["language"], language);
    }
    let en = env.ok(
        "memory.search",
        &memory_ctx,
        json!({
            "query": {
                "query": "the order shipped in order",
                "kinds": [],
                "language": null,
                "after": null,
                "before": null,
                "min_trust": null,
                "max_results": 20,
                "detail": "title",
                "max_tokens": 512
            }
        }),
    );
    assert_eq!(
        en["items"].as_array().expect("items").len(),
        1,
        "an unscoped English query must not match the zh/ja records: {en}"
    );

    // 2. Cross-lingual synonyms of the same proposition share the canonical
    //    concept id but carry different surface predicates; none is a
    //    contradiction of another (they are distinguished, not conflated).
    let zh = propose(&env, &memory_ctx, "zh", "狀態", "已發貨");
    let en_fact = propose(&env, &memory_ctx, "en", "status", "shipped");
    let ja = propose(&env, &memory_ctx, "ja", "状態", "遅延");
    for (name, fact) in [("zh", &zh), ("en", &en_fact), ("ja", &ja)] {
        let conflicts = find_conflicts(&env, &memory_ctx, fact);
        assert!(
            conflicts.is_empty(),
            "the cross-lingual synonym {name} must not be flagged as a contradiction: {conflicts:?}"
        );
    }

    // 3. A genuine contradiction — same normalised subject and predicate,
    //    incompatible object — is flagged, and only against the matching
    //    surface form.
    let en2 = propose(&env, &memory_ctx, "en", "status", "delayed");
    let conflicts = find_conflicts(&env, &memory_ctx, &en2);
    let ids: Vec<String> = conflicts
        .iter()
        .filter_map(|view| view["reference"]["id"].as_str().map(str::to_string))
        .collect();
    assert!(
        ids.iter()
            .any(|id| id == &en_fact["id"].as_str().expect("id").to_string()),
        "the contradictory English fact must be flagged: {conflicts:?}"
    );
    assert!(
        !ids.iter()
            .any(|id| id == &zh["id"].as_str().expect("id").to_string()),
        "the Chinese fact must not be flagged: {conflicts:?}"
    );
    assert!(
        !ids.iter()
            .any(|id| id == &ja["id"].as_str().expect("id").to_string()),
        "the Japanese fact must not be flagged: {conflicts:?}"
    );
}

/// FO-005: a multilingual fold preserves the key cross-lingual propositions
/// and the original language text.
#[test]
fn fo005_multilingual_fold_preserves_original_propositions() {
    let (env, _) = env_with_documents(Vec::new());
    let context = ctx();
    let memory_ctx = sandbox(context.clone(), "s-fold", "agent-fold");

    // Three episodes, each carrying its key proposition in its own language.
    let propositions = [
        ("zh", "订单已按序发货", "订单-42 状态=已发货"),
        (
            "en",
            "the order shipped in order",
            "order-42 status=shipped",
        ),
        ("ja", "注文は順次発送された", "注文-42 状態=発送済み"),
    ];
    let mut refs = Vec::new();
    for (language, summary, fact) in propositions {
        let mut body = episode("s-fold", "agent-fold", summary);
        body["input"]["language"] = json!(language);
        body["input"]["key_facts"] = json!([fact]);
        let receipt = env.ok("memory.store_episode", &memory_ctx, body);
        let id = receipt["resource_id"].as_str().expect("id").to_string();
        let etag = etag_of(&receipt);
        refs.push(json!({ "id": id, "kind": "episodic", "revision": etag }));
    }

    // Fold all three through the public API (deterministic, no model score).
    let fold = env.ok(
        "memory.fold",
        &memory_ctx,
        json!({
            "input": {
                "episode_refs": refs,
                "policy_id": "deterministic-v1",
                "max_tokens": 4096,
                "target_agent_id": "agent-fold"
            },
            "model_score": null
        }),
    );

    // Every original-language proposition survives the fold verbatim.
    let key_facts = fold["key_facts"].as_array().expect("key_facts");
    for (_, _, fact) in propositions {
        assert!(
            key_facts.iter().any(|kept| kept.as_str() == Some(fact)),
            "the proposition {fact} must survive the fold: {fold}"
        );
    }
    // The extractive summary carries the propositions too.
    let summary = fold["summary"].as_str().expect("summary");
    for (_, _, fact) in propositions {
        assert!(
            summary.contains(fact),
            "the summary must keep {fact}: {summary}"
        );
    }
    // All three original episodes are cited and the evidence is protected.
    assert_eq!(
        fold["source_refs"].as_array().expect("source_refs").len(),
        3,
        "every source episode must be cited: {fold}"
    );
    let protected = fold["protected_evidence_refs"]
        .as_array()
        .expect("protected_evidence_refs");
    assert!(
        protected
            .iter()
            .any(|reference| reference.as_str() == Some("artifact:sha256:aa")),
        "the evidence reference must be protected: {fold}"
    );
    // One fold over raw episodes: level 1, discounted trust in (0,1).
    assert_eq!(fold["fold_level"], 1, "{fold}");
    let trust = fold["trust_score"].as_f64().expect("trust_score");
    assert!(
        trust > 0.0 && trust < 1.0,
        "the fold-level trust discount must stay in (0,1): {trust}"
    );
}

/// ML-A5 (§25.4): the cross-lingual merge gate at a concept encounter.
///
/// * compatible cross-lingual twins (same canonical concept, predicate and
///   object) are not conflicts, and consolidation runs the gate without
///   quarantining — the job commits (the merge is allowed);
/// * a cross-lingual twin whose provenance was rejected by review is
///   reported through the existing conflict channel (the gate refusal —
///   never a silent overwrite);
/// * the same-language twin with the same rejection is NOT a conflict: the
///   gate is only consulted across a language boundary (the same-language
///   path keeps `classify` at 1.0).
#[test]
fn ml_a5_cross_lingual_merge_gate_decides_concept_encounters() {
    let (env, _) = env_with_documents(Vec::new());
    let context = ctx();
    let memory_ctx = sandbox(context.clone(), "s-gate", "agent-gate");

    // Three twins of one proposition: en (target), zh (cross-lingual) and
    // en2 (same-language control) — same canonical concept, predicate and
    // object surface, one evidence item each.
    let propose_twin = |language: &str, evidence_id: &str| {
        env.ok(
            "memory.propose_fact",
            &memory_ctx,
            json!({
                "input": {
                    "subject": { "id": CONCEPT, "kind": "semantic", "revision": "\"1\"" },
                    "predicate": "status",
                    "object": "shipped",
                    "language": language,
                    "evidence": [{
                        "evidence_id": evidence_id,
                        "source_ref": "artifact:sha256:bb",
                        "confidence": 0.9,
                        "source_group": "group-1"
                    }],
                    "confidence": 0.8
                }
            }),
        )
    };
    let en = propose_twin("en", "ev-gate-en");
    let zh = propose_twin("zh", "ev-gate-zh");
    let en2 = propose_twin("en", "ev-gate-en2");

    // Compatible twins: no conflict, and consolidation runs the gate without
    // quarantining — the job commits.
    assert!(
        find_conflicts(&env, &memory_ctx, &en).is_empty(),
        "compatible cross-lingual twins are not conflicts"
    );
    let receipt = env.ok(
        "memory.store_episode",
        &memory_ctx,
        episode("s-gate", "agent-gate", "the order shipped"),
    );
    let handle = env.ok(
        "memory.consolidate",
        &memory_ctx,
        json!({
            "episode_refs": [{
                "id": receipt["resource_id"].as_str().expect("id"),
                "kind": "episodic",
                "revision": etag_of(&receipt)
            }],
            "policy_id": "policy:default",
            "asynchronous": true
        }),
    );
    assert_eq!(
        handle["stage"].as_str().expect("stage"),
        "committed",
        "the gate runs inside consolidation without quarantining: {handle}"
    );
    assert_eq!(
        handle["kind"].as_str().expect("kind"),
        "memory.consolidation"
    );

    // Review rejects the cross-lingual twin and the same-language control.
    for (twin, evidence_id) in [(&zh, "ev-gate-zh"), (&en2, "ev-gate-en2")] {
        let expected_etag = twin["revision"].as_str().expect("revision").to_string();
        env.ok(
            "memory.verify_fact",
            &memory_ctx,
            json!({
                "fact": twin,
                "evidence_ids": [evidence_id],
                "decision": "reject",
                "expected_etag": expected_etag
            }),
        );
    }

    // The gate refusal travels the conflict channel — but only across the
    // language boundary: the same-language rejected twin is not a conflict.
    let conflicts = find_conflicts(&env, &memory_ctx, &en);
    let ids: Vec<String> = conflicts
        .iter()
        .filter_map(|view| view["reference"]["id"].as_str().map(str::to_string))
        .collect();
    assert_eq!(
        ids,
        vec![zh["id"].as_str().expect("id").to_string()],
        "only the cross-lingual provenance refusal is a conflict — the same-language \
         twin keeps the ungated classify path: {conflicts:?}"
    );
}

// ---------------------------------------------------------------------------
// ML-F1: the multilingual quality gate — script pairs, the analyzer contrast
// and rebuild determinism (the E2E arm of the L0–L5 plan).
// ---------------------------------------------------------------------------

/// The card's seven script groups: one document per language, and no two
/// groups share a surface token (different scripts; the zh-Hant and ja texts
/// share no character).
const SCRIPT_SAMPLES: &[(&str, &str)] = &[
    ("zh-Hant", "訂單已按序出貨"),
    ("ja", "注文は順次発送された"),
    ("ko", "주문이 순차적으로 발송되었다"),
    ("de", "Die Bestellung wurde pünktlich versandt"),
    ("ar", "تم شحن الطلب في الوقت المناسب"),
    ("ru", "Заказ был отправлен вовремя"),
    ("th", "คำสั่งซื้อถูกจัดส่งทันเวลา"),
];

/// Store one episode carrying `language` in its own sandbox.
fn store_labeled(
    env: &ukma_integration::Env,
    ctx: &RequestContext,
    session: &str,
    agent: &str,
    language: &str,
    text: &str,
) {
    let mut body = episode(session, agent, text);
    body["input"]["language"] = json!(language);
    env.ok("memory.store_episode", ctx, body);
}

/// One unscoped search for `text`, returning the item views.
fn search_unscoped(env: &ukma_integration::Env, ctx: &RequestContext, text: &str) -> Vec<Value> {
    let found = env.ok(
        "memory.search",
        ctx,
        json!({
            "query": {
                "query": text,
                "kinds": [],
                "language": null,
                "after": null,
                "before": null,
                "min_trust": null,
                "max_results": 20,
                "detail": "title",
                "max_tokens": 512
            }
        }),
    );
    found["items"].as_array().expect("items").clone()
}

/// ML-F1 item 1 — one group per supported script: the same-language query
/// hits its own record (scoped and unscoped alike), and every other group's
/// text misses it. Without a reviewed translation there is no shared surface
/// to match — the honest cross-language absence.
#[test]
fn ml_f1_each_script_group_hits_same_language_and_never_cross_matches() {
    let (env, _) = env_with_documents(Vec::new());
    let memory_ctx = sandbox(ctx(), "s-scripts", "agent-scripts");

    for (language, text) in SCRIPT_SAMPLES {
        store_labeled(
            &env,
            &memory_ctx,
            "s-scripts",
            "agent-scripts",
            language,
            text,
        );
    }

    for (language, text) in SCRIPT_SAMPLES {
        // Scoped: the language filter keeps only its own record.
        let scoped = env.ok(
            "memory.search",
            &memory_ctx,
            json!({
                "query": {
                    "query": text,
                    "kinds": [],
                    "language": language,
                    "after": null,
                    "before": null,
                    "min_trust": null,
                    "max_results": 20,
                    "detail": "title",
                    "max_tokens": 512
                }
            }),
        );
        let items = scoped["items"].as_array().expect("items");
        assert_eq!(
            items.len(),
            1,
            "the {language}-scoped query matches only the {language} record: {scoped}"
        );
        assert_eq!(items[0]["language"], *language);

        // Unscoped: still exactly one hit — the other six script groups all
        // missed (the cross-language honesty without translation).
        let items = search_unscoped(&env, &memory_ctx, text);
        assert_eq!(
            items.len(),
            1,
            "the {language} query must not cross-match another script group: {items:?}"
        );
        assert_eq!(items[0]["language"], *language);
    }
}

/// ML-F1 item 2 — the analyzer on/off contrast (ML-B1's `[BEHAV]` evidence):
/// at the default single-character granularity a cross-boundary fragment hits
/// (its characters all exist in the document); with the dictionary analyser
/// wired the same fragment misses (neither of its characters is a token of
/// the document's segmentation) while the whole-word query hits in both (no
/// regression). The fragment 好影 straddles the 偏好 / 影片 word boundary:
/// measured against the bundled dictionary, jieba cuts the document into
/// [使用者, 偏好, 影片, 學, 習, 方式] — 好 and 影 are characters of those
/// words, never tokens of their own.
#[test]
fn ml_f1_analyzer_contrast_changes_what_a_fragment_query_retrieves() {
    let document = "使用者偏好影片學習方式";
    let fragment = "好影"; // straddles the 偏好 / 影片 word boundary
    let whole_word = "學習方式";

    // Default wiring: CJK runs tokenize per character.
    let plain_env = env();
    let plain_ctx = sandbox(ctx(), "s-contrast-off", "agent-contrast");
    store_labeled(
        &plain_env,
        &plain_ctx,
        "s-contrast-off",
        "agent-contrast",
        "zh-Hant",
        document,
    );
    assert_eq!(
        search_unscoped(&plain_env, &plain_ctx, fragment).len(),
        1,
        "character granularity retrieves the cross-boundary fragment"
    );
    assert_eq!(
        search_unscoped(&plain_env, &plain_ctx, whole_word).len(),
        1,
        "character granularity retrieves the whole word too (no regression)"
    );

    // Analyzer wired (jieba dictionary cut): the fragment's characters are
    // not tokens of the document's segmentation, so it misses; the whole
    // word still hits.
    let mut services = Services::in_memory();
    services.memory = Arc::new(
        memory_domain::service::MemoryService::new()
            .with_cjk_analyzer(Arc::new(ukma_composition::cjk::JiebaCjkAnalyzer::new())),
    );
    let jieba_env = env_with_services(services);
    let jieba_ctx = sandbox(ctx(), "s-contrast-on", "agent-contrast");
    store_labeled(
        &jieba_env,
        &jieba_ctx,
        "s-contrast-on",
        "agent-contrast",
        "zh-Hant",
        document,
    );
    assert_eq!(
        search_unscoped(&jieba_env, &jieba_ctx, fragment).len(),
        0,
        "word granularity does not retrieve the cross-boundary fragment: the \
         dictionary cut carries 偏好/影片 as words, not their boundary characters"
    );
    assert_eq!(
        search_unscoped(&jieba_env, &jieba_ctx, whole_word).len(),
        1,
        "word granularity retrieves the whole word (the composition-root \
         behaviour holds end-to-end)"
    );
}

/// ML-F1 item 3 — rebuild determinism: the same analyzer version tokenizes
/// identically on re-runs (the contract a version bump guards), a fresh
/// analyzer of the same version agrees, and two identically wired services
/// retrieve identically.
#[test]
fn ml_f1_rebuild_determinism_tokens_and_retrieval_are_stable() {
    use memory_domain::search::CjkAnalyzer;

    // The analyzer names itself (ML-B1): the version is part of the
    // tokenization contract — a segmentation change is a version bump.
    let analyzer = ukma_composition::cjk::JiebaCjkAnalyzer::new();
    assert_eq!(analyzer.name(), "cjk-jieba");
    assert_eq!(analyzer.version(), "v1");

    let text = "學習方式";
    let first = memory_domain::search::tokenize_with(text, Some(&analyzer));
    let second = memory_domain::search::tokenize_with(text, Some(&analyzer));
    assert_eq!(
        first, second,
        "the same analyzer version must re-tokenize identically"
    );
    let fresh = ukma_composition::cjk::JiebaCjkAnalyzer::new();
    let third = memory_domain::search::tokenize_with(text, Some(&fresh));
    assert_eq!(
        first, third,
        "a fresh analyzer of the same version must agree"
    );

    // The default (no analyzer) is deterministic, and differs from the
    // analyzed cut — the `[BEHAV]` the version bump guards.
    let plain = memory_domain::search::tokenize_with(text, None);
    assert_eq!(
        plain,
        memory_domain::search::tokenize_with(text, None),
        "the default tokenizer must also be deterministic"
    );
    assert_ne!(
        first, plain,
        "the dictionary cut must differ from single characters: {first:?} vs {plain:?}"
    );

    // Service level: two identically wired environments retrieve identically
    // (same query, same record, same language tag), and a second run over
    // one of them is stable too.
    let query_text = "訂單已按序出貨";
    let a = env();
    let b = env();
    let ctx_a = sandbox(ctx(), "s-rebuild", "agent-rebuild");
    let ctx_b = sandbox(ctx(), "s-rebuild", "agent-rebuild");
    store_labeled(
        &a,
        &ctx_a,
        "s-rebuild",
        "agent-rebuild",
        "zh-Hant",
        query_text,
    );
    store_labeled(
        &b,
        &ctx_b,
        "s-rebuild",
        "agent-rebuild",
        "zh-Hant",
        query_text,
    );
    let items_a = search_unscoped(&a, &ctx_a, query_text);
    let items_b = search_unscoped(&b, &ctx_b, query_text);
    assert_eq!(items_a.len(), 1, "env a retrieves: {items_a:?}");
    assert_eq!(items_b.len(), 1, "env b retrieves: {items_b:?}");
    assert_eq!(
        items_a[0]["language"], items_b[0]["language"],
        "identically wired services retrieve identically"
    );
    let again = search_unscoped(&a, &ctx_a, query_text);
    assert_eq!(again.len(), items_a.len());
    assert_eq!(again[0]["language"], items_a[0]["language"]);
}
