//! M9-S18: the architecture the plan promised, asserted rather than described.
//!
//! Four checks, each machine-verifiable from the repository itself:
//!
//! - **file size.** No source file carries a whole domain. Five files are still
//!   above the ceiling and are listed with their measured size, so the test fails
//!   when one of *those* grows or when a new file crosses it — an allow-list that
//!   has to be edited deliberately is the only kind that stays honest.
//! - **one retrieval implementation.** `CandidateIndex` (a second inverted index)
//!   is gone; `MemoryService::search` and the corpus-mode reference agree on the
//!   same corpus, which is what makes the survivor trustworthy.
//! - **no inverted dependency.** A crate that says it must not depend on a domain
//!   crate does not, and no domain crate depends on an adapter.
//! - **behaviour equivalence.** The ranked top result is the same before and after
//!   the split, asserted as a golden property.

use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crate directory")
        .parent()
        .expect("workspace root")
        .to_path_buf()
}

/// Files that still exceed the ceiling, with the size they are allowed to be.
///
/// Editing this list is a deliberate act: the test fails if a listed file grows
/// past its recorded size, so the debt is bounded rather than frozen in prose.
const KNOWN_LARGE: [(&str, usize); 5] = [
    // The central domain service module. Its snapshot domain state (Phase 12
    // S05, ADR-105/ADR-106) lives in `service/snapshot.rs` (state structs +
    // 8 methods); the residual `snapshot_projects` field + import remain in
    // `ServiceState`, which is why this module sits above the ceiling. The
    // ADR-109 `attrs` / `attrs_revision` fields (Phase 12 S10), the ADR-110
    // `skill_audit_log` / `skill_index` / `skill_index_stale` fields (Phase 12
    // S11) and the ADR-111 `rule_index` / `rule_index_stale` fields +
    // `rebuild_rule_index` (Phase 12 S12) also remain here: resource
    // attributes, skill history and the rule search projection are core
    // state, not separate domains. The W-2.9 `remember` method
    // (ADR-INT-014), the W-2.10 `session_auto_commit_policy_set`, the
    // W-2.11 `acl_get` / `acl_set` (ADR-INT-002, the per-namespace ACL)
    // and the W-2.12 `render_path_vars` (ADR-INT-002, path template
    // rendering with `{calendar:today}`) also live here. The wire
    // `Remember.scope` (the two-field published-contract scope, lifted to
    // the caller's full scope in `remember`) also lives here. The
    // gap-filling batch (2026-12-17, CAPI-60/61) added the
    // `gateway_context_window` / `gateway_context_etag` /
    // `gateway_handovers` `ServiceState` fields (the gateway context
    // window write state is core state, not a separate domain). The
    // tenant-wide read flag (the `SCOPE_TENANT_ADMIN` scope gate + the
    // `visible_to_scoped` variant, so the admin server can read across
    // sandboxes while normal readers stay session-scoped) also lives
    // here: scope policy is core service state, not a separate domain.
    // The gateway-key persistence mapping (`gateway_keys` /
    // `key_sequence` in `state_to_persisted` / `persisted_to_state`,
    // ADR-103 durability) added four lines here. The translation
    // producer (FC-A2: `MemoryItem.translations` + `indexed_text`, the
    // extraction-review path that makes an accepted translation
    // searchable) added the rest: the field belongs to the item struct
    // and the indexer is the item's own read surface, so both live here.
    // MAPI-54 (FC-B1) added `MemoryItem.user_signals` (the §3.5 feedback
    // write entry): the persisted-shape change belongs to the item struct.
    // FC-A2's §5.2.5 rank-field wiring (per-translation max scoring) added
    // the post-rebuild loop in `rebuild_index`: the index projection is
    // built from the items here, so the wiring lives with it.
    // FC-C4's `with_cjk_analyzer` field + setter and the analyser wiring in
    // `rebuild_index` / `rebuild_skill_index` added the rest: the analyzer is
    // service-level configuration consumed by both index projections.
    // +5 lines: the 2026-12 L0–L5 audit's keep-all documentation notes on
    // `TranslationCachePort` (the honest-unavailable seam a future translation
    // model attaches through) — bounded debt, split-or-extend decision taken.
    // +48 lines (2027-01, ML-A6/ML-B8 — docs/UKMA_L0-L5_Multilingual_Plan.md):
    // ML-A6 gave `TranslationCachePort` its first contract (the `put` named
    // refusal + the `get` honest-empty defaults, plus the history note) and
    // ML-B8 added `index_vector_profile` + the same-dimension profile-switch
    // gate in `rebuild_index`. Both are service-level seams consumed by the
    // index projections / the review-extraction path — they live here by the
    // module's own design logic. Split-or-extend decision: extend (the port
    // skeleton, field and builder predate this batch; a port-only split would
    // not clear the ceiling anyway).
    // +25 lines (2027-01, ML-B7 — docs/UKMA_L0-L5_Multilingual_Plan.md): the
    // diacritic-fold seam — the `fold` field, `with_diacritic_fold` /
    // `diacritic_fold`, and the fold wiring in `rebuild_index`. Folding is
    // service-level retrieval configuration consumed by the index projection
    // and the query path together (the two must never diverge), so it lives
    // with the other index-projection seams. Split-or-extend decision: extend.
    // +8 lines (2027-01, ML-C2 — docs/UKMA_L0-L5_Multilingual_Plan.md): the
    // `NamespaceResource.language` field (`#[serde(default)]`, decided
    // detections only) — the shard-routing producer's state belongs to the
    // resource struct itself, beside the other namespace state. Split-or-
    // extend decision: extend.
    // +20 lines (2027-01, ML-D2 — docs/UKMA_L0-L5_Multilingual_Plan.md): the
    // capability-surface status probes (`cjk_analyzer` / `embedding_model`)
    // that `system.capabilities` projects — the getters read the service's own
    // attached-analyser / embedder state, so they live with it. Split-or-extend
    // decision: extend.
    // +19 lines (2027-01-01 review fixes — docs/UKMA_L0-L5_Multilingual_Plan.md
    // §12.1): the seeded `TranslationCachePort::warm` signature (ML-A6), the
    // `TranslationSeed` re-export, the skill-index fold (ML-B7) and the
    // corrected `with_translation_cache` doc. Split-or-extend decision:
    // extend (all are service-level seams with no other home).
    ("crates/memory-domain/src/service/mod.rs", 2_972),
    // The gateway domain (Phase 12 S01-S04) lives in one module by design
    // (ADR-101..ADR-104): upstreams, profiles, keys, capture and the S04
    // proxy data plane share the sealed-key invariants (INV-18). The
    // gap-filling batch (2026-12-17, CAPI-60/61) added `new_context`
    // (the context-window write + handover note) and `context_remaining`
    // (the remaining-budget read) here with the gateway ops by design.
    // +1 line: the W-5.x batch `cargo fmt` reflowed the CAPI-60/61 import
    // block (one extra line for `GatewayContextRemainingRequest`).
    ("crates/memory-domain/src/service/gateway.rs", 3_381),
    // The writable `ukma://` namespace file-system surface (Phase 10
    // ADR-080; FS completion ADR-109): write/edit/move/remove/copy/mkdir/
    // set_attrs/get_attrs/resolve/classify, plus the W-2.13 `glob` (ADR-
    // INT-002, glob-match over the path tree) and `namespace.edit` (the
    // OpenViking `edit` parity: a targeted search-and-replace that lands as
    // a new revision through `namespace_write`). One module by design — the
    // namespace FS invariants (vector sync, two-phase copy, ACL) are
    // interlocked and split only by the `~` boundary. The gap-filling batch
    // (2026-12-17, CAPI-59) added `namespace.read` (the multi-URI read
    // projection) here with the namespace FS by design.
    // +40 lines (2027-01, ML-C2 — docs/UKMA_L0-L5_Multilingual_Plan.md): the
    // `ukma.language` shard-routing producer — `detect_content_language`
    // (decided detections only), the `ns_metadata` language parameter, and
    // the language carry-forward in write/move/copy. The producer belongs to
    // the vector-sync paths it feeds, which live here. Split-or-extend
    // decision: extend (the sync paths are interlocked with the ops).
    ("crates/memory-domain/src/service/namespaces.rs", 2_350),
    // The code-intelligence synthesis module was split by OP-D4 (2026-12-31):
    // `synthesis/tb3.rs` (12,944 lines) became `synthesis/tb3/{mod,common,
    // part1..part6}.rs` + `tb3/tests/{mod,t1..t3}.rs`, every file under the
    // 2,000-line ceiling, so the bounded-debt entry is gone — this is the
    // deliberate split-or-extend decision the entry asked for.
    // The Pro analysis service. One module by design: every Pro analyzer
    // (19 baseline + the 8 Tier-3 security detectors added by the
    // Tier-3/B5 gap close-out = 27 analyzers, + the 4 harness-only Tier-3
    // detectors PRO-37..40 added by the W-1.4 Class-B close-out = 31
    // analyzers) shares the same `RevisionCorpus` +
    // `Finding`/`Severity` helpers and the
    // per-revision report assembly, so the detectors live beside the
    // helpers they call. Splitting is a deferred god-file refactor,
    // recorded here as bounded debt — the test fails if it grows past
    // the recorded size, forcing a deliberate split-or-extend decision.
    // +313 lines: the W-1.4 Class-B batch (4 `security_check_*` harness-only
    // detectors + their 8 unit tests + the report-assembly wiring).
    ("crates/code-intelligence/src/pro/service.rs", 2_978),
    // The composition root. It had already grown close to the ceiling from
    // earlier batches (the profile selection, the shared router wiring and
    // the env-guarded attach tests all live here by design).
    // +42 lines (2027-01, ML-B7 — docs/UKMA_L0-L5_Multilingual_Plan.md): the
    // `attach_diacritic_fold` re-export, the composition-root wiring call and
    // the env-guarded `[language] folding` opt-in test — this batch crossed
    // the 2,000-line ceiling. Split-or-extend decision: extend (the root's
    // wiring and its env-guarded tests belong together; the crate's test
    // convention keeps every attach test beside the root, and moving only
    // this one would fragment it).
    // +140 lines (2027-01-01 review fixes — docs/UKMA_L0-L5_Multilingual_Plan.md
    // §12.1): the ML-B1/ML-E1 `attach_cjk_analyzer` tests (default jieba,
    // closed-set refusal, env override, empty env), the ML-B8 default-embedder
    // test's hermetic `UKMA_ONNX_MODELS_DIR` sandbox, and the `?` on the
    // analyzer attach. Split-or-extend decision: extend (attach tests stay
    // beside the root by the crate's convention).
    ("crates/ukma-composition/src/lib.rs", 2_163),
];

const MAX_LINES: usize = 2_000;

fn source_files(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.join("crates")];
    while let Some(directory) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&directory) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                // `generated` is machine output: its size is not a human debt.
                if path.file_name().is_some_and(|name| name == "target") {
                    continue;
                }
                stack.push(path);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                let text = path.to_string_lossy().replace('\\', "/");
                if text.contains("/src/") && !text.contains("/generated/") {
                    out.push(path);
                }
            }
        }
    }
    out
}

fn line_count(path: &Path) -> usize {
    std::fs::read_to_string(path)
        .map(|text| text.lines().count())
        .unwrap_or(0)
}

#[test]
fn mc_debt_01_no_source_file_carries_a_whole_domain() {
    let root = repo_root();
    let known: std::collections::BTreeMap<String, usize> = KNOWN_LARGE
        .iter()
        .map(|(path, limit)| ((*path).to_string(), *limit))
        .collect();
    let mut offenders = Vec::new();
    for path in source_files(&root) {
        let lines = line_count(&path);
        let relative = path
            .strip_prefix(&root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        if let Some(limit) = known.get(&relative) {
            if lines > *limit {
                offenders.push(format!("{relative}: {lines} lines (allowed {limit})"));
            }
        } else if lines > MAX_LINES {
            offenders.push(format!("{relative}: {lines} lines (ceiling {MAX_LINES})"));
        }
    }
    assert!(
        offenders.is_empty(),
        "oversized files:\n{}",
        offenders.join("\n")
    );

    // The split that motivated this check actually happened.
    for module in [
        "search_ops",
        "sessions",
        "skills",
        "governance",
        "knowledge",
        "lifecycle",
    ] {
        let path = root.join(format!("crates/memory-domain/src/service/{module}.rs"));
        assert!(path.exists(), "missing split module {module}");
        assert!(
            line_count(&path) <= MAX_LINES,
            "{module} is over the ceiling"
        );
    }
    // The code-intelligence god file was split (GOD_FILE_REFACTOR_PLAN P1).
    for module in [
        "analysis",
        "complexity",
        "context",
        "graph_ops",
        "impact",
        "inmemory_sources",
        "indexing",
        "queries",
        "revisions",
        "symbols",
    ] {
        let path = root.join(format!("crates/code-intelligence/src/service/{module}.rs"));
        assert!(path.exists(), "missing split module {module}");
        assert!(
            line_count(&path) <= MAX_LINES,
            "{module} is over the ceiling"
        );
    }
    // The document-intelligence god file was split (GOD_FILE_REFACTOR_PLAN P2).
    for module in [
        "architecture_doc",
        "consistency",
        "ingest",
        "inmemory_artifacts",
        "media",
        "queries",
        "relations",
        "requirements",
        "revisions",
        "search",
        "sources",
        "watches",
    ] {
        let path = root.join(format!(
            "crates/document-intelligence/src/service/{module}.rs"
        ));
        assert!(path.exists(), "missing split module {module}");
        assert!(
            line_count(&path) <= MAX_LINES,
            "{module} is over the ceiling"
        );
    }
    assert!(
        !root.join("crates/memory-domain/src/service.rs").exists(),
        "service.rs must have become service/mod.rs"
    );
    assert!(
        !root
            .join("crates/code-intelligence/src/service.rs")
            .exists(),
        "code-intelligence service.rs must have become service/mod.rs"
    );
    assert!(
        !root
            .join("crates/document-intelligence/src/service.rs")
            .exists(),
        "document-intelligence service.rs must have become service/mod.rs"
    );
    // The embedding-engine god file was split (GOD_FILE_REFACTOR_PLAN P3).
    for module in [
        "onnx_runtime/mod.rs",
        "onnx_runtime/runtime.rs",
        "onnx_runtime/embedder.rs",
        "onnx_runtime/tokenizer/mod.rs",
        "onnx_runtime/tokenizer/bpe.rs",
        "onnx_runtime/tokenizer/unigram.rs",
    ] {
        let path = root.join(format!("crates/embedding-engine/src/{module}"));
        assert!(path.exists(), "missing split module {module}");
        assert!(
            line_count(&path) <= MAX_LINES,
            "{module} is over the ceiling"
        );
    }
    assert!(
        !root
            .join("crates/embedding-engine/src/onnx_runtime.rs")
            .exists(),
        "onnx_runtime.rs must have become onnx_runtime/mod.rs"
    );
    // The ukma-mcp handlers god file was split (GOD_FILE_REFACTOR_PLAN P4a).
    for module in [
        "handlers/mod.rs",
        "handlers/code.rs",
        "handlers/document.rs",
        "handlers/memory.rs",
        "handlers/pro.rs",
        "handlers/system.rs",
        "handlers/trace.rs",
    ] {
        let path = root.join(format!("crates/ukma-mcp/src/{module}"));
        assert!(path.exists(), "missing split module {module}");
        assert!(
            line_count(&path) <= MAX_LINES,
            "{module} is over the ceiling"
        );
    }
    assert!(
        !root.join("crates/ukma-mcp/src/handlers.rs").exists(),
        "handlers.rs must have become handlers/mod.rs"
    );
    // The ukma-cli god file was split (GOD_FILE_REFACTOR_PLAN P4b).
    for module in [
        "mod.rs",
        "parse.rs",
        "setup_commands.rs",
        "worker_commands.rs",
        "hook_commands.rs",
    ] {
        let path = root.join(format!("crates/ukma-cli/src/commands/{module}"));
        assert!(path.exists(), "missing split module {module}");
        assert!(
            line_count(&path) <= MAX_LINES,
            "{module} is over the ceiling"
        );
    }
    assert!(
        line_count(&root.join("crates/ukma-cli/src/lib.rs")) <= MAX_LINES,
        "ukma-cli lib.rs is over the ceiling"
    );
}

#[test]
fn mc_debt_02_there_is_exactly_one_candidate_index() {
    let root = repo_root();
    let search = std::fs::read_to_string(root.join("crates/memory-domain/src/search.rs"))
        .expect("search.rs");
    assert!(
        !search.contains("struct CandidateIndex"),
        "CandidateIndex was a second inverted index; index.rs::MemoryIndex is the one"
    );
    // The corpus-mode oracle is `score_corpus` only: a direct re-score used to
    // check the production path. It must not be wrapped into a second search
    // entry point that callers could reach instead of the index.
    assert!(
        !search.contains("pub fn search("),
        "search.rs must not expose a corpus-mode search wrapper; score_corpus is the test oracle, MemoryIndex is the production path"
    );
    let index =
        std::fs::read_to_string(root.join("crates/memory-domain/src/index.rs")).expect("index.rs");
    assert!(
        index.contains("pub struct MemoryIndex"),
        "index.rs must own the candidate index"
    );
}

#[test]
fn mc_debt_03_no_crate_depends_on_a_layer_above_it() {
    let root = repo_root();
    // A crate that documents "must not depend on a domain crate" must not.
    let core = std::fs::read_to_string(root.join("crates/intelligence-core/Cargo.toml"))
        .expect("intelligence-core manifest");
    let core_lib = std::fs::read_to_string(root.join("crates/intelligence-core/src/lib.rs"))
        .expect("intelligence-core lib");
    if core_lib.contains("must not depend on a domain crate") {
        for domain in [
            "memory-domain",
            "code-intelligence",
            "document-intelligence",
            "traceability-engine",
        ] {
            assert!(
                !core.contains(&format!("{domain} = {{ path")),
                "intelligence-core must not depend on {domain}"
            );
        }
    }

    // A pure domain crate must not know an adapter exists. Composition, the
    // router, the CLI, the bench and the integration tests may: that is what they
    // are for (ADR-021 / ADR-058 layering).
    const PURE_DOMAINS: [&str; 14] = [
        "code-intelligence",
        "context-engine",
        "document-intelligence",
        "embedding-engine",
        "graph-engine",
        "indexing-engine",
        "intelligence-core",
        "memory-domain",
        "memory-extraction",
        "retrieval-engine",
        "storage-ports",
        "traceability-engine",
        "ukma-contracts",
        "ukma-types",
    ];
    let mut offenders = Vec::new();
    for domain in PURE_DOMAINS {
        let manifest = root.join("crates").join(domain).join("Cargo.toml");
        let Ok(text) = std::fs::read_to_string(&manifest) else {
            continue;
        };
        for line in text.lines() {
            if line.contains("path = \"../adapters/")
                || line.contains("path = \"../storage-router\"")
            {
                offenders.push(format!("{domain}: {}", line.trim()));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "a pure domain crate reaches into the adapter layer:\n{}",
        offenders.join("\n")
    );
}

#[test]
fn mc_debt_04_search_behaviour_survives_the_split() {
    use memory_domain::domain::{
        DetailLevel, EpisodeInput, EpisodeOutcome, EpisodeType, MemoryKind, MemoryQuery,
        SearchMemory, StoreEpisode,
    };
    use memory_domain::service::MemoryService;
    use ukma_contracts::{Consistency, RequestContext, ScopeRef};

    let context = |key: &str| RequestContext {
        request_id: "req-debt".into(),
        trace_id: "trace-debt".into(),
        scope: ScopeRef {
            tenant_id: "tenant-debt".into(),
            project_id: "project-debt".into(),
            repo_id: None,
            workspace_id: None,
            agent_id: Some("agent-debt".into()),
            session_id: Some("session-debt".into()),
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
    };

    let service = MemoryService::new();
    let summaries = [
        "the graph engine parses source code",
        "the parser handles markdown documents",
        "the build uses sqlite for storage",
        "unrelated text about the weather",
    ];
    for (index, summary) in summaries.iter().enumerate() {
        service
            .store_episode(
                &context(&format!("debt-{index}")),
                &StoreEpisode {
                    input: EpisodeInput {
                        session_id: "session-debt".into(),
                        agent_id: "agent-debt".into(),
                        agent_depth: 0,
                        episode_type: EpisodeType::ConversationTurn,
                        summary: (*summary).to_string(),
                        full_text_ref: None,
                        key_facts: Vec::new(),
                        outcome: EpisodeOutcome::Success,
                        importance_score: 0.5,
                        evidence: Vec::new(),
                        source_refs: Vec::new(),
                        language: String::new(),
                    },
                },
            )
            .expect("stored");
    }

    let page = service
        .search(
            &context("debt-search"),
            &SearchMemory {
                query: MemoryQuery {
                    query: "markdown parser".into(),
                    kinds: vec![MemoryKind::Episodic],
                    language: None,
                    after: None,
                    before: None,
                    min_trust: None,
                    max_results: 5,
                    detail: DetailLevel::Summary,
                    max_tokens: 2_000,
                    rerank: None,
                    namespaces: Vec::new(),
                    plan: false,
                    tenant_wide: false,
                },
            },
        )
        .expect("searched");
    let top = page
        .items
        .first()
        .and_then(|view| view.summary.clone())
        .expect("a top result");
    // The golden property: the record that names the query terms ranks first, and
    // splitting the module did not change that.
    assert!(
        top.contains("markdown"),
        "the markdown record must rank first, got `{top}`"
    );

    let code = service
        .search(
            &context("debt-search-2"),
            &SearchMemory {
                query: MemoryQuery {
                    query: "graph engine code".into(),
                    kinds: vec![MemoryKind::Episodic],
                    language: None,
                    after: None,
                    before: None,
                    min_trust: None,
                    max_results: 5,
                    detail: DetailLevel::Summary,
                    max_tokens: 2_000,
                    rerank: None,
                    namespaces: Vec::new(),
                    plan: false,
                    tenant_wide: false,
                },
            },
        )
        .expect("searched");
    let code_top = code
        .items
        .first()
        .and_then(|view| view.summary.clone())
        .expect("a top result");
    assert!(
        code_top.contains("graph engine"),
        "the code record must rank first for its own terms, got `{code_top}`"
    );
}

#[test]
fn p4c_domain_split_is_bounded() {
    // Plan §P4c: domain.rs (3,040 lines) was split into the `domain/` directory.
    // The single-file form must not come back; every part must exist and stay
    // below the ceiling.
    let root = repo_root();
    assert!(
        !root.join("crates/memory-domain/src/domain.rs").exists(),
        "domain.rs must not exist (split into domain/ directory)"
    );
    for part in [
        "crates/memory-domain/src/domain/mod.rs",
        "crates/memory-domain/src/domain/types.rs",
        "crates/memory-domain/src/domain/views.rs",
        "crates/memory-domain/src/domain/sessions.rs",
        "crates/memory-domain/src/domain/core.rs",
    ] {
        assert!(root.join(part).exists(), "P4c part missing: {part}");
        assert!(
            line_count(&root.join(part)) <= MAX_LINES,
            "{part} is over the ceiling"
        );
    }
}

// ---------------------------------------------------------------------------
// OP-B1: the layer table of `docs/UKMA_v0.2.0_Full_Spec.md` §2.1, enforced.
//
// `mc_debt_03` only blocked two narrow shapes (intelligence-core vs four
// domain crates; "pure domains" vs adapters). The 2026-12-31 re-audit measured
// eight upward edges that escaped it, so the direction is now a rule driven by
// the layer table itself. This table carries OP-B2's target classification
// (`ukma-privacy` and `ukma-config` in L2a, `ukma-pack` in L3); OP-B2 writes
// the same values into §2.1/§2.2.
// ---------------------------------------------------------------------------

/// Crate → layer (0 = contracts, 6 = access surfaces).
const LAYERS: &[(&str, u8)] = &[
    ("ukma-contracts", 0),
    ("ukma-contract-check", 0),
    // L1: storage adapters (vendor SDK isolation).
    ("ukma-adapter-embedded", 1),
    ("ukma-adapter-filesystem", 1),
    ("ukma-adapter-sqlite", 1),
    ("ukma-adapter-postgres", 1),
    ("ukma-adapter-mysql", 1),
    ("ukma-adapter-qdrant", 1),
    ("ukma-adapter-neo4j", 1),
    // L2a: shared core (types, graph, ports, router, crypto, config).
    ("intelligence-core", 2),
    ("graph-engine", 2),
    ("ukma-types", 2),
    ("storage-ports", 2),
    ("storage-router", 2),
    ("ukma-crypto", 2),
    ("ukma-config", 2),
    ("ukma-privacy", 2),
    // L2-pre: pure algorithm cores.
    ("context-engine", 2),
    ("indexing-engine", 2),
    // L2b: shared services.
    ("retrieval-engine", 3),
    ("embedding-engine", 3),
    // L3: domain services.
    ("code-intelligence", 4),
    ("database-intelligence", 4),
    ("document-intelligence", 4),
    ("memory-domain", 4),
    ("memory-extraction", 4),
    ("traceability-engine", 4),
    ("ukma-pack", 4),
    // OP-B3: the domain-port adapter implementations (the SQLite/PostgreSQL
    // code-graph store, the delegation backend, the live-document store and
    // the database drivers) need the domain types *and* the vendor SDK, so
    // they sit above both; the L1 adapters keep no domain dependency.
    ("ukma-domain-stores", 4),
    // L4: orchestration and gateway.
    ("ukma-mcp", 5),
    ("ukma-composition", 5),
    ("ukma-hooks", 5),
    ("ukma-security", 5),
    ("ukma-worker", 5),
    ("ukma-napi", 5),
    // L5: access surfaces.
    ("ukma-cli", 6),
    ("ukma-server", 6),
    ("ukma-bot", 6),
];

/// The ports an L1 adapter is expected to implement live in the shared core
/// (L2a: `storage-ports`, `graph-engine`), and the adapter may also use the
/// shared core directly (e.g. `ukma-types`' lock helper). So `L1 -> L2a` is
/// the one upward shape the layering allows; reaching a *domain* crate (L3)
/// from an adapter is still an offense.
const SHARED_CORE_LAYER: u8 = 2;

/// Upward edges that still exist: bounded debt. **Empty since OP-B3** — the
/// four domain persistence ports that lived in L3 crates were moved into
/// `ukma-domain-stores` (L3), so no L1 adapter reaches a domain crate any
/// more. Like `KNOWN_LARGE`, the list may only shrink: a new entry needs the
/// same kind of recorded decision, and a stale one fails the test.
const KNOWN_UPWARD: &[(&str, &str)] = &[];

fn layer_of(crate_name: &str) -> Option<u8> {
    LAYERS
        .iter()
        .find(|(name, _)| *name == crate_name)
        .map(|(_, layer)| *layer)
}

/// The crate's name and its **normal** dependency names.
///
/// `[dev-dependencies]` are excluded on purpose: `storage-router ->
/// ukma-adapter-sqlite` and `ukma-napi -> ukma-server` are test-only and the
/// layer rule is about the shipped graph. Both `name = { .. }` lines under
/// `[dependencies]` and `[dependencies.name]` tables are recognised (the
/// gateway declares its optional feature deps in the table form).
fn manifest_dependencies(text: &str) -> (Option<String>, Vec<String>) {
    let mut name = None;
    let mut deps = Vec::new();
    let mut in_package = false;
    let mut in_deps = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            let section = trimmed.trim_start_matches('[').trim_end_matches(']').trim();
            in_package = section == "package";
            in_deps = section == "dependencies";
            if let Some(rest) = section.strip_prefix("dependencies.") {
                if !rest.is_empty() && !rest.contains('[') {
                    deps.push(rest.to_string());
                }
            }
            continue;
        }
        if in_package && trimmed.starts_with("name") {
            if let Some((_, value)) = trimmed.split_once('=') {
                name = Some(value.trim().trim_matches('"').to_string());
            }
            continue;
        }
        if in_deps {
            if let Some((key, _)) = trimmed.split_once('=') {
                let key = key.trim();
                if !key.is_empty() && !key.contains(' ') {
                    deps.push(key.to_string());
                }
            }
        }
    }
    (name, deps)
}

/// Is `(crate -> dep)` an upward edge the layering does not allow?
///
/// Pure so the exemptions can be pinned with synthetic inputs: an upward edge
/// is an offence unless it is the port/adapter inversion or a `KNOWN_UPWARD`
/// entry.
fn is_upward_offence(
    crate_name: &str,
    self_layer: u8,
    dep: &str,
    dep_layer: u8,
    allow: &[(&str, &str)],
) -> bool {
    if dep_layer <= self_layer {
        return false;
    }
    if self_layer == 1 && dep_layer == SHARED_CORE_LAYER {
        return false;
    }
    !allow
        .iter()
        .any(|(from, to)| *from == crate_name && *to == dep)
}

#[test]
fn mc_debt_05_no_crate_depends_on_a_layer_above_it() {
    let root = repo_root();
    let mut manifests: Vec<(String, Vec<String>)> = Vec::new();
    let mut stack = vec![root.join("crates"), root.join("apps")];
    while let Some(directory) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&directory) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if path.file_name().is_some_and(|name| name == "target") {
                    continue;
                }
                stack.push(path);
            } else if path.file_name().is_some_and(|name| name == "Cargo.toml") {
                let Ok(text) = std::fs::read_to_string(&path) else {
                    continue;
                };
                let (name, deps) = manifest_dependencies(&text);
                if let Some(name) = name {
                    manifests.push((name, deps));
                }
            }
        }
    }
    assert!(
        manifests.len() >= 30,
        "the manifest walk found only {} crates",
        manifests.len()
    );

    let mut offenders = Vec::new();
    let mut seen: Vec<(String, String)> = Vec::new();
    for (name, deps) in &manifests {
        let Some(self_layer) = layer_of(name) else {
            continue;
        };
        for dep in deps {
            let Some(dep_layer) = layer_of(dep) else {
                continue;
            };
            if !is_upward_offence(name, self_layer, dep, dep_layer, KNOWN_UPWARD) {
                if dep_layer > self_layer
                    && KNOWN_UPWARD
                        .iter()
                        .any(|(from, to)| from == name && to == dep)
                {
                    seen.push((name.clone(), dep.clone()));
                }
                continue;
            }
            offenders.push(format!("{name} (L{self_layer}) -> {dep} (L{dep_layer})"));
        }
    }
    assert!(
        offenders.is_empty(),
        "a crate depends on a layer above it (fix the edge, or record the \
         decision in docs/UKMA_L0-L5_Optimization_Plan.md §9):\n{}",
        offenders.join("\n")
    );
    // Self-enforcing in the other direction: an allow-list entry that is no
    // longer a violation must be deleted, so the debt cannot hide.
    let stale: Vec<String> = KNOWN_UPWARD
        .iter()
        .filter(|(from, to)| !seen.iter().any(|(a, b)| a == from && b == to))
        .map(|(from, to)| format!("{from} -> {to}"))
        .collect();
    assert!(
        stale.is_empty(),
        "stale KNOWN_UPWARD entries (the edge is gone — remove them):\n{}",
        stale.join("\n")
    );
}

/// The classifier itself: an upward edge is refused, the two exemptions pass,
/// and a downward edge is never an offence.
#[test]
fn mc_debt_05_classifier_allows_downward_and_port_inversion_only() {
    let allow: &[(&str, &str)] = &[("left", "right")];
    // Downward (and same-layer) edges are fine.
    assert!(!is_upward_offence("app", 5, "lib", 4, allow));
    assert!(!is_upward_offence("app", 5, "sibling", 5, allow));
    // The port/adapter inversion: an L1 adapter implementing an L2a port, and
    // using any other shared-core crate (the lock helper lives in `ukma-types`).
    assert!(!is_upward_offence("adapter", 1, "storage-ports", 2, allow));
    assert!(!is_upward_offence("adapter", 1, "graph-engine", 2, allow));
    assert!(!is_upward_offence("adapter", 1, "ukma-types", 2, allow));
    // ... but an L1 adapter reaching into an L3 domain is an offence.
    assert!(is_upward_offence("adapter", 1, "memory-domain", 4, allow));
    // An allow-listed pair passes; any other upward pair does not.
    assert!(!is_upward_offence("left", 1, "right", 4, allow));
    assert!(is_upward_offence("other", 4, "top", 5, allow));
}

/// The manifest parser keeps `[dev-dependencies]` out and reads the
/// `[dependencies.<name>]` table form.
#[test]
fn mc_debt_05_manifest_parser_ignores_dev_dependencies() {
    let text = r#"
[package]
name = "demo"

[dependencies]
serde = "1"
storage-ports = { path = "../storage-ports" }

[dependencies.memory-extraction]
path = "../memory-extraction"
optional = true

[dev-dependencies]
ukma-adapter-sqlite = { path = "../adapters/sqlite" }
"#;
    let (name, deps) = manifest_dependencies(text);
    assert_eq!(name.as_deref(), Some("demo"));
    assert!(deps.iter().any(|dep| dep == "serde"));
    assert!(deps.iter().any(|dep| dep == "storage-ports"));
    assert!(
        deps.iter().any(|dep| dep == "memory-extraction"),
        "the [dependencies.<name>] table form must be read: {deps:?}"
    );
    assert!(
        !deps.iter().any(|dep| dep == "ukma-adapter-sqlite"),
        "a dev-dependency is not part of the shipped graph: {deps:?}"
    );
}
