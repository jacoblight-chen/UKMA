//! Phase 11 S10 / G-110: `memory.import_history`, end to end (ADR-098).
//!
//! Drives the public gateway with the five matrix classes (positive, invalid
//! schema, authorization, version + idempotency, cross-scope) and the
//! ADR-098 scenario (import → the content is searchable → replay is a no-op;
//! preview does not consume the key; the same key with different content is
//! an idempotency conflict).

use std::sync::Arc;

use code_intelligence::parsers::engine::UnifiedParser;
use code_intelligence::pro::ProService;
use code_intelligence::service::{CodeIntelligenceService, InMemorySources};
use document_intelligence::parsers::DocumentParsers;
use document_intelligence::service::{DocumentService, InMemoryDocuments};
use memory_domain::service::MemoryService;
use serde_json::{json, Value};
use traceability_engine::service::TraceabilityService;
use ukma_contracts::{Consistency, RequestContext, RequestEnvelope, ScopeRef};
use ukma_mcp::gateway::StaticScopes;
use ukma_mcp::{build, JobIndex};

const TENANT: &str = "tenant-import";
const PROJECT: &str = "project-import";
const PRINCIPAL: &str = "principal-import";
/// The scopes a caller requesting `memory.import_history` needs.
const IMPORT_SCOPES: &[&str] = &["memory:read", "memory:write", "memory:import"];

static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// A request context in `tenant` (agent `agent`), requesting `scopes`.
fn ctx(agent: &str, tenant: &str, scopes: &[&str]) -> RequestContext {
    RequestContext {
        request_id: "req-import".into(),
        trace_id: "trace-import".into(),
        scope: ScopeRef {
            tenant_id: tenant.into(),
            project_id: PROJECT.into(),
            repo_id: None,
            workspace_id: None,
            agent_id: Some(agent.to_string()),
            session_id: None,
        },
        principal_id: PRINCIPAL.into(),
        scopes: scopes.iter().map(|s| s.to_string()).collect(),
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: None,
        expected_etag: None,
        delegation_token: None,
    }
}

/// Build a gateway granting the resolver `granted` (so a caller requesting a
/// scope outside `granted` is forbidden).
fn system(granted: &[&str]) -> ukma_mcp::Gateway {
    let services = ukma_mcp::Services {
        code: Arc::new(CodeIntelligenceService::new(
            Arc::new(UnifiedParser::new()),
            Arc::new(InMemorySources::new()),
        )),
        document: Arc::new(DocumentService::new(
            Arc::new(DocumentParsers::new()),
            Arc::new(InMemoryDocuments::new()),
        )),
        memory: Arc::new(MemoryService::new()),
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
    build(&services)
        .expect("the gateway builds")
        .with_scope_resolver(Arc::new(StaticScopes::new().grant(PRINCIPAL, granted)))
}

/// Dispatch one operation.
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

/// A minimal flat turn-array chat log as the `content` string (the wire
/// `HistoryImport.content` is a string), with a searchable marker.
fn chat_log() -> Value {
    json!(
        r#"[{"role":"user","content":"explain the import marker g110"},{"role":"assistant","content":"the import marker g110 is a probe token"}]"#
    )
}

/// Build the `memory.import_history` input. The wire schema requires
/// `import_key` (the CLI derives the default key; the gateway tests pass
/// explicit keys).
fn import_input(content: Value, import_key: &str, preview: bool) -> Value {
    json!({
        "content": content,
        "import_key": import_key,
        "preview": preview,
    })
}

/// Positive: the import succeeds, reports provenance, and the imported turn
/// text is searchable through `memory.search` (G-110, S11-S10).
#[test]
fn an_import_succeeds_and_the_content_is_searchable() {
    let gateway = system(IMPORT_SCOPES);
    let caller = ctx("agent-import", TENANT, IMPORT_SCOPES);

    let data = ok(
        &gateway,
        "memory.import_history",
        &caller,
        import_input(chat_log(), "key-positive", false),
    );
    assert_eq!(data["changed"], true, "{data}");
    assert_eq!(data["idempotent_replay"], false, "{data}");
    assert_eq!(data["turn_count"], 2, "{data}");
    assert_eq!(
        data["provenance"]["import_key"], data["import_key"],
        "{data}"
    );

    let search = ok(
        &gateway,
        "memory.search",
        &caller,
        json!({
            "query": {
                "query": "import marker g110",
                "kinds": [],
                "max_results": 20,
                "detail": "full",
                "max_tokens": 400
            }
        }),
    );
    let results = search["items"].as_array().expect("search items");
    assert!(
        results.iter().any(|hit| {
            hit["summary"]
                .as_str()
                .is_some_and(|summary| summary.contains("import marker g110"))
                || hit["content"]
                    .as_str()
                    .is_some_and(|content| content.contains("import marker g110"))
        }),
        "the imported turn must be searchable, got {search}"
    );
}

/// ADR-098: a replay with the same key and the same content is a no-op (no
/// second episode), while the same key with different content is an
/// idempotency conflict.
#[test]
fn a_replay_is_a_noop_and_a_key_reuse_with_new_content_conflicts() {
    let gateway = system(IMPORT_SCOPES);
    let caller = ctx("agent-import", TENANT, IMPORT_SCOPES);

    let first = ok(
        &gateway,
        "memory.import_history",
        &caller,
        import_input(chat_log(), "key-import", false),
    );
    assert_eq!(first["changed"], true, "{first}");

    let replay = ok(
        &gateway,
        "memory.import_history",
        &caller,
        import_input(chat_log(), "key-import", false),
    );
    assert_eq!(replay["changed"], false, "{replay}");
    assert_eq!(replay["idempotent_replay"], true, "{replay}");

    let other = json!(r#"[{"role":"user","content":"an entirely different chat, same key"}]"#);
    let conflict = error(
        &gateway,
        "memory.import_history",
        &caller,
        import_input(other, "key-import", false),
    );
    assert_eq!(conflict["code"], "IDEMPOTENCY_CONFLICT", "{conflict}");
}

/// ADR-098: a preview consumes nothing — the same key can be used for the
/// real import afterwards.
#[test]
fn a_preview_does_not_consume_the_key() {
    let gateway = system(IMPORT_SCOPES);
    let caller = ctx("agent-import", TENANT, IMPORT_SCOPES);

    let preview = ok(
        &gateway,
        "memory.import_history",
        &caller,
        import_input(chat_log(), "key-preview", true),
    );
    assert_eq!(preview["changed"], false, "{preview}");
    assert!(
        preview["session_ids"]
            .as_array()
            .map(|items| items.is_empty())
            .expect("session_ids"),
        "a preview writes no sessions: {preview}"
    );
    assert_eq!(preview["provenance"], Value::Null, "{preview}");

    let real = ok(
        &gateway,
        "memory.import_history",
        &caller,
        import_input(chat_log(), "key-preview", false),
    );
    assert_eq!(real["changed"], true, "{real}");
}

/// Invalid schema: an empty `import_key` is an `INVALID_SCHEMA` at the
/// gateway (the request schema rejects it) and a malformed body too.
#[test]
fn a_malformed_import_body_is_an_invalid_schema() {
    let gateway = system(IMPORT_SCOPES);
    let caller = ctx("agent-import", TENANT, IMPORT_SCOPES);

    let invalid = error(
        &gateway,
        "memory.import_history",
        &caller,
        import_input(json!([]), "key-invalid", false),
    );
    assert_eq!(invalid["code"], "INVALID_SCHEMA", "{invalid}");

    let missing = error(
        &gateway,
        "memory.import_history",
        &caller,
        json!({"content": "[]", "preview": false}),
    );
    assert_eq!(missing["code"], "INVALID_SCHEMA", "{missing}");
}

/// Authorization: a caller whose granted scopes lack `memory:write` (the
/// op's required scope) is forbidden.
#[test]
fn an_ungranted_write_scope_is_forbidden() {
    let gateway = system(&["memory:read"]);
    let caller = ctx("agent-import", TENANT, &["memory:read", "memory:write"]);

    let forbidden = error(
        &gateway,
        "memory.import_history",
        &caller,
        import_input(chat_log(), "key-forbidden", false),
    );
    assert_eq!(forbidden["code"], "FORBIDDEN", "{forbidden}");
}

/// An input above the gateway's 1 MiB cap is rejected with
/// `INVALID_SCHEMA` (the service-level 16 MiB `RESOURCE_LIMIT` cap is covered
/// by the domain unit tests; the gateway cap binds first).
#[test]
fn an_oversized_import_is_an_invalid_schema_at_the_gateway() {
    let gateway = system(IMPORT_SCOPES);
    let caller = ctx("agent-import", TENANT, IMPORT_SCOPES);

    let content = json!("a".repeat(1024 * 1024 + 1));
    let invalid = error(
        &gateway,
        "memory.import_history",
        &caller,
        import_input(content, "key-oversized", false),
    );
    assert_eq!(invalid["code"], "INVALID_SCHEMA", "{invalid}");
}

/// Cross-scope: an import in tenant A is not visible to a search in tenant
/// B (tenant isolation at the gateway, not just in the domain).
#[test]
fn an_import_is_not_visible_to_another_tenant() {
    let gateway = system(IMPORT_SCOPES);
    let caller = ctx("agent-import", TENANT, IMPORT_SCOPES);
    let other_tenant = ctx("agent-import", "tenant-other", IMPORT_SCOPES);

    let data = ok(
        &gateway,
        "memory.import_history",
        &caller,
        import_input(chat_log(), "key-cross", false),
    );
    assert_eq!(data["changed"], true, "{data}");

    let search = ok(
        &gateway,
        "memory.search",
        &other_tenant,
        json!({
            "query": {
                "query": "import marker g110",
                "kinds": [],
                "max_results": 20,
                "detail": "full",
                "max_tokens": 400
            }
        }),
    );
    let results = search["items"]
        .as_array()
        .map(|items| items.is_empty())
        .unwrap_or(true);
    assert!(
        results,
        "tenant B must not see tenant A's import, got {search}"
    );
}
