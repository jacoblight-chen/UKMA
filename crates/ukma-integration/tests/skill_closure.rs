//! Phase 12 S12-S11 / G-211: skill completion (ADR-110) —
//! `memory.skill_find`, `memory.skill_validate`, `memory.skill_audit`.
//! Test IDs: MAPI-46 (`skill_find`), MAPI-47 (`skill_validate`),
//! MAPI-48 (`skill_audit`).
//!
//! Drives the public gateway: a skill is registered and its `SKILL.md` is
//! validated (a failing document is a 200 + `violations[]`, never an error
//! code), skills are found by text (the lexical arm offline, the semantic arm
//! when an embedder is wired — `mode` labels which ran), and a skill's
//! append-only change history is audited (ownership is the last writer).
//! Exercises the five classes (positive, validation, authorization,
//! not-found, cross-scope/no-leak).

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

const TENANT: &str = "tenant-skill";
const PROJECT: &str = "project-skill";
const PRINCIPAL: &str = "principal-skill";
/// The profile id the domain embeds the skill corpus under.
const PROFILE: &str = "skill";
/// The scope the three read ops require.
const READ: &[&str] = &["memory:read"];
/// The scope `skill_register` requires, plus read.
const WRITE: &[&str] = &["memory:procedure_write", "memory:read"];
/// A scope that grants neither — for the FORBIDDEN cases.
const NONE: &[&str] = &["namespace:write"];

static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn context(tenant: &str, scopes: &[&str]) -> RequestContext {
    RequestContext {
        request_id: "req-skill".into(),
        trace_id: "trace-skill".into(),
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

fn write_ctx() -> RequestContext {
    context(TENANT, WRITE)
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

/// Register a skill through the gateway.
fn register(gateway: &ukma_mcp::Gateway, name: &str, description: &str, body: &str) -> Value {
    ok(
        gateway,
        "memory.skill_register",
        &write_ctx(),
        json!({
            "name": name,
            "description": description,
            "body": body,
            "requires": []
        }),
    )
}

/// A well-formed `SKILL.md` (frontmatter with `name` + `description`).
fn valid_skill_md() -> String {
    "---\nname: alpha\ndescription: alpha works with the database\n---\n\n# Alpha\n\nBody.\n"
        .to_string()
}

/// An embedder that maps text to a deterministic bag-of-words vector, so the
/// semantic arm ranks by shared tokens (a stand-in for a real model).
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
fn a_valid_skill_document_validates_clean() {
    let gateway = gateway(READ, None);
    let data = ok(
        &gateway,
        "memory.skill_validate",
        &read_ctx(),
        json!({ "body": valid_skill_md() }),
    );
    assert_eq!(data["valid"], true);
    assert_eq!(data["violations"].as_array().map(Vec::len).unwrap_or(0), 0);
}

#[test]
fn find_offline_ranks_by_lexical_overlap() {
    let gateway = gateway(WRITE, None);
    register(&gateway, "alpha", "alpha works with the database", "body-a");
    register(&gateway, "beta", "beta handles the network", "body-b");
    let data = ok(
        &gateway,
        "memory.skill_find",
        &read_ctx(),
        json!({ "query": "database" }),
    );
    assert_eq!(data["mode"], "lexical");
    let hits = data["hits"].as_array().expect("hits");
    assert_eq!(
        hits.len(),
        1,
        "only the skill that mentions the query matches: {hits:?}"
    );
    assert_eq!(hits[0]["name"], "alpha");
    assert!(hits[0]["score"].as_f64().unwrap() > 0.0);
    // Progressive disclosure: an L0 line is present, never the body.
    assert!(hits[0]["abstract_line"].as_str().is_some());
    assert!(hits[0]["uri"].as_str().unwrap().starts_with("ukma://"));
}

#[test]
fn find_with_a_wired_embedder_ranks_semantically() {
    let gateway = gateway(WRITE, Some(Arc::new(StubEmbedder)));
    register(&gateway, "alpha", "alpha works with the database", "body-a");
    register(&gateway, "beta", "beta handles the network", "body-b");
    let data = ok(
        &gateway,
        "memory.skill_find",
        &read_ctx(),
        json!({ "query": "database" }),
    );
    assert_eq!(data["mode"], "semantic");
    let hits = data["hits"].as_array().expect("hits");
    assert_eq!(
        hits.len(),
        1,
        "only the skill that shares a token matches: {hits:?}"
    );
    assert_eq!(hits[0]["name"], "alpha");
    assert!(hits[0]["score"].as_f64().unwrap() > 0.0);
}

#[test]
fn a_skill_audit_records_the_registered_then_updated_lifecycle() {
    let gateway = gateway(WRITE, None);
    register(&gateway, "gamma", "gamma version one", "first body");
    // Re-register with a changed body: a version bump, an `updated` entry.
    register(&gateway, "gamma", "gamma version two", "second body");
    let data = ok(
        &gateway,
        "memory.skill_audit",
        &read_ctx(),
        json!({ "name": "gamma" }),
    );
    assert_eq!(data["name"], "gamma");
    let entries = data["entries"].as_array().expect("entries");
    assert_eq!(entries.len(), 2, "one entry per write: {entries:?}");
    assert_eq!(entries[0]["version"], 1);
    assert_eq!(entries[0]["action"], "registered");
    assert_eq!(entries[1]["version"], 2);
    assert_eq!(entries[1]["action"], "updated");
    // Ownership is the last writer.
    assert_eq!(
        data["owner"].as_str(),
        Some(PRINCIPAL),
        "no agent id, so the principal is the writer"
    );
}

// -- validation ----------------------------------------------------------------

#[test]
fn a_document_without_a_name_reports_a_structured_violation() {
    let gateway = gateway(READ, None);
    let body = "---\ndescription: no name here\n---\n\nBody.\n";
    let data = ok(
        &gateway,
        "memory.skill_validate",
        &read_ctx(),
        json!({ "body": body }),
    );
    assert_eq!(data["valid"], false);
    let violations = data["violations"].as_array().expect("violations");
    assert!(
        violations
            .iter()
            .any(|v| v["field"] == "name" && v["code"] == "MISSING"),
        "a missing name is a named violation: {violations:?}"
    );
}

#[test]
fn a_bad_name_format_reports_a_format_violation() {
    let gateway = gateway(READ, None);
    // `^UPPER` fails `^[a-z0-9][a-z0-9-]*$`.
    let body = "---\nname: ^UPPER\ndescription: a name with the wrong shape\n---\n\nBody.\n";
    let data = ok(
        &gateway,
        "memory.skill_validate",
        &read_ctx(),
        json!({ "body": body }),
    );
    assert_eq!(data["valid"], false);
    let violations = data["violations"].as_array().expect("violations");
    assert!(
        violations
            .iter()
            .any(|v| v["field"] == "name" && v["code"] == "FORMAT"),
        "a malformed name is a named violation: {violations:?}"
    );
}

#[test]
fn a_document_without_a_description_reports_a_violation() {
    let gateway = gateway(READ, None);
    let body = "---\nname: alpha\n---\n\nBody.\n";
    let data = ok(
        &gateway,
        "memory.skill_validate",
        &read_ctx(),
        json!({ "body": body }),
    );
    assert_eq!(data["valid"], false);
    let violations = data["violations"].as_array().expect("violations");
    assert!(
        violations
            .iter()
            .any(|v| v["field"] == "description" && v["code"] == "MISSING"),
        "a missing description is a named violation: {violations:?}"
    );
}

#[test]
fn an_oversized_document_reports_a_limit_violation() {
    let gateway = gateway(READ, None);
    let body = format!(
        "---\nname: alpha\ndescription: a body above the cap\n---\n\n{}",
        "x".repeat(64 * 1024)
    );
    let data = ok(
        &gateway,
        "memory.skill_validate",
        &read_ctx(),
        json!({ "body": body }),
    );
    assert_eq!(data["valid"], false);
    let violations = data["violations"].as_array().expect("violations");
    assert!(
        violations
            .iter()
            .any(|v| v["field"] == "size" && v["code"] == "LIMIT"),
        "an oversized body is a named violation: {violations:?}"
    );
}

#[test]
fn validating_an_empty_body_is_invalid_argument() {
    let gateway = gateway(READ, None);
    let err = error(
        &gateway,
        "memory.skill_validate",
        &read_ctx(),
        json!({ "body": "" }),
    );
    assert_eq!(code(&err), "INVALID_ARGUMENT");
}

#[test]
fn finding_with_zero_max_results_is_invalid_argument() {
    let gateway = gateway(WRITE, None);
    register(&gateway, "alpha", "alpha works with the database", "body-a");
    let err = error(
        &gateway,
        "memory.skill_find",
        &read_ctx(),
        json!({ "query": "database", "max_results": 0 }),
    );
    assert_eq!(code(&err), "INVALID_ARGUMENT");
}

// -- authorization -------------------------------------------------------------

#[test]
fn find_is_forbidden_without_memory_read() {
    let gateway = gateway(NONE, None);
    let err = error(
        &gateway,
        "memory.skill_find",
        &none_ctx(),
        json!({ "query": "database" }),
    );
    assert_eq!(code(&err), "FORBIDDEN");
}

#[test]
fn validate_is_forbidden_without_memory_read() {
    let gateway = gateway(NONE, None);
    let err = error(
        &gateway,
        "memory.skill_validate",
        &none_ctx(),
        json!({ "body": valid_skill_md() }),
    );
    assert_eq!(code(&err), "FORBIDDEN");
}

#[test]
fn audit_is_forbidden_without_memory_read() {
    let gateway = gateway(NONE, None);
    let err = error(
        &gateway,
        "memory.skill_audit",
        &none_ctx(),
        json!({ "name": "alpha" }),
    );
    assert_eq!(code(&err), "FORBIDDEN");
}

#[test]
fn find_is_admitted_with_memory_read() {
    let gateway = gateway(WRITE, None);
    register(&gateway, "alpha", "alpha works with the database", "body-a");
    let data = ok(
        &gateway,
        "memory.skill_find",
        &read_ctx(),
        json!({ "query": "database" }),
    );
    assert_eq!(data["mode"], "lexical");
}

// -- not-found -----------------------------------------------------------------

#[test]
fn auditing_an_absent_skill_is_not_found() {
    let gateway = gateway(READ, None);
    // `alpha` was never registered here.
    let err = error(
        &gateway,
        "memory.skill_audit",
        &read_ctx(),
        json!({ "name": "alpha" }),
    );
    assert_eq!(code(&err), "NOT_FOUND");
}

// -- cross-scope / no-leak -----------------------------------------------------

#[test]
fn skills_do_not_leak_across_service_instances() {
    // Two independent services: a skill registered in one is not visible in the
    // other (skills are global per service instance, matching `skill_list`).
    let first = MemoryService::new();
    let first_gateway = gateway_on(WRITE, Arc::new(first));
    register(
        &first_gateway,
        "alpha",
        "alpha works with the database",
        "body-a",
    );

    let second = MemoryService::new();
    let second_gateway = gateway_on(READ, Arc::new(second));
    let data = ok(
        &second_gateway,
        "memory.skill_find",
        &read_ctx(),
        json!({ "query": "database" }),
    );
    let hits = data["hits"].as_array().expect("hits");
    assert!(
        hits.is_empty(),
        "the second service never saw the first's skill: {hits:?}"
    );
}
