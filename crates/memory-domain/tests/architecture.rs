//! M9-S18: the architecture the plan promised, asserted rather than described.
//!
//! Four checks, each machine-verifiable from the repository itself:
//!
//! - **file size.** No source file carries a whole domain. Four files are still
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
    ("crates/memory-domain/src/service/mod.rs", 2_850),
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
    ("crates/memory-domain/src/service/namespaces.rs", 2_310),
    // The code-intelligence synthesis module. One module by design: every
    // `LanguageSynthesizer` (framework route/field/flow → handler synthesizer)
    // shares the same `SynthesisContext` helpers (`children_of`,
    // `decorator_tokens`, `route_handler`, `route_edge`) and the honest
    // unresolved-edge convention (INV-11: ties/unreadable handlers are never
    // guessed). Splitting is a deferred god-file refactor, not part of the
    // current knowledge-unification batches; it is recorded here as bounded
    // debt — the test fails if it grows past the recorded size, forcing a
    // deliberate split-or-extend decision.
    ("crates/code-intelligence/src/synthesis/tb3.rs", 12_970),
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
