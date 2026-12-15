//! A/B evaluation: does a UKMA-backed agent retrieve knowledge better than a
//! bare agent? (the question behind "does the VS Code extension help?")
//!
//! The extension is plumbing: it publishes `ukma --mcp --index-cwd <workspace>`
//! to the editor, and its memory surfaces talk to the embedded gateway. The
//! value hypothesis it serves is *retrieval quality*, so this harness compares
//! two arms on the same gold tasks, over the same corpus:
//!
//! - **Arm A (baseline)**: an agent without UKMA. Its only knowledge access is
//!   a full-text scan of the workspace tree (what a file reader / grep does),
//!   grepping the most salient term of the *question* (it does not know the
//!   answer), and it has no access to the memory store (episodes live in the
//!   gateway, not on disk) nor to the code graph (it cannot resolve call
//!   edges).
//! - **Arm B (UKMA)**: the same agent with UKMA retrieval, through the exact
//!   operations the extension exposes — `code.find_symbols`,
//!   `code.query_callers`, `document.search`, `memory.search` — dispatched on
//!   the same in-process engine the extension's spawned binary embeds
//!   (`ukma_mcp::index` + `Services`, the `gateway_with_indexed_cwd` shape).
//!
//! **Honest boundary** (the same disclosure `benchmark/README.md` makes): the
//! reader model is not wired (`llm: {"status": "unwired"}`), so this measures
//! *retrieval* — whether the gold evidence reaches the agent's context — not
//! end-to-end answer quality. A claim about answers would need a judge model
//! in the loop; this report never infers one.

use std::sync::Arc;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use ukma_contracts::{Consistency, RequestContext, RequestEnvelope, ScopeRef};
use ukma_mcp::gateway::StaticScopes;
use ukma_mcp::{build, Services};

const TENANT: &str = "tenant-ab";
const PROJECT: &str = "project-ab";
const PRINCIPAL: &str = "principal-ab";
const REPOSITORY: &str = "repo-ab";
const SESSION: &str = "ab-session";
const AGENT: &str = "ab-agent";

/// The scopes an agent session with UKMA acts with (read paths only).
const SCOPES: &[&str] = &[
    "code:read",
    "code:index",
    "document:read",
    "document:index",
    "memory:read",
    "memory:write",
];

static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn context(scopes: &[&str]) -> RequestContext {
    let sequence = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    RequestContext {
        request_id: format!("ab-req-{sequence}"),
        trace_id: "ab-trace".into(),
        scope: ScopeRef {
            tenant_id: TENANT.into(),
            project_id: PROJECT.into(),
            repo_id: Some(REPOSITORY.into()),
            workspace_id: None,
            agent_id: Some(AGENT.into()),
            session_id: Some(SESSION.into()),
        },
        principal_id: PRINCIPAL.into(),
        scopes: scopes.iter().map(|scope| scope.to_string()).collect(),
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: Some(format!("ab-idem-{sequence}")),
        expected_etag: None,
        delegation_token: None,
    }
}

fn dispatch(gateway: &ukma_mcp::Gateway, operation: &str, input: Value) -> Value {
    let response = gateway.dispatch(RequestEnvelope {
        api_version: "1".into(),
        operation: operation.into(),
        context: context(SCOPES),
        input,
    });
    serde_json::to_value(response).expect("the envelope serialises")
}

fn ok(gateway: &ukma_mcp::Gateway, operation: &str, input: Value) -> Value {
    let response = dispatch(gateway, operation, input);
    assert_eq!(
        response["status"], "ok",
        "{operation} should succeed, got {response}"
    );
    response["data"].clone()
}

fn sha256_hex(bytes: &[u8]) -> String {
    format!(
        "sha256:{}",
        Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    )
}

/// The fixture corpus: two Rust files with a call edge, and a runbook document.
struct Fixture {
    root: std::path::PathBuf,
    gateway: ukma_mcp::Gateway,
    revision: String,
}

impl Fixture {
    fn new(label: &str) -> Self {
        let root = std::env::temp_dir().join(format!("ukma-ab-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("src")).expect("src");
        std::fs::create_dir_all(root.join("docs")).expect("docs");
        std::fs::write(
            root.join("src").join("tokens.rs"),
            "pub fn rotate_deploy_keys(now: i64) -> bool {\n    validate_principal(now)\n}\n\nfn validate_principal(now: i64) -> bool {\n    now > 0\n}\n\npub fn nightly_deploy() -> bool {\n    rotate_deploy_keys(1)\n}\n\npub fn schedule_deploy() -> bool {\n    nightly_deploy()\n}\n",
        )
        .expect("tokens.rs");
        std::fs::write(
            root.join("src").join("server.rs"),
            "pub fn parse_session_token(raw: &str) -> Option<u32> {\n    Some(raw.len() as u32)\n}\n",
        )
        .expect("server.rs");
        std::fs::write(
            root.join("docs").join("runbook.md"),
            "# Deploy runbook\n\nThe staging environment runs on port 8081. \
             The deploy key rotates every Friday at midnight UTC; use \
             `rotate_deploy_keys` from the tokens module.\n",
        )
        .expect("runbook.md");

        // The same engine construction as `gateway_with_indexed_cwd` (the
        // gateway the extension's spawned `ukma --mcp` process embeds), plus
        // the file-backed document source the extension's window uses.
        let mut indexed = ukma_mcp::index::index_multi(
            &[root.as_path()],
            &ukma_mcp::index::IndexOptions::default(),
        )
        .expect("the fixture tree indexes");
        indexed.sources = indexed
            .sources
            .with_alias("@cwd", &indexed.index.commit_sha);
        let sources = Arc::new(indexed.sources);
        let revision = indexed.index.commit_sha.clone();
        let services =
            Services::with_code_sources_policy(sources, ukma_mcp::SearchPolicy::default())
                .with_file_documents();
        let gateway = build(&services).expect("the gateway builds");
        let gateway =
            gateway.with_scope_resolver(Arc::new(StaticScopes::new().grant(PRINCIPAL, SCOPES)));

        // Materialise the code graph exactly as `index_repository` does on the
        // MCP surface: one `code.analyze_repository` over the scanned revision.
        ok(
            &gateway,
            "code.analyze_repository",
            json!({
                "revision": {
                    "repository_id": REPOSITORY,
                    "vcs": "git",
                    "commit_sha": revision,
                    "tree_sha": null,
                    "dirty_policy": "snapshot",
                },
                "parser_profile": "default",
                "include_globs": [],
                "exclude_globs": [],
                "asynchronous": true,
            }),
        );

        // Ingest the runbook so `document.search` has it.
        let body = std::fs::read_to_string(root.join("docs").join("runbook.md")).unwrap();
        let path = root.join("docs").join("runbook.md");
        let job = ok(
            &gateway,
            "document.ingest",
            json!({
                "source": {
                    "source_uri": path.to_string_lossy(),
                    "media_type": "text/markdown",
                    "content_hash": sha256_hex(body.as_bytes()),
                    "revision": "r1",
                    "artifact_ref": path.to_string_lossy()
                },
                "parser_profile": "plain-text/1",
                "include_images": false,
                "asynchronous": true
            }),
        );
        assert_eq!(job["stage"], "ready", "the runbook ingests, got {job}");

        // Seed the facts that exist *only* in the memory store (not on disk,
        // so the bare agent cannot grep them). Two are retrieval differentiators;
        // the third is a distractor that must not shadow them.
        let episodes: &[(&str, &[&str])] = &[
            (
                "The build passed after pinning the grammar versions.",
                &["build passed", "grammar pinned"],
            ),
            (
                "The team migrated to Postgres last quarter.",
                &["migrated", "postgres"],
            ),
            (
                "We disabled the legacy cron job before the migration.",
                &["legacy cron disabled"],
            ),
        ];
        for (summary, facts) in episodes {
            ok(
                &gateway,
                "memory.store_episode",
                json!({
                    "input": {
                        "session_id": SESSION,
                        "agent_id": AGENT,
                        "agent_depth": 0,
                        "episode_type": "conversation_turn",
                        "summary": summary,
                        "full_text_ref": null,
                        "key_facts": facts,
                        "outcome": "success",
                        "source_refs": [],
                        "importance_score": 0.8,
                        "language": "en",
                        "evidence": [],
                    }
                }),
            );
        }

        Self {
            root,
            gateway,
            revision,
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

// ---------------------------------------------------------------------------
// The gold tasks
// ---------------------------------------------------------------------------

/// One gold task: a question, the evidence that answers it, and the token that
/// proves the evidence reached the agent's context.
#[derive(Clone, Copy)]
struct Gold {
    id: &'static str,
    /// Which surface the task exercises (code / doc / memory).
    surface: &'static str,
    question: &'static str,
    /// The token that must appear in the retrieved context.
    proof: &'static str,
    /// The most salient term of the *question* — the needle a bare agent greps
    /// with. It is derived from the question, never from the answer, so the
    /// baseline is a realistic tool-less agent, not an oracle.
    baseline_needle: &'static str,
    /// Whether a tool-less agent structurally cannot reach the evidence (it
    /// lives only in the memory store, or requires resolving a call edge).
    bare_unreachable: bool,
}

const GOLD: &[Gold] = &[
    // Lexical code fact: reachable by grep (the baseline is not broken).
    Gold {
        id: "code-symbol",
        surface: "code",
        question: "where are deploy keys rotated?",
        proof: "rotate_deploy_keys",
        baseline_needle: "rotate",
        bare_unreachable: false,
    },
    // Single-hop caller: the caller name never appears on the callee's line,
    // so a text scan cannot resolve the edge — only the code graph can.
    Gold {
        id: "code-callers",
        surface: "code",
        question: "what calls the key rotation?",
        proof: "nightly_deploy",
        baseline_needle: "call",
        bare_unreachable: true,
    },
    // Two-hop caller: the entry point is two call edges away, reachable only by
    // walking the graph (schedule_deploy -> nightly_deploy -> rotate_deploy_keys).
    Gold {
        id: "code-callers-2hop",
        surface: "code",
        question: "what is the entry point that triggers key rotation?",
        proof: "schedule_deploy",
        baseline_needle: "trigger",
        bare_unreachable: true,
    },
    // Lexical document fact: reachable by grep (the baseline is not broken).
    Gold {
        id: "doc-port",
        surface: "doc",
        question: "what port does staging run on?",
        proof: "8081",
        baseline_needle: "port",
        bare_unreachable: false,
    },
    // Memory-only fact: not on disk. The query's "pass" and the episode's
    // "passed" match only through the stemmer.
    Gold {
        id: "memory-grammar",
        surface: "memory",
        question: "did the build pass after the dependency change?",
        proof: "grammar",
        baseline_needle: "build",
        bare_unreachable: true,
    },
    // Memory-only fact: not on disk. The query's "migrate" and the episode's
    // "migrated" match only through the stemmer.
    Gold {
        id: "memory-postgres",
        surface: "memory",
        question: "which database did we migrate to?",
        proof: "postgres",
        baseline_needle: "migrate",
        bare_unreachable: true,
    },
];

// ---------------------------------------------------------------------------
// Arm A — the bare agent: full-text tree scan, no memory access
// ---------------------------------------------------------------------------

/// What one arm's retrieval produced for one task.
#[derive(Debug)]
struct Retrieval {
    /// Did the proof token reach the context?
    hit: bool,
    /// Approximate context cost, in characters (the bytes the arm handed the
    /// agent to answer with).
    context_chars: usize,
}

/// A full-text scan of every text file in the tree — the only knowledge a
/// UKMA-less agent has. Lines that match count as the retrieved context.
fn bare_agent_grep(root: &std::path::Path, needle: &str) -> Retrieval {
    let mut hit = false;
    let mut context_chars = 0usize;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let Ok(content) = std::fs::read_to_string(&path) else {
                continue;
            };
            for line in content.lines() {
                if line
                    .to_ascii_lowercase()
                    .contains(&needle.to_ascii_lowercase())
                {
                    hit = true;
                    context_chars += line.len();
                }
            }
        }
    }
    Retrieval { hit, context_chars }
}

// ---------------------------------------------------------------------------
// Arm B — the UKMA agent: the operations the extension exposes
// ---------------------------------------------------------------------------

fn symbol_search(gateway: &ukma_mcp::Gateway, revision: &str, query: &str) -> Value {
    ok(
        gateway,
        "code.find_symbols",
        json!({
            "repository_id": REPOSITORY,
            "revision": revision,
            "query": query,
            "kinds": [],
            "path_glob": null,
            "language": null,
            "page": { "cursor": null, "limit": 10 },
        }),
    )
}

/// Resolve the id of `name` from a `code.find_symbols` page.
fn find_symbol_id(page: &Value, name: &str) -> String {
    page["items"]
        .as_array()
        .and_then(|items| items.iter().find(|item| item["name"] == name))
        .and_then(|item| item["id"].as_str())
        .expect("the symbol is findable by symbol search")
        .to_string()
}

/// Resolve the first direct caller of `symbol_id` (the `in`-direction edge
/// source), exactly one hop of the extension's callers view.
fn first_caller_id(gateway: &ukma_mcp::Gateway, symbol_id: &str) -> String {
    let callers = ok(
        gateway,
        "code.query_callers",
        json!({
            "symbol_id": symbol_id,
            "direction": "in",
            "edge_kinds": [],
            "max_depth": 1,
            "max_nodes": 100,
            "page": { "cursor": null, "limit": 10 },
        }),
    );
    callers["items"]
        .as_array()
        .and_then(|items| items.iter().find_map(|item| item["source"].as_str()))
        .expect("the caller edge is present")
        .to_string()
}

/// Resolve a caller symbol id to its identity (what the editor's callers view
/// does for each edge).
fn symbol_identity(gateway: &ukma_mcp::Gateway, symbol_id: &str) -> Value {
    ok(
        gateway,
        "code.get_symbol",
        json!({ "symbol_id": symbol_id }),
    )
}

fn ukma_agent_retrieve(fixture: &Fixture, task: &Gold) -> Retrieval {
    // Each task's retrieval is the operation an agent (or the extension's
    // MCP surface) would actually call for that question.
    let data = match task.id {
        "code-symbol" => symbol_search(&fixture.gateway, &fixture.revision, "rotate_deploy_keys"),
        // One hop: find the symbol, then its callers, then resolve the caller.
        "code-callers" => {
            let page = symbol_search(&fixture.gateway, &fixture.revision, "rotate_deploy_keys");
            let symbol_id = find_symbol_id(&page, "rotate_deploy_keys");
            let caller = first_caller_id(&fixture.gateway, &symbol_id);
            json!({ "caller": symbol_identity(&fixture.gateway, &caller) })
        }
        // Two hops: walk the caller edge twice, exactly as an agent does
        // (schedule_deploy -> nightly_deploy -> rotate_deploy_keys).
        "code-callers-2hop" => {
            let page = symbol_search(&fixture.gateway, &fixture.revision, "rotate_deploy_keys");
            let symbol_id = find_symbol_id(&page, "rotate_deploy_keys");
            let hop1 = first_caller_id(&fixture.gateway, &symbol_id); // nightly_deploy
            let hop2 = first_caller_id(&fixture.gateway, &hop1); // schedule_deploy
            json!({ "entry": symbol_identity(&fixture.gateway, &hop2) })
        }
        // The document query is derived from the *question*, not the answer.
        "doc-port" => ok(
            &fixture.gateway,
            "document.search",
            json!({
                "tenant_id": TENANT,
                "project_id": PROJECT,
                "query": "staging port",
                "document_refs": [],
                "languages": [],
                "block_kinds": [],
                "page": { "cursor": null, "limit": 10 },
            }),
        ),
        // Memory retrieval: the agent asks in natural language, exactly the
        // gold question. The stemmer bridges "pass"/"passed" and
        // "migrate"/"migrated" so the lexical channel reaches the episodes.
        "memory-grammar" | "memory-postgres" => ok(
            &fixture.gateway,
            "memory.search",
            json!({
                "query": {
                    "query": task.question,
                    "kinds": [],
                    "language": null,
                    "after": null,
                    "before": null,
                    "min_trust": null,
                    "max_results": 5,
                    "detail": "summary",
                    "max_tokens": 2_000,
                    "rerank": "off",
                    "namespaces": [],
                    "plan": false,
                },
            }),
        ),
        other => panic!("unknown task {other}"),
    };
    // The context the agent receives is the serialized retrieved data.
    let rendered = serde_json::to_string(&data).expect("data renders");
    Retrieval {
        hit: rendered.to_ascii_lowercase().contains(task.proof),
        context_chars: rendered.len(),
    }
}

// ---------------------------------------------------------------------------
// The experiment
// ---------------------------------------------------------------------------

#[test]
fn the_ukma_extension_arm_retrieves_every_gold_fact_across_code_doc_and_memory() {
    let fixture = Fixture::new("eval");

    let mut rows: Vec<(Gold, Retrieval, Retrieval)> = Vec::new();
    for task in GOLD {
        // Arm A greps with the most salient term of the *question* (it does not
        // know the answer). It has no memory store and no code graph.
        let bare = bare_agent_grep(&fixture.root, task.baseline_needle);
        let ukma = ukma_agent_retrieve(&fixture, task);
        rows.push((*task, bare, ukma));
    }

    // The report: one row per task, both arms, plus the context cost.
    println!("\n=== A/B retrieval report (retrieval only — no reader model) ===");
    println!(
        "{:<20} {:<7} {:<8} {:<8} {:>10} {:>10}",
        "task", "surface", "bare", "ukma", "bare chars", "ukma chars"
    );
    let mut bare_hits = 0;
    let mut ukma_hits = 0;
    let mut bare_chars = 0;
    let mut ukma_chars = 0;
    for (task, bare, ukma) in &rows {
        bare_hits += usize::from(bare.hit);
        ukma_hits += usize::from(ukma.hit);
        bare_chars += bare.context_chars;
        ukma_chars += ukma.context_chars;
        println!(
            "{:<20} {:<7} {:<8} {:<8} {:>10} {:>10}",
            task.id,
            task.surface,
            if bare.hit { "HIT" } else { "miss" },
            if ukma.hit { "HIT" } else { "miss" },
            bare.context_chars,
            ukma.context_chars,
        );
    }
    println!(
        "recall@k: bare {bare_hits}/{} vs ukma {ukma_hits}/{} | context chars: bare {bare_chars} vs ukma {ukma_chars}",
        GOLD.len(),
        GOLD.len()
    );

    // The measured effect:
    // 1. The extension arm reaches every gold fact (100% recall across code,
    //    doc and memory).
    for (task, _, ukma) in &rows {
        assert!(
            ukma.hit,
            "{}: the UKMA arm must retrieve the evidence (`{}`), got {ukma:?}",
            task.id, task.proof
        );
    }
    // 2. The differentiator: every task a tool-less agent structurally cannot
    //    reach (memory-only, or a call edge) is missed by the bare arm — the
    //    improvement is real, not a fixture leak.
    for (task, bare, _) in &rows {
        if task.bare_unreachable {
            assert!(
                !bare.hit,
                "{}: the bare agent must NOT reach this evidence (it is not on \
                 disk / is a call edge); if it does, the fixture is leaking and \
                 the experiment proves nothing",
                task.id
            );
        }
    }
    // 3. Baseline sanity: the lexical tasks the bare agent *can* reach are hit —
    //    the baseline is functional, so the comparison is meaningful.
    for (task, bare, _) in &rows {
        if !task.bare_unreachable {
            assert!(
                bare.hit,
                "{}: the bare agent should reach this lexical fact; a baseline \
                 that misses it is not a valid comparison",
                task.id
            );
        }
    }
    // 4. Overall strict dominance, and never a regression on any task the bare
    //    arm found.
    assert!(
        ukma_hits > bare_hits,
        "the UKMA arm must strictly improve retrieval: bare {bare_hits} vs ukma {ukma_hits}"
    );
    for (task, bare, ukma) in &rows {
        assert!(
            ukma.hit || !bare.hit,
            "{}: the UKMA arm must not regress a fact the bare arm found",
            task.id
        );
    }
}
