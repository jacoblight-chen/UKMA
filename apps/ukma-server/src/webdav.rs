//! WebDAV surface (Phase 10, ADR-083): a feature-gated HTTP surface that maps
//! the six WebDAV methods onto the `ukma://` namespace operations (ADR-080).
//!
//! INV-13 (envelope client): WebDAV is a client of the envelope, not a second
//! protocol. The write methods (PUT / DELETE / MOVE / MKCOL) dispatch the
//! registered namespace ops through the gateway (one write path, one set of
//! invariants — ADR-080); the read methods (GET / PROPFIND) read the pointer
//! store through the read projection. A resource the principal cannot see is a
//! 404 (the map is keyed by tenant, so a foreign tenant's read is `None` —
//! existence is never leaked).
//!
//! Only these six methods are implemented (the honest boundary). DAV extensions
//! (versioning, advanced locking, ACL extensions) are *not* claimed.
//! Feature-off is a 404: when the surface is not configured (or the feature is
//! off), the route does not exist (a 404), not a 501.

use std::sync::Arc;

use serde_json::{json, Value};
use ukma_contracts::{Consistency, RequestContext, RequestEnvelope, ResponseStatus, ScopeRef};
use ukma_mcp::Gateway;

use crate::{HttpRequest, HttpResponse};

/// The WebDAV route prefix.
pub const DAV_PREFIX: &str = "/dav";

/// The reserved `content_ref` marker for a collection (MKCOL).
const COLLECTION_MARKER: &str = "collection";

/// A counter for the derived idempotency keys (so unrelated calls never collide).
static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// One WebDAV surface: an envelope client over the namespace ops (ADR-080).
pub struct WebDav {
    memory: Arc<memory_domain::MemoryService>,
    read_only: bool,
}

impl WebDav {
    /// Serve the namespace ops over WebDAV. `read_only` admits only GET /
    /// PROPFIND.
    pub fn new(memory: Arc<memory_domain::MemoryService>, read_only: bool) -> Self {
        Self { memory, read_only }
    }

    /// Whether the surface is read-only.
    pub fn read_only(&self) -> bool {
        self.read_only
    }

    /// Handle a request whose path is a WebDAV path.
    pub fn handle(
        &self,
        gateway: &Gateway,
        request: &HttpRequest,
        path_only: &str,
        identity: Option<&ukma_security::Principal>,
    ) -> HttpResponse {
        let method = request.method.to_ascii_uppercase();
        // The resource tail after the prefix: `<domain>/<entity>`.
        let tail = path_only
            .strip_prefix(DAV_PREFIX)
            .unwrap_or(path_only)
            .trim_start_matches('/');
        let segments: Vec<&str> = tail.split('/').filter(|p| !p.is_empty()).collect();
        if segments.len() < 2 {
            return HttpResponse::error(
                404,
                "NOT_FOUND",
                "a WebDAV path needs a domain and an entity",
            );
        }
        let domain = segments[0];
        let entity = segments[1..].join("/");
        let Some(context) = self.build_context(request, identity) else {
            return HttpResponse::error(
                401,
                "UNAUTHENTICATED",
                "WebDAV needs a Bearer key or the x-ukma-tenant-id / x-ukma-project-id headers",
            );
        };
        let path = format!(
            "ukma://{}/{}/{}/{}",
            context.scope.tenant_id, context.scope.project_id, domain, entity
        );

        // The four write methods are refused in read-only mode (a named failure
        // path — ADR-083).
        if matches!(method.as_str(), "PUT" | "DELETE" | "MOVE" | "MKCOL") && self.read_only {
            return HttpResponse::error(
                403,
                "FORBIDDEN",
                "this WebDAV surface is read-only; only GET and PROPFIND are admitted",
            );
        }

        match method.as_str() {
            "GET" => self.get(&context, &path),
            "PROPFIND" => self.propfind(&context, &path),
            "PUT" => self.put(gateway, request, &context, &path, domain, &entity),
            "DELETE" => self.remove(gateway, request, &context, &path, domain, &entity),
            "MOVE" => self.move_(gateway, request, &context, &path, domain, &entity),
            "MKCOL" => self.mkcol(gateway, request, &context, &path, domain, &entity),
            _ => HttpResponse::error(
                405,
                "INVALID_SCHEMA",
                "only PROPFIND, GET, PUT, DELETE, MOVE and MKCOL are implemented",
            ),
        }
    }

    /// Build the request context from the resolved identity or the headers.
    fn build_context(
        &self,
        request: &HttpRequest,
        identity: Option<&ukma_security::Principal>,
    ) -> Option<RequestContext> {
        let tenant_id = identity
            .map(|principal| principal.tenant_id.clone())
            .or_else(|| header(request, "x-ukma-tenant-id").map(str::to_string))?;
        let project_id = identity
            .map(|principal| principal.project_id.clone())
            .or_else(|| header(request, "x-ukma-project-id").map(str::to_string))?;
        let principal_id = identity
            .map(|principal| principal.principal_id.clone())
            .unwrap_or_else(|| "webdav".to_string());
        let scopes = identity
            .map(|principal| {
                if principal.scopes.iter().any(|scope| scope == "*") {
                    vec!["namespace:write".to_string(), "memory:read".to_string()]
                } else {
                    principal.scopes.clone()
                }
            })
            .unwrap_or_else(|| vec!["namespace:write".to_string(), "memory:read".to_string()]);
        Some(RequestContext {
            request_id: "req-dav".into(),
            trace_id: "trace-dav".into(),
            scope: ScopeRef {
                tenant_id,
                project_id,
                repo_id: None,
                workspace_id: None,
                agent_id: None,
                session_id: None,
            },
            principal_id,
            scopes,
            deadline_at: None,
            consistency: Consistency::ReadYourWrites,
            required_generation: None,
            snapshot_id: None,
            idempotency_key: None,
            // The gateway requires the context's `expected_etag` to be present on
            // the namespace ops; the per-resource CAS reads the request payload's
            // field (a distinct one), so a placeholder here is honest.
            expected_etag: Some("\"dav\"".to_string()),
            delegation_token: None,
        })
    }

    /// A GET: the resource's content (the `content_ref`), with its etag.
    fn get(&self, context: &RequestContext, path: &str) -> HttpResponse {
        let Some(entry) = self.memory.namespace_lookup(context, path) else {
            return HttpResponse::error(404, "NOT_FOUND", "no namespace resource is at this path");
        };
        let mut response = HttpResponse::json(200, entry.content_ref.clone());
        response = response.with_header("etag", &format!("\"{}\"", entry.etag));
        if entry.content_ref == COLLECTION_MARKER {
            response = response.with_header("dav", "1");
        }
        response
    }

    /// A PROPFIND: the resource's metadata, with the `DAV: 1` header.
    fn propfind(&self, context: &RequestContext, path: &str) -> HttpResponse {
        let Some(entry) = self.memory.namespace_lookup(context, path) else {
            return HttpResponse::error(404, "NOT_FOUND", "no namespace resource is at this path");
        };
        let body = json!({
            "uri": entry.path,
            "domain": entry.domain,
            "entity_id": entry.entity_id,
            "revision": entry.revision,
            "etag": entry.etag,
            "is_collection": entry.content_ref == COLLECTION_MARKER,
            "attrs": entry.attrs,
            "content_length": entry.content_ref.len(),
        });
        let mut response = HttpResponse::json(200, body.to_string());
        response = response.with_header("dav", "1");
        response = response.with_header("etag", &format!("\"{}\"", entry.etag));
        response
    }

    /// A PUT: writes the resource (the body is the `content_ref`).
    fn put(
        &self,
        gateway: &Gateway,
        request: &HttpRequest,
        context: &RequestContext,
        path: &str,
        domain: &str,
        entity: &str,
    ) -> HttpResponse {
        if request.body.trim().is_empty() {
            return HttpResponse::error(400, "INVALID_SCHEMA", "a PUT body must not be empty");
        }
        let input = json!({
            "resource": { "path": path, "domain": domain, "entity_id": entity },
            "content_ref": request.body.clone(),
            "expected_etag": conditional_etag(request),
        });
        self.dispatch_write(gateway, "namespace.write", context, input, 201)
    }

    /// A DELETE: removes the resource.
    fn remove(
        &self,
        gateway: &Gateway,
        request: &HttpRequest,
        context: &RequestContext,
        path: &str,
        domain: &str,
        entity: &str,
    ) -> HttpResponse {
        let input = json!({
            "resource": { "path": path, "domain": domain, "entity_id": entity },
            "expected_etag": conditional_etag(request),
        });
        self.dispatch_write(gateway, "namespace.remove", context, input, 204)
    }

    /// A MOVE: moves the resource to the `Destination` target.
    fn move_(
        &self,
        gateway: &Gateway,
        request: &HttpRequest,
        context: &RequestContext,
        path: &str,
        domain: &str,
        entity: &str,
    ) -> HttpResponse {
        let Some(destination) = header(request, "destination") else {
            return HttpResponse::error(400, "INVALID_SCHEMA", "a MOVE needs a Destination header");
        };
        let destination = destination
            .trim_start_matches(DAV_PREFIX)
            .trim_start_matches('/');
        let destination_segments: Vec<&str> =
            destination.split('/').filter(|p| !p.is_empty()).collect();
        if destination_segments.len() < 2 {
            return HttpResponse::error(
                400,
                "INVALID_SCHEMA",
                "the MOVE Destination needs a domain and an entity",
            );
        }
        let target_domain = destination_segments[0];
        let target_entity = destination_segments[1..].join("/");
        let target_path = format!(
            "ukma://{}/{}/{}/{}",
            context.scope.tenant_id, context.scope.project_id, target_domain, target_entity
        );
        let input = json!({
            "source": { "path": path, "domain": domain, "entity_id": entity },
            "target": { "path": target_path, "domain": target_domain, "entity_id": target_entity },
            "expected_etag": conditional_etag(request),
        });
        self.dispatch_write(gateway, "namespace.move", context, input, 201)
    }

    /// A MKCOL: creates an explicit directory node (`namespace.mkdir`,
    /// ADR-109 — the reserved `content_ref` marker is the service's own;
    /// a re-MKCOL is an idempotent no-op, an MKCOL on a non-collection
    /// is a named 409).
    fn mkcol(
        &self,
        gateway: &Gateway,
        request: &HttpRequest,
        context: &RequestContext,
        path: &str,
        domain: &str,
        entity: &str,
    ) -> HttpResponse {
        let input = json!({
            "resource": { "path": path, "domain": domain, "entity_id": entity },
            "expected_etag": conditional_etag(request),
        });
        self.dispatch_write(gateway, "namespace.mkdir", context, input, 201)
    }

    /// Dispatch a write op through the gateway and map the outcome to a WebDAV
    /// status. The four failure paths are named (ADR-083): an etag conflict is
    /// a 412, a cross-scope or missing resource is a 404 (existence never
    /// leaks), an authorization refusal is a 403.
    fn dispatch_write(
        &self,
        gateway: &Gateway,
        operation: &str,
        context: &RequestContext,
        input: Value,
        success_status: u16,
    ) -> HttpResponse {
        let mut context = context.clone();
        if context.idempotency_key.is_none() {
            let sequence = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            context.idempotency_key = Some(format!("dav:{operation}:{sequence}"));
        }
        let response = gateway.dispatch(RequestEnvelope {
            api_version: "1".into(),
            operation: operation.into(),
            context,
            input,
        });
        match response.status {
            ResponseStatus::Ok | ResponseStatus::Partial => {
                let etag = response
                    .data
                    .as_ref()
                    .and_then(|data| data.get("etag"))
                    .and_then(Value::as_str)
                    .map(str::to_string);
                let mut http = HttpResponse::json(success_status, String::new());
                if let Some(etag) = etag {
                    http = http.with_header("etag", &format!("\"{etag}\""));
                }
                http
            }
            ResponseStatus::Error => {
                let (code, message) = response
                    .error
                    .as_ref()
                    .map(|error| (error.code.as_str(), error.safe_message.as_str()))
                    .unwrap_or(("INTERNAL", "error"));
                let status: u16 = match code {
                    "ETAG_MISMATCH" => 412,
                    "NOT_FOUND" | "ALREADY_DELETED" => 404,
                    "FORBIDDEN" | "CROSS_SCOPE_DENIED" => 403,
                    "NAMESPACE_PATH_RO" => 403,
                    "IDEMPOTENCY_CONFLICT" | "LINK_STATE_CONFLICT" => 409,
                    _ => 500,
                };
                // A cross-scope or missing resource reports the domain's own
                // code (existence never leaks); an authorization refusal groups
                // to FORBIDDEN.
                let report_code: &str = match code {
                    "FORBIDDEN" | "CROSS_SCOPE_DENIED" => "FORBIDDEN",
                    _ => code,
                };
                HttpResponse::error(status, report_code, message)
            }
        }
    }
}

/// Read a header (names are lower-cased by the transport).
fn header<'a>(request: &'a HttpRequest, name: &str) -> Option<&'a str> {
    request.headers.get(name).map(String::as_str)
}

/// Map the `If-Match` header to the CAS precondition (the request payload's
/// `expected_etag`).
fn conditional_etag(request: &HttpRequest) -> Option<String> {
    header(request, "if-match").map(str::to_string)
}
