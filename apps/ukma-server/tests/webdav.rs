#![cfg(feature = "webdav")]
//! Phase 10 S10-S04 / G-104: the WebDAV surface (ADR-083) — the six WebDAV
//! methods over the `ukma://` namespace ops (ADR-080), an envelope client.
//!
//! Covers the six methods' positive paths, the ACL negatives (a foreign tenant
//! never reveals existence), the four failure paths (etag conflict, cross-scope,
//! read-only violation, missing), and the feature-off 404 (the route is absent,
//! not stubbed — never a 501).

use std::sync::Arc;

use code_intelligence::parsers::engine::UnifiedParser;
use code_intelligence::pro::ProService;
use code_intelligence::service::{CodeIntelligenceService, InMemorySources};
use document_intelligence::parsers::DocumentParsers;
use document_intelligence::service::{DocumentService, InMemoryDocuments};
use memory_domain::service::MemoryService;
use serde_json::json;
use traceability_engine::service::TraceabilityService;
use ukma_contracts::{Consistency, RequestContext, RequestEnvelope, ScopeRef};
use ukma_mcp::gateway::StaticScopes;
use ukma_mcp::{build, JobIndex};
use ukma_server::{HttpRequest, Server};

const TENANT: &str = "tenant-dav";
const PROJECT: &str = "project-dav";
/// The principal the WebDAV surface uses when no bearer is presented (the
/// scope resolver must grant to this name).
const PRINCIPAL: &str = "webdav";
/// The scopes the resolver grants (the WebDAV write ops need `namespace:write`).
const ALL_SCOPES: &[&str] = &["namespace:write", "memory:read"];

/// Build a server with the WebDAV surface, granting the resolver the scopes.
fn server(read_only: bool) -> Server {
    let memory = Arc::new(MemoryService::new());
    let services = ukma_mcp::Services {
        code: Arc::new(CodeIntelligenceService::new(
            Arc::new(UnifiedParser::new()),
            Arc::new(InMemorySources::new()),
        )),
        document: Arc::new(DocumentService::new(
            Arc::new(DocumentParsers::new()),
            Arc::new(InMemoryDocuments::new()),
        )),
        memory: memory.clone(),
        trace: Arc::new(TraceabilityService::new()),
        jobs: JobIndex::new(),
        pro: Arc::new(ProService::new()),
        storage: ukma_mcp::default_storage_status(),
        llm: serde_json::json!({ "status": "unwired" }),
        packs: Arc::new(ukma_pack::PackStore::in_memory()),
        directory: ukma_mcp::default_directory(),
    };
    let gateway = build(&services).expect("the gateway builds");
    let gateway =
        gateway.with_scope_resolver(Arc::new(StaticScopes::new().grant(PRINCIPAL, ALL_SCOPES)));
    Server::new(gateway).with_webdav(memory, read_only)
}

/// Build a server WITHOUT the WebDAV surface (the feature-off-equivalent).
fn server_without_webdav() -> Server {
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
        trace: Arc::new(TraceabilityService::new()),
        jobs: JobIndex::new(),
        pro: Arc::new(ProService::new()),
        storage: ukma_mcp::default_storage_status(),
        llm: serde_json::json!({ "status": "unwired" }),
        packs: Arc::new(ukma_pack::PackStore::in_memory()),
        directory: ukma_mcp::default_directory(),
    };
    let gateway = build(&services).expect("the gateway builds");
    let gateway =
        gateway.with_scope_resolver(Arc::new(StaticScopes::new().grant(PRINCIPAL, ALL_SCOPES)));
    Server::new(gateway)
}

/// A request with the tenant/project headers (no bearer, so the surface reads
/// them).
fn req(method: &str, path: &str, body: &str) -> HttpRequest {
    HttpRequest::new(method, path, body)
        .with_header("x-ukma-tenant-id", TENANT)
        .with_header("x-ukma-project-id", PROJECT)
}

/// A request for a foreign tenant (the ACL negative / cross-scope).
fn foreign_req(method: &str, path: &str, body: &str) -> HttpRequest {
    HttpRequest::new(method, path, body)
        .with_header("x-ukma-tenant-id", "tenant-other")
        .with_header("x-ukma-project-id", PROJECT)
}

/// header present with `value` (case-insensitive name).
fn has_header(response: &ukma_server::HttpResponse, name: &str, value: &str) -> bool {
    response
        .headers
        .iter()
        .any(|(key, val)| key.to_ascii_lowercase() == name && val == value)
}

/// The `etag` header value (case-insensitive name).
fn etag_header(response: &ukma_server::HttpResponse) -> Option<String> {
    response
        .headers
        .iter()
        .find(|(key, _)| key.to_ascii_lowercase() == "etag")
        .map(|(_, val)| val.to_string())
}

/// Build a server with the WebDAV surface over a given memory service (so a
/// direct op dispatch through `server.gateway()` and the surface see one
/// state).
fn server_with(memory: Arc<MemoryService>, read_only: bool) -> Server {
    let services = ukma_mcp::Services {
        code: Arc::new(CodeIntelligenceService::new(
            Arc::new(UnifiedParser::new()),
            Arc::new(InMemorySources::new()),
        )),
        document: Arc::new(DocumentService::new(
            Arc::new(DocumentParsers::new()),
            Arc::new(InMemoryDocuments::new()),
        )),
        memory: memory.clone(),
        trace: Arc::new(TraceabilityService::new()),
        jobs: JobIndex::new(),
        pro: Arc::new(ProService::new()),
        storage: ukma_mcp::default_storage_status(),
        llm: serde_json::json!({ "status": "unwired" }),
        packs: Arc::new(ukma_pack::PackStore::in_memory()),
        directory: ukma_mcp::default_directory(),
    };
    let gateway = build(&services).expect("the gateway builds");
    let gateway =
        gateway.with_scope_resolver(Arc::new(StaticScopes::new().grant(PRINCIPAL, ALL_SCOPES)));
    Server::new(gateway).with_webdav(memory, read_only)
}

/// The request context the WebDAV surface builds (headers, no bearer) — so a
/// direct dispatch and the surface name the same resource.
fn dav_ctx() -> RequestContext {
    RequestContext {
        request_id: "req-dav".into(),
        trace_id: "trace-dav".into(),
        scope: ScopeRef {
            tenant_id: TENANT.into(),
            project_id: PROJECT.into(),
            repo_id: None,
            workspace_id: None,
            agent_id: None,
            session_id: None,
        },
        principal_id: PRINCIPAL.into(),
        scopes: vec!["namespace:write".to_string(), "memory:read".to_string()],
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: Some("dav:smoke:1".to_string()),
        expected_etag: Some("\"dav\"".to_string()),
        delegation_token: None,
    }
}

// ---------------------------------------------------------------------------
// positive: the six methods
// ---------------------------------------------------------------------------

#[test]
fn put_then_get_then_propfind() {
    let server = server(false);
    // PUT.
    let put = server.handle(req("PUT", "/dav/memory/ent-1", "hello"));
    assert_eq!(put.status, 201, "a PUT writes the resource, got {put:?}");
    // GET.
    let get = server.handle(req("GET", "/dav/memory/ent-1", ""));
    assert_eq!(get.status, 200, "a GET reads the resource, got {get:?}");
    assert_eq!(get.body, "hello", "a GET returns the content");
    // PROPFIND.
    let propfind = server.handle(req("PROPFIND", "/dav/memory/ent-1", ""));
    assert_eq!(
        propfind.status, 200,
        "a PROPFIND reads the metadata, got {propfind:?}"
    );
    assert!(
        propfind.body.contains("\"entity_id\":\"ent-1\""),
        "a PROPFIND returns the metadata: {propfind:?}"
    );
    assert!(
        has_header(&propfind, "dav", "1"),
        "a PROPFIND carries the DAV header"
    );
}

#[test]
fn mkcol_creates_a_collection() {
    let server = server(false);
    // MKCOL.
    let mkcol = server.handle(req("MKCOL", "/dav/document/coll-1", ""));
    assert_eq!(
        mkcol.status, 201,
        "a MKCOL creates a collection, got {mkcol:?}"
    );
    // GET: the collection's content is the reserved marker.
    let get = server.handle(req("GET", "/dav/document/coll-1", ""));
    assert_eq!(
        get.status, 200,
        "a GET of a collection reads the marker, got {get:?}"
    );
    assert_eq!(
        get.body, "collection",
        "a collection's content_ref is the reserved marker"
    );
    // PROPFIND: flagged as a collection.
    let propfind = server.handle(req("PROPFIND", "/dav/document/coll-1", ""));
    assert!(
        propfind.body.contains("\"is_collection\":true"),
        "a PROPFIND flags a collection: {propfind:?}"
    );
}

#[test]
fn move_then_delete() {
    let server = server(false);
    server.handle(req("PUT", "/dav/memory/mv-1", "payload"));
    // MOVE.
    let moved = server.handle(
        req("MOVE", "/dav/memory/mv-1", "").with_header("destination", "/dav/document/mv-2"),
    );
    assert_eq!(
        moved.status, 201,
        "a MOVE moves the resource, got {moved:?}"
    );
    // The target exists (the source is gone).
    let get = server.handle(req("GET", "/dav/document/mv-2", ""));
    assert_eq!(
        get.status, 200,
        "the target exists after a move, got {get:?}"
    );
    assert_eq!(get.body, "payload", "the target carries the content");
    let source_gone = server.handle(req("GET", "/dav/memory/mv-1", ""));
    assert_eq!(
        source_gone.status, 404,
        "the source is gone after a move, got {source_gone:?}"
    );
    // DELETE.
    let delete = server.handle(req("DELETE", "/dav/document/mv-2", ""));
    assert_eq!(
        delete.status, 204,
        "a DELETE removes the resource, got {delete:?}"
    );
    // It is gone.
    let gone = server.handle(req("GET", "/dav/document/mv-2", ""));
    assert_eq!(
        gone.status, 404,
        "the resource is gone after a delete, got {gone:?}"
    );
}

// ---------------------------------------------------------------------------
// the four failure paths (ADR-083)
// ---------------------------------------------------------------------------

#[test]
fn failure_an_etag_conflict_is_a_412() {
    let server = server(false);
    server.handle(req("PUT", "/dav/memory/etag-1", "v1"));
    // A PUT with a stale If-Match: a CAS mismatch (the etag is a derived tag,
    // so a foreign value never matches).
    let stale = req("PUT", "/dav/memory/etag-1", "v2").with_header("if-match", "\"a-stale-etag\"");
    let conflict = server.handle(stale);
    assert_eq!(
        conflict.status, 412,
        "an etag conflict is a 412, got {conflict:?}"
    );
}

#[test]
fn failure_cross_scope_never_reveals_existence() {
    let server = server(false);
    server.handle(req("PUT", "/dav/memory/cs-1", "secret"));
    // A foreign tenant's GET: the resource is not in their namespace → 404
    // (existence is never leaked).
    let get = server.handle(foreign_req("GET", "/dav/memory/cs-1", ""));
    assert_eq!(
        get.status, 404,
        "a foreign tenant's GET is a 404, got {get:?}"
    );
    // A foreign tenant's DELETE: also a 404.
    let delete = server.handle(foreign_req("DELETE", "/dav/memory/cs-1", ""));
    assert_eq!(
        delete.status, 404,
        "a foreign tenant's DELETE is a 404, got {delete:?}"
    );
}

#[test]
fn failure_a_read_only_violation_is_a_403() {
    let server = server(true); // read-only
                               // A GET is admitted (a 404 for no resource, not a 403 refusal).
    let get = server.handle(req("GET", "/dav/memory/ro-1", ""));
    assert_eq!(
        get.status, 404,
        "a GET is admitted in read-only mode (a 404, not a 403), got {get:?}"
    );
    // The four write methods are refused.
    let put = server.handle(req("PUT", "/dav/memory/ro-1", "content"));
    assert_eq!(
        put.status, 403,
        "a PUT in read-only mode is a 403, got {put:?}"
    );
    let delete = server.handle(req("DELETE", "/dav/memory/ro-1", ""));
    assert_eq!(
        delete.status, 403,
        "a DELETE in read-only mode is a 403, got {delete:?}"
    );
    let moved = server.handle(
        req("MOVE", "/dav/memory/ro-1", "").with_header("destination", "/dav/document/ro-2"),
    );
    assert_eq!(
        moved.status, 403,
        "a MOVE in read-only mode is a 403, got {moved:?}"
    );
    let mkcol = server.handle(req("MKCOL", "/dav/document/ro-3", ""));
    assert_eq!(
        mkcol.status, 403,
        "a MKCOL in read-only mode is a 403, got {mkcol:?}"
    );
}

#[test]
fn failure_a_missing_resource_is_a_404() {
    let server = server(false);
    let get = server.handle(req("GET", "/dav/memory/missing-1", ""));
    assert_eq!(
        get.status, 404,
        "a GET of a missing resource is a 404, got {get:?}"
    );
    let propfind = server.handle(req("PROPFIND", "/dav/memory/missing-1", ""));
    assert_eq!(
        propfind.status, 404,
        "a PROPFIND of a missing resource is a 404, got {propfind:?}"
    );
}

// ---------------------------------------------------------------------------
// feature-off is a 404 (the route is absent, not stubbed)
// ---------------------------------------------------------------------------

#[test]
fn feature_off_the_route_is_absent_404_not_501() {
    let server = server_without_webdav();
    for method in ["GET", "PUT", "DELETE", "PROPFIND"] {
        let response = server.handle(req(method, "/dav/memory/absent-1", "x"));
        assert_eq!(
            response.status, 404,
            "a WebDAV path with the surface absent is a 404, got {response:?}"
        );
        assert_ne!(
            response.status, 501,
            "an absent surface is a 404, never a 501, got {response:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// ADR-109 (Phase 12, S12-S10): FS completion — MKCOL over `namespace.mkdir`,
// PROPFIND exposing attributes
// ---------------------------------------------------------------------------

#[test]
fn mkcol_recreate_is_an_idempotent_no_op() {
    let server = server(false);
    let first = server.handle(req("MKCOL", "/dav/document/coll-3", ""));
    assert_eq!(
        first.status, 201,
        "a MKCOL creates a collection, got {first:?}"
    );
    // A re-MKCOL: the node is a collection → an idempotent no-op (a 201,
    // the same etag).
    let again = server.handle(req("MKCOL", "/dav/document/coll-3", ""));
    assert_eq!(
        again.status, 201,
        "a re-MKCOL is an idempotent no-op (a 201), got {again:?}"
    );
    assert_eq!(
        etag_header(&first),
        etag_header(&again),
        "the no-op returns the same etag, got {first:?} then {again:?}"
    );
}

#[test]
fn mkcol_on_a_non_collection_is_a_named_409() {
    let server = server(false);
    server.handle(req("PUT", "/dav/memory/file-3", "payload"));
    // A MKCOL on a file resource: a named state conflict (a 409).
    let conflict = server.handle(req("MKCOL", "/dav/memory/file-3", ""));
    assert_eq!(
        conflict.status, 409,
        "a MKCOL on a non-collection is a named 409, got {conflict:?}"
    );
    assert!(
        conflict.body.contains("LINK_STATE_CONFLICT"),
        "the 409 names the state conflict: {conflict:?}"
    );
}

#[test]
fn propfind_exposes_attributes_set_through_the_envelope() {
    let memory = Arc::new(MemoryService::new());
    let server = server_with(memory, false);
    // Write the resource (PUT).
    let put = server.handle(req("PUT", "/dav/memory/attr-1", "payload"));
    assert_eq!(put.status, 201, "a PUT writes the resource, got {put:?}");
    // Set attributes through the envelope directly (the surface has no
    // attributes method — the honest boundary is the envelope's own).
    let response = server.gateway().dispatch(RequestEnvelope {
        api_version: "1".into(),
        operation: "namespace.set_attrs".into(),
        context: dav_ctx(),
        input: json!({
            "resource": {
                "path": "ukma://tenant-dav/project-dav/memory/attr-1",
                "domain": "memory",
                "entity_id": "attr-1",
            },
            "attrs": { "team": "search" },
        }),
    });
    assert_eq!(
        serde_json::to_value(&response).expect("the envelope serialises")["status"],
        "ok",
        "a set_attrs dispatch through the envelope succeeds, got {response:?}"
    );
    // PROPFIND: the attributes are exposed in the metadata.
    let propfind = server.handle(req("PROPFIND", "/dav/memory/attr-1", ""));
    assert_eq!(
        propfind.status, 200,
        "a PROPFIND reads the metadata, got {propfind:?}"
    );
    assert!(
        propfind.body.contains("\"team\":\"search\""),
        "a PROPFIND exposes the attributes, got {propfind:?}"
    );
}
