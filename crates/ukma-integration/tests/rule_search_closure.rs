//! Phase 12 S12-S12 / G-212: rule search (ADR-111) — `memory.rule_search`.
//! Test ID: MAPI-49 (`rule_search`).
//!
//! Drives the public gateway: a rule is compiled (`rule_compile`) and the
//! compiled conditions are evaluated against a query document — a rule is a
//! hit when *every* clause holds, and a clause over an unsupplied field is
//! undecidable (fail-closed). With `query.text` and a wired embedder the
//! fuzzy arm ranks the remaining rules by similarity to the rule's rendered
//! conditions (`mode: hybrid`); offline the deterministic arm stands alone
//! (`mode: deterministic`). Every hit carries provenance: the rule id, the
//! compiled version and the matched conditions.
//! Exercises the five classes (positive, validation, authorization,
//! not-found, cross-scope/no-leak), plus the e2e chain
//! `rule_compile → rule_search` over the three fixtures (hit / miss / fuzzy).

use std::sync::Arc;

use code_intelligence::parsers::engine::UnifiedParser;
use code_intelligence::pro::ProService;
use code_intelligence::service::{CodeIntelligenceService, InMemorySources};
use document_intelligence::parsers::DocumentParsers;
use document_intelligence::service::{DocumentService, InMemoryDocuments};
use embedding_engine::EmbeddingPort;
use memory_domain::service::MemoryService;
use serde_json::{json, Value};
use traceability_engine::service::TraceabilityService;
use ukma_contracts::{Consistency, RequestContext, RequestEnvelope, ScopeRef};
use ukma_mcp::gateway::StaticScopes;
use ukma_mcp::{build, JobIndex};

const TENANT: &str = "tenant-rule";
const PROJECT: &str = "project-rule";
const PRINCIPAL: &str = "principal-rule";
/// The profile id the domain embeds the rule corpus under.
const PROFILE: &str = "rule";
/// The scope the read op requires.
const READ: &[&str] = &["memory:read"];
/// The scope `rule_compile` requires, plus read.
const MANAGE: &[&str] = &["memory:manage", "memory:read"];
/// A scope that grants neither — for the FORBIDDEN cases.
const NONE: &[&str] = &["namespace:write"];

static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn context(tenant: &str, scopes: &[&str]) -> RequestContext {
    RequestContext {
        request_id: "req-rule".into(),
        trace_id: "trace-rule".into(),
        scope: ScopeRef {
            tenant_id: tenant.into(),
            project_id: PROJECT.into(),
            repo_id: None,
            workspace_id: None,
            agent_id: None,
            session_id: None,
        },
        principal_id: PRINCIPAL.into(),
        scopes: scopes.iter().map(|scope| scope.to_string()).collect(),
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    }
}

fn read_ctx() -> RequestContext {
    context(TENANT, READ)
}

fn manage_ctx() -> RequestContext {
    context(TENANT, MANAGE)
}

fn none_ctx() -> RequestContext {
    context(TENANT, NONE)
}

/// Build a gateway over a fresh memory service, optionally with an embedder.
fn gateway(scopes: &[&str], embedder: Option<Arc<dyn EmbeddingPort>>) -> ukma_mcp::Gateway {
    let mut memory = MemoryService::new();
    if let Some(embedder) = embedder {
        memory = memory.with_embedder(embedder, PROFILE);
    }
    gateway_on(scopes, Arc::new(memory))
}

/// Build a gateway over a given memory service (so two gateways can each own
/// their own state for the no-leak case).
fn gateway_on(scopes: &[&str], memory: Arc<MemoryService>) -> ukma_mcp::Gateway {
    let services = ukma_mcp::Services {
        code: Arc::new(CodeIntelligenceService::new(
            Arc::new(UnifiedParser::new()),
            Arc::new(InMemorySources::new()),
        )),
        document: Arc::new(DocumentService::new(
            Arc::new(DocumentParsers::new()),
            Arc::new(InMemoryDocuments::new()),
        )),
        memory,
        database: Arc::new(database_intelligence::service::DatabaseService::new()),
        trace: Arc::new(TraceabilityService::new()),
        jobs: JobIndex::new(),
        pro: Arc::new(ProService::new()),
        storage: ukma_mcp::default_storage_status(),
        llm: serde_json::json!({"status": "unwired"}),
        packs: Arc::new(ukma_pack::PackStore::in_memory()),
        directory: ukma_mcp::default_directory(),
        oauth: Arc::new(std::sync::Mutex::new(ukma_mcp::oauth::OAuthBroker::new())),
        system_ops: Arc::new(ukma_mcp::SystemOpsState::default()),
        mcp_tools: Arc::new(ukma_mcp::McpToolRegistry::from_manifest()),
        kanban: Arc::new(ukma_mcp::KanbanStore::default()),
        hooks: Arc::new(ukma_mcp::IngestSourceStore::default()),
        skills: Arc::new(ukma_mcp::SkillStore::default()),
    };
    let gateway = build(&services).expect("the gateway builds");
    gateway.with_scope_resolver(Arc::new(StaticScopes::new().grant(PRINCIPAL, scopes)))
}

/// Dispatch one operation. A derived idempotency key is filled when the context
/// has none, so unrelated calls never collide.
fn dispatch(
    gateway: &ukma_mcp::Gateway,
    operation: &str,
    ctx: &RequestContext,
    input: Value,
) -> Value {
    let mut ctx = ctx.clone();
    if ctx.idempotency_key.is_none() {
        let sequence = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        ctx.idempotency_key = Some(format!("auto:{operation}:{sequence}"));
    }
    if ctx.expected_etag.is_none() {
        ctx.expected_etag = Some("\"auto-etag\"".to_string());
    }
    let response = gateway.dispatch(RequestEnvelope {
        api_version: "1".into(),
        operation: operation.into(),
        context: ctx,
        input,
    });
    serde_json::to_value(response).expect("envelope serialises")
}

fn ok(gateway: &ukma_mcp::Gateway, operation: &str, ctx: &RequestContext, input: Value) -> Value {
    let response = dispatch(gateway, operation, ctx, input);
    assert_eq!(
        response["status"], "ok",
        "{operation} should succeed, got {response}"
    );
    response["data"].clone()
}

fn error(
    gateway: &ukma_mcp::Gateway,
    operation: &str,
    ctx: &RequestContext,
    input: Value,
) -> Value {
    let response = dispatch(gateway, operation, ctx, input);
    assert_eq!(
        response["status"], "error",
        "{operation} should fail, got {response}"
    );
    response["error"].clone()
}

fn code(response: &Value) -> String {
    response["code"].as_str().unwrap_or("").to_string()
}

/// Compile a rule through the gateway.
fn compile(gateway: &ukma_mcp::Gateway, name: &str, expression: &str, action: &str) -> Value {
    ok(
        gateway,
        "memory.rule_compile",
        &manage_ctx(),
        json!({
            "name": name,
            "expression": expression,
            "action": action
        }),
    )
}

/// A well-formed query document (all fields supplied).
fn full_query() -> Value {
    json!({
        "query": {
            "kind": "semantic",
            "language": "en",
            "summary": "rotate the database",
            "content": "rotate the database nightly",
            "id": "rec-1",
            "trust": 0.9
        }
    })
}

/// An embedder that maps text to a deterministic bag-of-words vector, so the
/// fuzzy arm ranks by shared tokens (a stand-in for a real model).
struct StubEmbedder;

impl EmbeddingPort for StubEmbedder {
    fn embed(
        &self,
        _profile_id: &str,
        texts: &[String],
    ) -> embedding_engine::EmbeddingResult<Vec<Vec<f32>>> {
        Ok(texts
            .iter()
            .map(|text| {
                let mut vector = vec![0.0f32; 64];
                for token in memory_domain::search::tokenize(text) {
                    vector[dim(&token)] += 1.0;
                }
                vector
            })
            .collect())
    }
}

fn dim(token: &str) -> usize {
    let mut hash: u64 = 0;
    for byte in token.bytes() {
        hash = hash.wrapping_mul(31).wrapping_add(u64::from(byte));
    }
    (hash % 64) as usize
}

// -- positive -----------------------------------------------------------------

#[test]
fn a_full_match_is_a_deterministic_hit_with_provenance() {
    let gateway = gateway(MANAGE, None);
    let compiled = compile(
        &gateway,
        "rotate",
        "kind == semantic && summary contains rotate && trust >= 0.5",
        "act-rotate",
    );
    assert_eq!(compiled["version"], 1);

    let data = ok(&gateway, "memory.rule_search", &read_ctx(), full_query());
    assert_eq!(data["mode"], "deterministic");
    let hits = data["hits"].as_array().expect("hits are an array");
    assert_eq!(hits.len(), 1);
    let hit = &hits[0];
    assert_eq!(hit["rule_id"], "rule:rotate");
    assert_eq!(hit["version"], 1);
    assert_eq!(hit["score"], 1.0);
    // The provenance: the three compiled conditions, in compile order.
    let conditions = hit["matched_conditions"].as_array().expect("conditions");
    assert_eq!(conditions.len(), 3);
    assert_eq!(conditions[0]["field"], "kind");
    assert_eq!(conditions[0]["op"], "==");
    assert_eq!(conditions[0]["value"], "semantic");
    assert_eq!(conditions[1]["field"], "summary");
    assert_eq!(conditions[1]["op"], "contains");
    assert_eq!(conditions[1]["value"], "rotate");
    assert_eq!(conditions[2]["field"], "trust");
    assert_eq!(conditions[2]["op"], ">=");
    assert_eq!(conditions[2]["value"], "0.5");
}

#[test]
fn a_recompiled_rule_reports_its_new_version_in_the_provenance() {
    let gateway = gateway(MANAGE, None);
    compile(&gateway, "re", "kind == semantic", "act-re");
    // A new expression supersedes: the version bumps and the compiled
    // clauses are the new ones.
    let compiled = compile(&gateway, "re", "kind == semantic && trust >= 0.1", "act-re");
    assert_eq!(compiled["version"], 2);

    let data = ok(&gateway, "memory.rule_search", &read_ctx(), full_query());
    let hit = &data["hits"].as_array().expect("hits")[0];
    assert_eq!(hit["rule_id"], "rule:re");
    assert_eq!(hit["version"], 2);
    assert_eq!(
        hit["matched_conditions"]
            .as_array()
            .map(Vec::len)
            .unwrap_or(0),
        2
    );
}

#[test]
fn a_fuzzy_condition_ranks_by_similarity_when_wired() {
    let gateway = gateway(MANAGE, Some(Arc::new(StubEmbedder)));
    compile(
        &gateway,
        "fuzzy",
        "kind == semantic && summary contains database rotation",
        "act-fuzzy",
    );

    // No structured fields supplied: only the fuzzy arm can hit. The fuzzy
    // arm is threshold-gated (W-2.14, ADR-INT-002): the stub's bag-of-words
    // similarity here is ~0.47, so the request states a threshold of 0.3
    // under which the hit is recalled.
    let data = ok(
        &gateway,
        "memory.rule_search",
        &read_ctx(),
        json!({
            "query": { "text": "database rotation plan" },
            "threshold": 0.3
        }),
    );
    assert_eq!(data["mode"], "hybrid");
    let hits = data["hits"].as_array().expect("hits are an array");
    assert_eq!(hits.len(), 1);
    let hit = &hits[0];
    assert_eq!(hit["rule_id"], "rule:fuzzy");
    // A fuzzy hit scores strictly inside (0.0, 1.0).
    let score = hit["score"].as_f64().expect("score is a number");
    assert!(score > 0.0 && score < 1.0, "the fuzzy score is {score}");
    // The provenance is the conditions the similarity was computed against.
    let conditions = hit["matched_conditions"].as_array().expect("conditions");
    assert_eq!(conditions.len(), 2);
    assert_eq!(conditions[1]["value"], "database rotation");
}

#[test]
fn a_full_match_outranks_its_own_fuzzy_arm() {
    let gateway = gateway(MANAGE, Some(Arc::new(StubEmbedder)));
    compile(&gateway, "both", "kind == semantic", "act-both");

    // The document is a full match (score 1.0) *and* the text shares tokens
    // with the rendered conditions: the rule appears once, at 1.0.
    let data = ok(
        &gateway,
        "memory.rule_search",
        &read_ctx(),
        json!({
            "query": {
                "kind": "semantic",
                "text": "semantic kind note"
            }
        }),
    );
    assert_eq!(data["mode"], "hybrid");
    let hits = data["hits"].as_array().expect("hits are an array");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0]["rule_id"], "rule:both");
    assert_eq!(hits[0]["score"], 1.0);
}

// -- e2e: rule_compile -> rule_search, the three fixtures ----------------------

#[test]
fn the_e2e_chain_compiles_then_searches_with_complete_provenance() {
    let gateway = gateway(MANAGE, Some(Arc::new(StubEmbedder)));
    // Fixture: hit — every clause holds for the query document.
    compile(
        &gateway,
        "hit",
        "kind == semantic && summary contains rotate",
        "act-hit",
    );
    // Fixture: miss — a clause that cannot hold (trust below the bound).
    compile(&gateway, "miss", "trust >= 0.99", "act-miss");
    // Fixture: fuzzy — not a full match (a clause over an unsupplied field),
    // but the text shares tokens with its rendered conditions.
    compile(
        &gateway,
        "fuzzy",
        "language == en && summary contains database",
        "act-fuzzy",
    );

    // The fuzzy arm is threshold-gated (W-2.14, ADR-INT-002): the stub's
    // similarity for the fuzzy fixture is ~0.32 (the miss fixture is 0), so
    // the request states a threshold of 0.2 — it recalls the fuzzy fixture
    // and still excludes the miss fixture.
    let data = ok(
        &gateway,
        "memory.rule_search",
        &read_ctx(),
        json!({
            "query": {
                "kind": "semantic",
                "summary": "rotate the database",
                "trust": 0.9,
                "text": "database plan"
            },
            "threshold": 0.2
        }),
    );
    assert_eq!(data["mode"], "hybrid");
    let hits = data["hits"].as_array().expect("hits are an array");
    // The hit fixture first (score 1.0), the fuzzy fixture by similarity,
    // the miss fixture absent.
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0]["rule_id"], "rule:hit");
    assert_eq!(hits[0]["score"], 1.0);
    assert_eq!(hits[1]["rule_id"], "rule:fuzzy");
    assert!(hits[1]["score"].as_f64().unwrap() > 0.0);
    // The provenance is complete on every hit: id, version, at least one
    // condition with a non-empty field / op / value.
    for hit in hits {
        assert!(hit["rule_id"].as_str().unwrap().starts_with("rule:"));
        assert!(hit["version"].as_u64().unwrap_or(0) >= 1);
        let conditions = hit["matched_conditions"].as_array().expect("conditions");
        assert!(!conditions.is_empty());
        for condition in conditions {
            assert!(!condition["field"].as_str().unwrap().is_empty());
            assert!(!condition["op"].as_str().unwrap().is_empty());
            assert!(!condition["value"].as_str().unwrap().is_empty());
        }
    }
}

// -- validation -----------------------------------------------------------------

#[test]
fn max_results_zero_is_invalid_argument() {
    let gateway = gateway(READ, None);
    let error = error(
        &gateway,
        "memory.rule_search",
        &read_ctx(),
        json!({ "query": {}, "max_results": 0 }),
    );
    assert_eq!(code(&error), "INVALID_ARGUMENT");
}

// -- authorization ----------------------------------------------------------------

#[test]
fn rule_search_is_forbidden_without_memory_read() {
    let gateway = gateway(NONE, None);
    let error = error(
        &gateway,
        "memory.rule_search",
        &none_ctx(),
        json!({ "query": {} }),
    );
    assert_eq!(code(&error), "FORBIDDEN");
}

// -- not-found (a no-match is a 200, not an error) -------------------------------

#[test]
fn no_matching_rule_is_a_200_with_empty_hits() {
    let gateway = gateway(MANAGE, None);
    compile(&gateway, "only", "kind == episodic", "act-only");
    let data = ok(
        &gateway,
        "memory.rule_search",
        &read_ctx(),
        json!({ "query": { "kind": "semantic" } }),
    );
    assert_eq!(data["mode"], "deterministic");
    assert!(data["hits"].as_array().map(Vec::is_empty).unwrap_or(false));
}

#[test]
fn an_undecidable_clause_keeps_its_rule_out_of_the_hits() {
    let gateway = gateway(MANAGE, None);
    compile(
        &gateway,
        "partial",
        "kind == semantic && language == en",
        "act-partial",
    );
    // The query supplies `kind` but not `language`: the second clause is
    // undecidable and the rule is not a hit (fail-closed).
    let data = ok(
        &gateway,
        "memory.rule_search",
        &read_ctx(),
        json!({ "query": { "kind": "semantic" } }),
    );
    assert!(data["hits"].as_array().map(Vec::is_empty).unwrap_or(false));
}

#[test]
fn text_without_an_embedder_stays_deterministic() {
    // Offline: the fuzzy arm does not run at all, and the mode label says
    // so — the op is usable without an LLM.
    let gateway = gateway(MANAGE, None);
    compile(&gateway, "offline", "kind == semantic", "act-offline");
    let data = ok(
        &gateway,
        "memory.rule_search",
        &read_ctx(),
        json!({ "query": { "text": "semantic kind" } }),
    );
    assert_eq!(data["mode"], "deterministic");
    assert!(data["hits"].as_array().map(Vec::is_empty).unwrap_or(false));
}

// -- cross-scope / no-leak ------------------------------------------------------

#[test]
fn two_services_do_not_leak_rules() {
    let memory_a = Arc::new(MemoryService::new());
    let memory_b = Arc::new(MemoryService::new());
    let gateway_a = gateway_on(MANAGE, memory_a);
    let gateway_b = gateway_on(READ, memory_b);
    compile(&gateway_a, "only-a", "kind == semantic", "act-a");

    let data = ok(
        &gateway_b,
        "memory.rule_search",
        &read_ctx(),
        json!({ "query": { "kind": "semantic" } }),
    );
    assert!(data["hits"].as_array().map(Vec::is_empty).unwrap_or(false));
}
