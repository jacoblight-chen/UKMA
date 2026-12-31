//! UKMA server: the HTTP surface over the gateway (§31.2, P8-WP4).
//!
//! The server owns no semantics of its own: it resolves a path to a route with
//! [`ukma_mcp::rest::resolve`], dispatches through the gateway and renders the
//! response envelope. Tenant scope, authorization, idempotency and error codes all
//! come from the registry, so this file cannot drift from the contract.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::Value;
use ukma_composition::llm::LlmRuntime;
use ukma_contracts::generated::OPERATIONS;
use ukma_contracts::{Consistency, RequestContext, RequestEnvelope, ResponseStatus, ScopeRef};
use ukma_mcp::rest::{self, Route};
use ukma_mcp::{manifest_json, Gateway};

pub mod pool;
pub mod ratelimit;
pub mod sse;
pub mod stream;
pub mod studio;
pub mod turn;

#[cfg(feature = "tls")]
pub mod tls;

#[cfg(feature = "webdav")]
pub mod webdav;

// The C-b federation bridge surface (D6): the server as a federation peer.
// Compiled only with the feature (D6 C-b, never the default path); without it
// the `/federation/bridge` route does not exist.
#[cfg(feature = "federation-bridge")]
pub mod federation;

use pool::PoolConfig;
use ratelimit::RateLimiter;

/// Seconds since the Unix epoch, or 0 before it.
///
/// A clock that cannot be read is not a reason to refuse traffic; the limiter
/// simply sees no elapsed time and refills nothing.
pub fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or(0)
}

/// Largest body the server accepts, matching the gateway limit.
pub const MAX_BODY_BYTES: usize = ukma_mcp::gateway::MAX_INPUT_BYTES;

/// Envelope version the server speaks.
pub const API_VERSION: &str = "1.2.3";

/// Header carrying the tenant for context-free routes (job status).
pub const TENANT_HEADER: &str = "x-ukma-tenant-id";
/// Header carrying the project.
pub const PROJECT_HEADER: &str = "x-ukma-project-id";
/// Header carrying the authenticated principal.
pub const PRINCIPAL_HEADER: &str = "x-ukma-principal-id";
/// Header carrying the scopes the client expects, comma separated.
pub const SCOPES_HEADER: &str = "x-ukma-scopes";
/// Header carrying the trace id.
pub const TRACE_HEADER: &str = "x-ukma-trace-id";
/// Header carrying a presented API key (M9-S17-T7).
pub const AUTHORIZATION_HEADER: &str = "authorization";
/// Header a reconnecting SSE client presents with the last event id it saw.
pub const LAST_EVENT_ID_HEADER: &str = "last-event-id";

/// The scopes a request asked for via headers.
fn header_scopes(request: &HttpRequest) -> Vec<String> {
    request
        .header(SCOPES_HEADER)
        .map(|value| {
            value
                .split(',')
                .map(str::trim)
                .filter(|scope| !scope.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// Override an envelope's context with the admission-resolved principal.
pub(crate) fn apply_principal(context: &mut RequestContext, principal: &ukma_security::Principal) {
    context.scope.tenant_id = principal.tenant_id.clone();
    context.scope.project_id = principal.project_id.clone();
    context.principal_id = principal.principal_id.clone();
    // A root key holds `*`; it must still name the scopes it wants, because it
    // is not a data-plane credential (ADR-068).
    if !principal.scopes.iter().any(|scope| scope == "*") {
        context.scopes = principal.scopes.clone();
    }
}

/// Grants exactly the scopes of the principal admitted on this request.
///
/// The HTTP surface is a network boundary, so the gateway's deny-by-default is
/// kept: the scopes an envelope names are **expectations**, and the only grant
/// is the API key's own scope set (M9-S17-T7). An anonymous request carries no
/// principal and therefore holds no scopes.
struct PrincipalScopes {
    principal_id: String,
    scopes: Vec<String>,
    /// Whether the role is unconstrained (root). Same rule as
    /// `ukma_security::Principal::holds`: root holds every scope.
    root: bool,
}

impl ukma_mcp::gateway::ScopeResolver for PrincipalScopes {
    fn granted_scopes(&self, principal_id: &str, requested: &[String]) -> Vec<String> {
        if principal_id != self.principal_id {
            return Vec::new();
        }
        if self.root || self.scopes.iter().any(|scope| scope == "*") {
            // A root key holds `*` but must still name the scopes it wants
            // (ADR-068): the scopes the request names are the grant.
            return requested.to_vec();
        }
        self.scopes.clone()
    }
}

/// Deny-by-default resolver for an anonymous request.
struct NoScopes;

impl ukma_mcp::gateway::ScopeResolver for NoScopes {
    fn granted_scopes(&self, _principal_id: &str, _requested: &[String]) -> Vec<String> {
        Vec::new()
    }
}

/// A 401 for an admission failure.
fn unauthorized(message: &str) -> HttpResponse {
    HttpResponse::json(
        401,
        serde_json::json!({
            "error": { "code": "FORBIDDEN", "safe_message": message }
        })
        .to_string(),
    )
}

/// A 429 with the retry delay a client needs.
fn rate_limited_response() -> HttpResponse {
    HttpResponse::json(
        429,
        serde_json::json!({
            "error": {
                "code": "RATE_LIMITED",
                "safe_message": "request budget exhausted for this principal"
            }
        })
        .to_string(),
    )
    .with_header("retry-after", &ratelimit::RETRY_AFTER_SECONDS.to_string())
    .with_header("x-ratelimit-remaining", "0")
}

/// One request as the HTTP layer hands it over.
#[derive(Debug, Clone, Default)]
pub struct HttpRequest {
    /// Method, case insensitive.
    pub method: String,
    /// Path, optionally with a query string.
    pub path: String,
    /// Headers, names lower-cased.
    pub headers: BTreeMap<String, String>,
    /// Raw body.
    pub body: String,
    /// Connection that carried this request (M9-S17-T10). Empty when the
    /// transport does not supply an identifier.
    pub connection_id: String,
}

impl HttpRequest {
    /// Build a request.
    pub fn new(method: &str, path: &str, body: &str) -> Self {
        Self {
            method: method.into(),
            path: path.into(),
            headers: BTreeMap::new(),
            body: body.into(),
            connection_id: String::new(),
        }
    }

    /// Add a header (name is lower-cased).
    pub fn with_header(mut self, name: &str, value: &str) -> Self {
        self.headers
            .insert(name.to_ascii_lowercase(), value.to_string());
        self
    }

    fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(String::as_str)
    }
}

/// One response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    /// HTTP status.
    pub status: u16,
    /// Content type.
    pub content_type: &'static str,
    /// Body.
    pub body: String,
    /// Extra response headers, in the order they should be written.
    pub headers: Vec<(String, String)>,
}

impl HttpResponse {
    fn json(status: u16, body: String) -> Self {
        Self {
            status,
            content_type: "application/json",
            body,
            headers: Vec::new(),
        }
    }

    /// Prometheus text exposition (`text/plain; version=0.0.4`, ADR-072).
    fn prometheus(body: String) -> Self {
        Self {
            status: 200,
            content_type: "text/plain; version=0.0.4; charset=utf-8",
            body,
            headers: Vec::new(),
        }
    }

    /// NDJSON stream (M9-S17).
    fn ndjson(body: String) -> Self {
        Self {
            status: 200,
            content_type: NDJSON_CONTENT_TYPE,
            body,
            headers: Vec::new(),
        }
    }

    /// SSE chat-completion stream. A single body carries the whole exchange:
    /// the transport is one request/response, so the "stream" is the sequence
    /// of `data:` frames rendered into the body, terminated by `[DONE]`.
    fn sse(body: String) -> Self {
        Self {
            status: 200,
            content_type: SSE_CONTENT_TYPE,
            body,
            headers: vec![
                ("Cache-Control".to_string(), "no-cache".to_string()),
                ("Connection".to_string(), "keep-alive".to_string()),
            ],
        }
    }

    fn with_header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_string(), value.to_string()));
        self
    }

    fn error(status: u16, code: &str, message: &str) -> Self {
        Self::json(
            status,
            serde_json::json!({ "error": { "code": code, "safe_message": message } }).to_string(),
        )
    }
}

/// HTTP status for a registry error code.
///
/// The spec closes the error-code set but does not fix an HTTP status per code, so
/// this mapping is a server choice: it only groups codes into the RFC 9110 classes
/// that match their meaning.
pub fn status_for(code: &str) -> u16 {
    match code {
        "INVALID_SCHEMA"
        | "INVALID_ARGUMENT"
        | "UNSUPPORTED_MEDIA_TYPE"
        | "EVIDENCE_REQUIRED"
        | "MODEL_PROFILE_MISMATCH"
        | "CONSISTENCY_UNSUPPORTED" => 400,
        "UNAUTHENTICATED" | "DELEGATION_EXPIRED" => 401,
        "FORBIDDEN" | "CROSS_SCOPE_DENIED" | "POLICY_DENIED" => 403,
        "NOT_FOUND" | "JOB_NOT_FOUND" | "ALREADY_DELETED" => 404,
        "ETAG_MISMATCH"
        | "SOURCE_REVISION_MISMATCH"
        | "IDEMPOTENCY_CONFLICT"
        | "LINK_STATE_CONFLICT"
        | "CONFLICTING_EVIDENCE"
        | "DELETION_BLOCKED"
        | "JOB_NOT_CANCELLABLE" => 409,
        "CURSOR_EXPIRED" => 410,
        "SOURCE_TOO_LARGE" => 413,
        "INSUFFICIENT_CONTEXT_BUDGET" | "CONTEXT_BUDGET_EXCEEDED" | "RESOURCE_LIMIT" => 422,
        "CAPABILITY_UNAVAILABLE"
        | "INDEX_NOT_READY"
        | "INDEX_STALE"
        | "MODEL_UNAVAILABLE"
        | "STORAGE_UNAVAILABLE"
        | "SOURCE_UNAVAILABLE" => 503,
        "TIMEOUT" => 504,
        _ => 500,
    }
}

/// Content type of an NDJSON stream (M9-S17).
pub const NDJSON_CONTENT_TYPE: &str = "application/x-ndjson";
/// Content type of an SSE chat-completion stream.
pub const SSE_CONTENT_TYPE: &str = "text/event-stream";

/// Render an SSE `error` frame: an `error` event carrying a JSON payload.
fn sse_error(code: &str, message: &str) -> String {
    let mut out = String::new();
    out.push_str("event: error\n");
    out.push_str("data: ");
    out.push_str(&serde_json::json!({ "code": code, "message": message }).to_string());
    out.push('\n');
    out.push('\n');
    out
}

/// Percent-decode a query value (`+` becomes a space).
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16);
            let lo = (bytes[i + 2] as char).to_digit(16);
            if let (Some(h), Some(l)) = (hi, lo) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        if b == b'+' {
            out.push(b' ');
        } else {
            out.push(b);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The gateway plus its HTTP projection.
pub struct Server {
    /// Shared with the process's other surfaces (e.g. the embedded stdio
    /// MCP loop in `ukma --mcp` single-surface mode). One gateway, many
    /// transports: every operation the HTTP surface dispatches is the same
    /// registry-backed operation an stdio tool call dispatches, so state
    /// written through one surface is visible through the other.
    gateway: std::sync::Arc<Gateway>,
    /// Per-principal request budget. `None` means unlimited (tests, and a
    /// deployment behind a proxy that already limits).
    limiter: Option<RateLimiter>,
    /// Connection bounds, reported by `handle` so a caller can see them.
    pool: PoolConfig,
    /// The WebDAV surface (Phase 10, ADR-083). `None` when the deployment does
    /// not configure it: the `/dav` route is then absent (a 404), never a 501.
    #[cfg(feature = "webdav")]
    webdav: Option<Arc<webdav::WebDav>>,
    /// The C-b federation bridge surface (D6). `None` when the deployment does
    /// not configure it: the `/federation/bridge` route is then absent (a 404),
    /// never a 501 (the same posture as WebDAV).
    #[cfg(feature = "federation-bridge")]
    federation_bridge: Option<federation::FederationBridgeConfig>,
    /// W-5.7: the SSE relay behind the chat stream (monotonic event ids and
    /// `Last-Event-ID` resumption) and the per-principal resume index.
    sse: Arc<sse::SseRelay>,
    sse_index: Arc<sse::SseResumeIndex>,
    /// Development profile: grant the scopes an anonymous request's envelope
    /// names (see [`Server::trust_envelope_scopes`]). Off by default.
    trust_envelope_scopes: bool,
}

impl Server {
    /// Serve a gateway (taking ownership; wraps it in an `Arc` so the
    /// server can be shared with other surfaces).
    pub fn new(gateway: Gateway) -> Self {
        Self::from_arc(std::sync::Arc::new(gateway))
    }

    /// Serve a gateway already shared with other surfaces (e.g. the stdio
    /// MCP loop in `ukma --mcp` single-surface mode). The server borrows
    /// the same `Arc`, so state written through the gateway is shared
    /// between the HTTP surface and whichever surface owns the other end.
    pub fn from_arc(gateway: std::sync::Arc<Gateway>) -> Self {
        Self {
            gateway,
            limiter: None,
            pool: PoolConfig::default(),
            #[cfg(feature = "webdav")]
            webdav: None,
            #[cfg(feature = "federation-bridge")]
            federation_bridge: None,
            sse: Arc::new(sse::SseRelay::new()),
            sse_index: Arc::new(sse::SseResumeIndex::new()),
            trust_envelope_scopes: false,
        }
    }

    /// Apply a per-principal request budget (M9-S17).
    pub fn with_rate_limiter(mut self, limiter: RateLimiter) -> Self {
        self.limiter = Some(limiter);
        self
    }

    /// Apply connection bounds (M9-S17).
    pub fn with_pool_config(mut self, pool: PoolConfig) -> Self {
        self.pool = pool.sanitised();
        self
    }

    /// Configure the WebDAV surface (Phase 10, ADR-083). The surface is an
    /// envelope client: the write methods dispatch the namespace ops through
    /// the gateway (one write path), the read methods go through the read
    /// projection.
    #[cfg(feature = "webdav")]
    pub fn with_webdav(
        mut self,
        memory: Arc<memory_domain::MemoryService>,
        read_only: bool,
    ) -> Self {
        self.webdav = Some(Arc::new(webdav::WebDav::new(memory, read_only)));
        self
    }

    /// Configure the C-b federation bridge surface (D6). The surface makes the
    /// server a federation peer: `POST /federation/bridge` accepts a wire
    /// envelope and dispatches the named operation through the same gateway
    /// authorization chain as every other route. The config's `peer_url` /
    /// `timeout_ms` describe the deployment's outbound direction (one config
    /// for both directions); the inbound route needs no more.
    #[cfg(feature = "federation-bridge")]
    pub fn with_federation_bridge(mut self, config: federation::FederationBridgeConfig) -> Self {
        self.federation_bridge = Some(config);
        self
    }

    /// Connection bounds in effect.
    pub fn pool_config(&self) -> PoolConfig {
        self.pool
    }

    /// Serve the in-memory development gateway.
    ///
    /// The memory service is bound **explicitly** to a fresh in-memory
    /// instance: the factory default profile is now `sqlite`, so the plain
    /// `default_gateway()` wiring would resolve the process-wide *durable*
    /// shared runtime (one store per process, persisted across runs) — which
    /// would break the isolation this constructor promises. The deployed
    /// server does not use this path: `main.rs` binds the durable service
    /// from the profile explicitly.
    ///
    /// This is the development profile, so it also trusts the scopes an
    /// anonymous request's envelope names ([`Server::trust_envelope_scopes`]):
    /// an in-memory server has no identity directory, so there is no key to
    /// authenticate with. A deployed server authenticates.
    pub fn in_memory() -> Self {
        let services = ukma_mcp::Services::in_memory()
            .with_memory(std::sync::Arc::new(memory_domain::MemoryService::new()));
        Self::new(ukma_mcp::build(&services).expect("the default handler set registers cleanly"))
            .trust_envelope_scopes()
    }

    /// The gateway behind the server.
    pub fn gateway(&self) -> &Gateway {
        self.gateway.as_ref()
    }

    /// The gateway bound to this request's identity.
    ///
    /// Authorization is deny-by-default: the admitted API key's scopes are the
    /// only grant, and a request without an identity holds none. `Gateway` is
    /// cheap to clone (all state is `Arc`-shared), so binding a resolver per
    /// request costs one allocation and never leaks between requests.
    fn gateway_for(&self, identity: Option<&ukma_security::Principal>) -> Gateway {
        // The development profile (opt-in, see `trust_envelope_scopes`): with
        // no identity directory there is nothing to authenticate against, so
        // the envelope's scopes are the grant.
        if identity.is_none() && self.trust_envelope_scopes {
            return ukma_mcp::gateway::local_trusted(Gateway::clone(&self.gateway));
        }
        let resolver: Arc<dyn ukma_mcp::gateway::ScopeResolver> = match identity {
            Some(principal) => Arc::new(PrincipalScopes {
                principal_id: principal.principal_id.clone(),
                scopes: principal.scopes.clone(),
                root: principal.role == ukma_security::Role::Root,
            }),
            None => Arc::new(NoScopes),
        };
        Gateway::clone(&self.gateway).with_scope_resolver(resolver)
    }

    /// Development profile: grant the scopes each request's envelope names.
    ///
    /// This is the loopback development server — the same profile the CLI and
    /// the MCP stdio loop use. A request that presents no API key is granted
    /// the scopes it asks for, so it must never be bound to a public
    /// interface: a deployment authenticates (`authorization: Bearer <key>`)
    /// and leaves this off, which is the default.
    pub fn trust_envelope_scopes(mut self) -> Self {
        self.trust_envelope_scopes = true;
        self
    }

    /// Dispatch one HTTP request.
    pub fn handle(&self, request: HttpRequest) -> HttpResponse {
        self.handle_at(request, now_secs())
    }

    /// Dispatch one HTTP request at a stated instant (so a rate limit is testable).
    pub fn handle_at(&self, request: HttpRequest, now: i64) -> HttpResponse {
        if request.body.len() > MAX_BODY_BYTES {
            return HttpResponse::error(413, "SOURCE_TOO_LARGE", "request body is too large");
        }
        // M9-S17-T7: an API key, when presented, is resolved at admission. A
        // key that does not resolve is a 401 and never reaches the gateway.
        let identity = match self.resolve_identity(&request) {
            Ok(identity) => identity,
            Err(response) => return response,
        };
        // The budget is checked before anything else: a caller over its limit must
        // not be able to make the server parse a body, resolve a route or reach the
        // gateway. M9-S17-T10: a connection budget is checked alongside the
        // principal's, so one socket cannot spend every principal's budget.
        if let Some(limiter) = &self.limiter {
            let principal = identity
                .as_ref()
                .map(|principal| principal.principal_id.as_str())
                .or_else(|| request.header(PRINCIPAL_HEADER))
                .unwrap_or("anonymous");
            let decision = limiter.check(principal, now);
            if !decision.allowed {
                return rate_limited_response();
            }
            if !request.connection_id.is_empty() {
                let connection = format!("connection:{}", request.connection_id);
                if !limiter.check(&connection, now).allowed {
                    return rate_limited_response();
                }
            }
        }
        // The studio is served before the API router: it is a static allow-list,
        // not an operation, so an unknown asset must be a 404 rather than a
        // path that reaches the dispatcher (M9-S12).
        let path_only = request.path.split('?').next().unwrap_or(&request.path);
        if path_only == studio::STUDIO_PREFIX
            || path_only.starts_with(&format!("{}/", studio::STUDIO_PREFIX))
        {
            if !request.method.eq_ignore_ascii_case("GET") {
                return HttpResponse::json(
                    405,
                    serde_json::json!({
                        "error": {
                            "code": "INVALID_SCHEMA",
                            "safe_message": "the studio is read over GET",
                            "allowed": "GET"
                        }
                    })
                    .to_string(),
                );
            }
            // The documented URL is the bare prefix `/studio`, but the page's
            // relative asset URLs (`styles.css`, `./src/…`) only resolve under
            // `/studio/`. Redirect the bare prefix to the trailing-slash form
            // (preserving the query, so `?scopes=…` and deep links survive) so
            // both spellings serve a working page.
            if path_only == studio::STUDIO_PREFIX {
                let query = request.path.split_once('?').map(|(_, q)| q).unwrap_or("");
                let location = if query.is_empty() {
                    format!("{}/", studio::STUDIO_PREFIX)
                } else {
                    format!("{}/?{}", studio::STUDIO_PREFIX, query)
                };
                return HttpResponse {
                    status: 302,
                    content_type: "text/html; charset=utf-8",
                    body: String::new(),
                    headers: vec![("Location".to_string(), location)],
                };
            }
            // M9-S12-T10: the studio cannot present an API key, so the server
            // serves the identity it already resolved at admission.
            if path_only == "/studio/config.json" {
                let context = self
                    .request_context(&request, "studio", identity.as_ref())
                    // The studio page opens as a bare browser GET — no custom
                    // headers, no API key — so a 401 on every page load. Fall
                    // back to the deep-link query parameters so the page can
                    // echo the identity it was told. Operation routes keep
                    // their header / API-key requirements.
                    .or_else(|| self.studio_query_context(&request));
                return match context {
                    Some(context) => HttpResponse::json(
                        200,
                        serde_json::json!({
                            "tenant_id": context.scope.tenant_id,
                            "project_id": context.scope.project_id,
                            "principal_id": context.principal_id,
                            "scopes": context.scopes,
                        })
                        .to_string(),
                    ),
                    None => HttpResponse::error(
                        401,
                        "FORBIDDEN",
                        "the studio needs an API key, tenant/project headers, or deep-link query parameters",
                    ),
                };
            }
            return match studio::asset(path_only) {
                Some(found) => HttpResponse {
                    status: 200,
                    content_type: found.content_type,
                    body: found.body.to_string(),
                    headers: Vec::new(),
                },
                None => {
                    HttpResponse::error(404, "NOT_FOUND", "no studio asset is served at this path")
                }
            };
        }
        // The WebDAV surface (Phase 10, ADR-083): a distinct route prefix,
        // checked before the API router. An absent surface is a 404 (the route
        // does not exist) — never a 501.
        let dav_route = path_only == "/dav" || path_only.starts_with("/dav/");
        if dav_route {
            #[cfg(feature = "webdav")]
            {
                return match &self.webdav {
                    Some(surface) => surface.handle(
                        &self.gateway_for(identity.as_ref()),
                        &request,
                        path_only,
                        identity.as_ref(),
                    ),
                    None => HttpResponse::error(
                        404,
                        "NOT_FOUND",
                        "the WebDAV route does not exist (the surface is not configured)",
                    ),
                };
            }
            #[cfg(not(feature = "webdav"))]
            {
                return HttpResponse::error(
                    404,
                    "NOT_FOUND",
                    "the WebDAV route does not exist (feature off)",
                );
            }
        }
        // The C-b federation bridge surface (D6): a distinct route prefix,
        // checked before the API router. An unconfigured or absent surface is
        // a 404 (the route does not exist) — never a 501.
        if path_only == "/federation/bridge" {
            #[cfg(feature = "federation-bridge")]
            {
                return match &self.federation_bridge {
                    Some(_config) => federation::handle_bridge(
                        &self.gateway_for(identity.as_ref()),
                        &request,
                        identity.as_ref(),
                    ),
                    None => HttpResponse::error(
                        404,
                        "NOT_FOUND",
                        "the federation bridge route does not exist (the surface is not configured)",
                    ),
                };
            }
            #[cfg(not(feature = "federation-bridge"))]
            {
                return HttpResponse::error(
                    404,
                    "NOT_FOUND",
                    "the federation bridge route does not exist (feature off)",
                );
            }
        }
        match rest::resolve(&request.method, &request.path) {
            Route::Health => HttpResponse::json(200, rest::health_json()),
            Route::Metrics => {
                HttpResponse::prometheus(self.gateway.metrics().prometheus_text())
            }
            Route::JobStatus { job_id } => self.job_status(&request, &job_id, identity.as_ref()),
            Route::JobStream { job_id } => self.job_stream(&request, &job_id, identity.as_ref()),
            Route::ChatStream => self.chat_stream(&request, identity.as_ref()),
            Route::Operation { operation_id, .. } => {
                if !request.method.eq_ignore_ascii_case("POST") {
                    return HttpResponse::error(405, "INVALID_SCHEMA", "reads are POSTed");
                }
                self.dispatch(operation_id, &request.body, identity.as_ref())
            }
            Route::MethodNotAllowed { allowed } => HttpResponse::json(
                405,
                serde_json::json!({ "error": { "code": "INVALID_SCHEMA", "safe_message": "method not allowed", "allowed": allowed } })
                    .to_string(),
            ),
            Route::NotFound => {
                HttpResponse::error(404, "NOT_FOUND", "no route is registered at this path")
            }
        }
    }

    /// Render the tool manifest (`tool-manifest.json`).
    pub fn manifest(&self) -> String {
        manifest_json()
    }

    fn dispatch(
        &self,
        operation_id: &'static str,
        body: &str,
        identity: Option<&ukma_security::Principal>,
    ) -> HttpResponse {
        let envelope: RequestEnvelope<Value> = match serde_json::from_str(body) {
            Ok(envelope) => envelope,
            Err(error) => {
                return HttpResponse::error(
                    400,
                    "INVALID_SCHEMA",
                    &format!("request body is not an envelope: {error}"),
                )
            }
        };
        // The path and the body must name the same operation; a mismatch is a
        // client fault, never a silent redirect.
        if envelope.operation != operation_id {
            return HttpResponse::error(
                400,
                "INVALID_SCHEMA",
                &format!(
                    "body operation `{}` does not match route operation `{operation_id}`",
                    envelope.operation
                ),
            );
        }
        let mut envelope = envelope;
        if let Some(principal) = identity {
            apply_principal(&mut envelope.context, principal);
        }
        let response = self.gateway_for(identity).dispatch(envelope);
        Self::render(response)
    }

    /// Resolve an `Authorization: Bearer <api-key>` header at admission
    /// (M9-S17-T7). `Ok(None)` means no key was presented.
    fn resolve_identity(
        &self,
        request: &HttpRequest,
    ) -> Result<Option<ukma_security::Principal>, HttpResponse> {
        let Some(value) = request.header(AUTHORIZATION_HEADER) else {
            return Ok(None);
        };
        let token = value
            .strip_prefix("Bearer ")
            .or_else(|| value.strip_prefix("bearer "))
            .map(str::trim)
            .filter(|token| !token.is_empty())
            .ok_or_else(|| unauthorized("authorization must be a Bearer API key"))?;
        let Some(directory) = self.gateway.directory() else {
            return Err(HttpResponse::error(
                503,
                "CAPABILITY_UNAVAILABLE",
                "this server has no identity directory",
            ));
        };
        let directory = directory.lock().map_err(|_| {
            HttpResponse::error(500, "INTERNAL", "the identity directory is unavailable")
        })?;
        directory
            .resolve(Some(token))
            .map(Some)
            .map_err(|_| unauthorized("the API key is not valid"))
    }

    fn job_status(
        &self,
        request: &HttpRequest,
        job_id: &str,
        identity: Option<&ukma_security::Principal>,
    ) -> HttpResponse {
        let Some(context) = self.request_context(request, job_id, identity) else {
            return HttpResponse::error(
                400,
                "INVALID_SCHEMA",
                "job status needs an API key or the x-ukma-tenant-id and x-ukma-project-id headers",
            );
        };
        let response = self.gateway_for(identity).dispatch(RequestEnvelope {
            api_version: API_VERSION.to_string(),
            operation: "system.get_job".to_string(),
            context,
            input: serde_json::json!({ "job_id": job_id }),
        });
        Self::render(response)
    }

    /// Stream a job's progress as NDJSON (M9-S17).
    ///
    /// The snapshots come from `system.get_job`, read repeatedly. A job that
    /// finishes ends the stream; a job that does not is bounded by
    /// [`stream::MAX_STREAM_LINES`], because a stream that follows a stuck job
    /// forever is a connection leak with extra steps.
    fn job_stream(
        &self,
        request: &HttpRequest,
        job_id: &str,
        identity: Option<&ukma_security::Principal>,
    ) -> HttpResponse {
        let Some(context) = self.request_context(request, job_id, identity) else {
            return HttpResponse::error(
                400,
                "INVALID_SCHEMA",
                "job streaming needs an API key or the x-ukma-tenant-id and x-ukma-project-id headers",
            );
        };
        let mut snapshots: Vec<(String, Value)> = Vec::new();
        for _ in 0..stream::MAX_STREAM_LINES {
            let response = self.gateway_for(identity).dispatch(RequestEnvelope {
                api_version: API_VERSION.to_string(),
                operation: "system.get_job".to_string(),
                context: context.clone(),
                input: serde_json::json!({ "job_id": job_id }),
            });
            let payload = serde_json::to_value(&response).unwrap_or(Value::Null);
            let stage = response
                .data
                .as_ref()
                .and_then(|data| data.get("stage"))
                .and_then(Value::as_str)
                .unwrap_or("unknown")
                .to_string();
            let terminal =
                stream::is_terminal(&stage) || matches!(response.status, ResponseStatus::Error);
            snapshots.push((stage, payload));
            if terminal {
                break;
            }
        }
        HttpResponse::ndjson(stream::render_stream(
            job_id,
            &snapshots,
            stream::MAX_STREAM_LINES,
        ))
    }

    /// Stream a chat completion as SSE (clean-room auxiliary surface, like the
    /// job stream). Honest degradation: with no LLM provider configured, a single
    /// `error` frame (`llm_unavailable`) is emitted and the stream ends — no
    /// completion is fabricated. With a provider, each incremental chunk becomes
    /// a `data:` frame (a non-streaming provider yields exactly one, the honest
    /// whole-completion fallback) and the stream ends with a `data: [DONE]`
    /// frame; a transport error becomes an `error` frame and stops the stream.
    fn chat_stream(
        &self,
        request: &HttpRequest,
        identity: Option<&ukma_security::Principal>,
    ) -> HttpResponse {
        let prompt = self.query_param(request, "prompt");
        let Some(prompt) = prompt.filter(|value| !value.trim().is_empty()) else {
            return HttpResponse::sse(sse_error(
                "INVALID_SCHEMA",
                "the prompt query parameter is required",
            ));
        };
        // The stream spends model tokens, so it is never an anonymous surface:
        // the caller must have authenticated at admission (an API key resolves
        // to a principal). Reported in-band like every other chat-stream error.
        if identity.is_none() {
            return HttpResponse::sse(sse_error(
                "UNAUTHENTICATED",
                "the chat stream requires an API key (Authorization: Bearer <key>)",
            ));
        }
        let runtime = LlmRuntime::from_env();
        let Some(frames) = runtime.chat_stream(&prompt) else {
            return HttpResponse::sse(sse_error(
                "LLM_UNAVAILABLE",
                "no LLM provider is configured",
            ));
        };
        // W-5.7: every frame is emitted through the SSE relay, so each one
        // carries a monotonic `id:` a client can present back as
        // `Last-Event-ID`. A re-attach replays what came after that id before
        // the new completion starts (the resume index remembers the last id
        // when the client does not send the header).
        let principal = identity
            .map(|principal| principal.principal_id.clone())
            .unwrap_or_default();
        let resume_from = request
            .header(LAST_EVENT_ID_HEADER)
            .map(str::to_string)
            .or_else(|| self.sse_index.last_seen(&principal));
        let mut out = String::new();
        if let Some(last_event_id) = resume_from {
            for frame in self.sse.resume(&last_event_id) {
                out.push_str(&frame);
            }
        }
        for chunk in frames {
            match chunk {
                Ok(text) => {
                    let data = serde_json::json!({ "delta": text }).to_string();
                    out.push_str(&self.sse.append_frame("delta", &data));
                }
                Err(error) => {
                    let data = serde_json::json!({
                        "code": "LLM_TRANSPORT",
                        "message": error.to_string(),
                    })
                    .to_string();
                    out.push_str(&self.sse.append_frame("error", &data));
                    break;
                }
            }
        }
        if let Some(id) = self.sse.last_id() {
            self.sse_index.record(&principal, &id);
        }
        out.push_str("data: [DONE]\n\n");
        HttpResponse::sse(out)
    }

    /// Read a single query parameter (percent-decoded) from the path.
    fn query_param(&self, request: &HttpRequest, name: &str) -> Option<String> {
        let query = request.path.split('?').nth(1)?;
        for pair in query.split('&') {
            let mut parts = pair.splitn(2, '=');
            let key = parts.next()?;
            let value = parts.next().unwrap_or("");
            if key == name {
                return Some(percent_decode(value));
            }
        }
        None
    }

    /// The request context the studio's deep link carries in query parameters
    /// (`tenant`, `project`, `principal`, `scopes`). A studio page opens as a
    /// bare browser GET — it cannot send custom headers or an API key — so
    /// only `/studio/config.json` may build its context this way; operation
    /// routes still require header or API-key identity. The API key (and the
    /// headers) always win: this fallback runs only when `request_context`
    /// found nothing.
    fn studio_query_context(&self, request: &HttpRequest) -> Option<RequestContext> {
        let tenant_id = self.query_param(request, "tenant")?;
        let project_id = self.query_param(request, "project")?;
        let principal_id = self
            .query_param(request, "principal")
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| "anonymous".to_string());
        let scopes = self
            .query_param(request, "scopes")
            .map(|value| {
                value
                    .split(|c: char| c == ',' || c.is_whitespace())
                    .filter(|scope| !scope.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        Some(RequestContext {
            request_id: "http-studio".to_string(),
            trace_id: request
                .header(TRACE_HEADER)
                .unwrap_or("trace-http")
                .to_string(),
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
            consistency: Consistency::Eventual,
            required_generation: None,
            snapshot_id: None,
            idempotency_key: None,
            expected_etag: None,
            delegation_token: None,
        })
    }

    /// The request context a context-free route builds from a resolved identity
    /// or, without one, from headers (M9-S17-T7).
    fn request_context(
        &self,
        request: &HttpRequest,
        id: &str,
        identity: Option<&ukma_security::Principal>,
    ) -> Option<RequestContext> {
        let tenant_id = identity
            .map(|principal| principal.tenant_id.clone())
            .or_else(|| request.header(TENANT_HEADER).map(str::to_string))?;
        let project_id = identity
            .map(|principal| principal.project_id.clone())
            .or_else(|| request.header(PROJECT_HEADER).map(str::to_string))?;
        let (principal_id, scopes) = match identity {
            Some(principal) => (
                principal.principal_id.clone(),
                // A root key holds `*`; it must still name the scopes it wants,
                // because it is not a data-plane credential (ADR-068).
                if principal.scopes.iter().any(|scope| scope == "*") {
                    header_scopes(request)
                } else {
                    principal.scopes.clone()
                },
            ),
            None => (
                request
                    .header(PRINCIPAL_HEADER)
                    .unwrap_or("anonymous")
                    .to_string(),
                header_scopes(request),
            ),
        };
        Some(RequestContext {
            request_id: format!("http-{id}"),
            trace_id: request
                .header(TRACE_HEADER)
                .unwrap_or("trace-http")
                .to_string(),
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
            consistency: Consistency::Eventual,
            required_generation: None,
            snapshot_id: None,
            idempotency_key: None,
            expected_etag: None,
            delegation_token: None,
        })
    }

    fn render(response: ukma_contracts::ResponseEnvelope<Value>) -> HttpResponse {
        let status = match response.status {
            ResponseStatus::Ok | ResponseStatus::Partial => 200,
            ResponseStatus::Error => status_for(
                response
                    .error
                    .as_ref()
                    .map(|error| error.code.as_str())
                    .unwrap_or("INTERNAL"),
            ),
        };
        let body = serde_json::to_string(&response)
            .unwrap_or_else(|error| format!("{{\"error\":\"{error}\"}}"));
        HttpResponse::json(status, body)
    }
}

/// Operations the server exposes, in registry order.
pub fn exposed_operations() -> Vec<&'static str> {
    OPERATIONS.iter().map(|spec| spec.operation_id).collect()
}

/// Spawn a background thread serving `server` on `addr` (a literal
/// `host:port`), returning the bound local address and the thread handle.
///
/// This is the embedded HTTP transport for **single-surface** mode: the
/// `ukma --mcp` binary runs this thread alongside the blocking stdio loop, so
/// one process serves both the agent (stdio MCP) and the IDE client (HTTP) —
/// no separate `ukma-server` process is needed. The thread owns an accept
/// loop; each connection is served one request at a time, honouring
/// `Connection: close` and keep-alive, with a 30-second read timeout that
/// bounds a silent socket.
///
/// Binding happens on the calling thread, so a busy or invalid port surfaces
/// as `Err` before the thread starts and the caller can degrade gracefully
/// (the stdio MCP surface is never affected by an HTTP bind failure).
/// Maximum number of connections the embedded listener serves at the same time.
///
/// RM-D3: a connection that is stuck must not block the others, so each one is
/// served on its own thread — and the concurrency is bounded: a connection
/// beyond the limit is answered 503 at once rather than queueing behind a
/// slow peer.
pub const MAX_CONCURRENT_CONNECTIONS: usize = 64;

pub fn spawn_http_thread(
    server: std::sync::Arc<Server>,
    addr: &str,
) -> Result<(std::thread::JoinHandle<()>, std::net::SocketAddr), std::io::Error> {
    spawn_http_thread_with_limit(server, addr, MAX_CONCURRENT_CONNECTIONS)
}

/// Spawn the listener with an explicit connection limit (tests use a small
/// limit; production uses [`MAX_CONCURRENT_CONNECTIONS`]).
fn spawn_http_thread_with_limit(
    server: std::sync::Arc<Server>,
    addr: &str,
    limit: usize,
) -> Result<(std::thread::JoinHandle<()>, std::net::SocketAddr), std::io::Error> {
    let listener = std::net::TcpListener::bind(addr)?;
    let local = listener.local_addr()?;
    let handle = std::thread::spawn(move || accept_loop(&server, listener, limit));
    Ok((handle, local))
}

fn accept_loop(server: &std::sync::Arc<Server>, listener: std::net::TcpListener, limit: usize) {
    let active = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    for stream in listener.incoming() {
        let mut stream = match stream {
            Ok(stream) => stream,
            Err(error) => {
                eprintln!("ukma-server: accept error: {error}");
                continue;
            }
        };
        let in_flight = active.fetch_add(1, std::sync::atomic::Ordering::AcqRel) + 1;
        if in_flight > limit {
            active.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
            let _ = stream.set_write_timeout(Some(std::time::Duration::from_secs(5)));
            let overloaded = HttpResponse::error(
                503,
                "RESOURCE_LIMIT",
                "the server is serving its connection limit",
            );
            let _ = write_response(&mut stream, &overloaded, "close");
            continue;
        }
        let timeout = std::time::Duration::from_secs(30);
        let _ = stream.set_read_timeout(Some(timeout));
        let _ = stream.set_write_timeout(Some(timeout));
        let server = std::sync::Arc::clone(server);
        let active = std::sync::Arc::clone(&active);
        std::thread::spawn(move || {
            if let Err(error) = serve_connection(&server, &mut stream) {
                eprintln!("ukma-server: connection error: {error}");
            }
            active.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
        });
    }
}

/// Serve requests on one connection until the peer closes or asks to close.
fn serve_connection<R>(server: &Server, stream: &mut R) -> std::io::Result<()>
where
    R: std::io::Read + std::io::Write,
{
    loop {
        let Some((method, path, headers, body)) = read_request(stream)? else {
            return Ok(());
        };
        let wants_close = pool::wants_close(&headers);
        let mut request = HttpRequest::new(&method, &path, &body);
        request.headers = headers;
        let response = server.handle(request);
        let connection = if wants_close { "close" } else { "keep-alive" };
        write_response(stream, &response, connection)?;
        if wants_close {
            return Ok(());
        }
    }
}

/// A parsed HTTP request: method, path, headers, body.
type ParsedRequest = (String, String, BTreeMap<String, String>, String);

/// Read one request, or `None` when the peer closed. The header section is
/// read byte-accurately (never reading ahead into the body or a pipelined
/// next request) and the body is read with `read_exact` for exactly
/// `content-length` bytes, so a keep-alive connection is never desynchronised.
fn read_request<R: std::io::Read>(stream: &mut R) -> std::io::Result<Option<ParsedRequest>> {
    const MAX_HEADER_BYTES: usize = 64 * 1024;
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        match stream.read(&mut byte)? {
            0 => {
                // A half request, or the peer closing a keep-alive connection
                // between requests: there is no next request to serve.
                return Ok(None);
            }
            _ => {
                head.push(byte[0]);
                if head.len() >= 4 && head[head.len() - 4..] == *b"\r\n\r\n" {
                    break;
                }
                if head.len() > MAX_HEADER_BYTES {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        "request headers too large",
                    ));
                }
            }
        }
    }
    let head = String::from_utf8_lossy(&head).to_string();
    let mut lines = head.split("\r\n");
    let request_line = lines.next().unwrap_or_default();
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or_default().to_string();
    let path = parts.next().unwrap_or_default().to_string();
    if method.is_empty() || path.is_empty() {
        return Ok(None);
    }
    let mut headers = BTreeMap::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        if let Some((name, value)) = line.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_string());
        }
    }
    let length: usize = headers
        .get("content-length")
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    let mut body = vec![0u8; length];
    if length > 0 {
        stream.read_exact(&mut body)?;
    }
    Ok(Some((
        method,
        path,
        headers,
        String::from_utf8_lossy(&body).to_string(),
    )))
}

fn write_response<R: std::io::Write>(
    stream: &mut R,
    response: &HttpResponse,
    connection: &str,
) -> std::io::Result<()> {
    let mut head = format!(
        "HTTP/1.1 {} {}\r\ncontent-type: {}\r\ncontent-length: {}\r\nconnection: {connection}\r\n",
        response.status,
        reason(response.status),
        response.content_type,
        response.body.len()
    );
    for (name, value) in &response.headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    stream.write_all(response.body.as_bytes())?;
    stream.flush()
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        202 => "Accepted",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        410 => "Gone",
        413 => "Payload Too Large",
        422 => "Unprocessable Content",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        _ => "Unknown",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_registry_operation_has_a_route_with_a_status_mapping() {
        let server = Server::in_memory();
        for spec in OPERATIONS {
            let (_, path) = rest::route_of(spec.server_method).expect("route parses");
            let response = server.handle(HttpRequest::new("POST", path, "{}"));
            assert_eq!(
                response.status, 400,
                "{} accepted an empty body",
                spec.operation_id
            );
            for code in spec.error_codes {
                let status = status_for(code);
                assert!((400..=599).contains(&status), "{code} mapped to {status}");
            }
        }
    }

    #[test]
    fn health_and_unknown_routes_are_distinguished() {
        let server = Server::in_memory();
        let health = server.handle(HttpRequest::new("GET", "/api/v1/health", ""));
        assert_eq!(health.status, 200);
        assert!(health.body.contains("\"status\":\"ok\""));

        let missing = server.handle(HttpRequest::new("GET", "/api/v1/nope", ""));
        assert_eq!(missing.status, 404);

        let wrong_method = server.handle(HttpRequest::new("GET", "/api/v1/memory/search", ""));
        assert_eq!(wrong_method.status, 405);
    }

    /// Positive: the embedded HTTP thread answers a real TCP request over a
    /// live socket, proving the `ukma --mcp` process can serve the HTTP
    /// surface in-process without a separate `ukma-server`.
    #[test]
    fn positive_the_embedded_thread_serves_health_over_a_live_socket() {
        use std::io::{Read, Write};

        let server = std::sync::Arc::new(Server::in_memory());
        let (_handle, local) = spawn_http_thread(server, "127.0.0.1:0").expect("bind");
        let mut stream = std::net::TcpStream::connect(local).expect("connect");
        let request = "GET /api/v1/health HTTP/1.1\r\nhost: test\r\nconnection: close\r\n\r\n";
        stream.write_all(request.as_bytes()).expect("write request");
        let mut response = String::new();
        stream.read_to_string(&mut response).expect("read response");
        assert!(response.starts_with("HTTP/1.1 200"), "got: {response}");
        assert!(response.contains("\"status\":\"ok\""), "got: {response}");
        // The accept loop runs for the lifetime of the process by design
        // (no shutdown channel); joining it here would deadlock the test,
        // so the thread is intentionally left to process-exit teardown.
    }

    /// RM-D3 positive: a connection that sends nothing does not block the
    /// others — each connection is served on its own thread.
    #[test]
    fn a_stuck_connection_does_not_block_another_one() {
        use std::io::{Read, Write};
        use std::time::Instant;

        let server = std::sync::Arc::new(Server::in_memory());
        let (_handle, local) = spawn_http_thread(server, "127.0.0.1:0").expect("bind");
        // A connection that never sends a request: with the single-threaded
        // accept loop it held the listener for the whole 30-second read
        // timeout, and every other client queued behind it.
        let stuck = std::net::TcpStream::connect(local).expect("connect stuck");
        let started = Instant::now();
        let mut live = std::net::TcpStream::connect(local).expect("connect live");
        live.write_all(b"GET /api/v1/health HTTP/1.1\r\nhost: t\r\nconnection: close\r\n\r\n")
            .expect("write health");
        let mut out = String::new();
        live.read_to_string(&mut out).expect("read health");
        assert!(out.starts_with("HTTP/1.1 200"), "got: {out}");
        assert!(
            started.elapsed() < std::time::Duration::from_secs(2),
            "the second connection waited {:?} behind the stuck one",
            started.elapsed()
        );
        drop(stuck);
    }

    /// RM-D3 negative: a connection over the limit is answered 503 at once.
    #[test]
    fn a_connection_over_the_limit_is_answered_503() {
        use std::io::{Read, Write};

        let server = std::sync::Arc::new(Server::in_memory());
        let (_handle, local) =
            spawn_http_thread_with_limit(server, "127.0.0.1:0", 1).expect("bind");
        // The first connection holds the only slot (it parks on its read).
        let held = std::net::TcpStream::connect(local).expect("connect held");
        let mut refused = false;
        for _ in 0..100 {
            let mut probe = std::net::TcpStream::connect(local).expect("connect probe");
            probe
                .write_all(b"GET /api/v1/health HTTP/1.1\r\nhost: t\r\nconnection: close\r\n\r\n")
                .expect("write probe");
            let mut out = String::new();
            let _ = probe.read_to_string(&mut out);
            if out.starts_with("HTTP/1.1 503") {
                refused = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(refused, "a connection over the limit must be answered 503");
        drop(held);
    }

    /// Failure: binding an already-taken port fails before the thread starts,
    /// so a caller can degrade to stdio-only without a half-open server.
    #[test]
    fn failure_a_taken_port_is_a_clean_bind_error() {
        let held = std::net::TcpListener::bind("127.0.0.1:0").expect("bind holder");
        let addr = held.local_addr().expect("addr");
        let server = std::sync::Arc::new(Server::in_memory());
        assert!(spawn_http_thread(server, &addr.to_string()).is_err());
    }

    /// Positive: the SSE chat-stream endpoint is a clean, structured SSE
    /// response — 200, `text/event-stream`, cache disabled — and reports
    /// problems as in-band `error` frames. A missing `prompt` yields
    /// `INVALID_SCHEMA` without touching any LLM, so the test is
    /// deterministic even when a developer's `~/.ukma/llm.json` exists.
    #[test]
    fn positive_the_chat_stream_endpoint_streams_structured_sse() {
        let server = Server::in_memory();
        let response = server.handle(HttpRequest::new("GET", "/api/v1/llm/chat/stream", ""));
        assert_eq!(
            response.status, 200,
            "SSE is always 200; errors are in-band: {}",
            response.body
        );
        assert_eq!(response.content_type, SSE_CONTENT_TYPE);
        assert!(
            response
                .headers
                .contains(&("Cache-Control".to_string(), "no-cache".to_string())),
            "SSE disables caching: {:?}",
            response.headers
        );
        assert!(
            response.body.contains("event: error"),
            "got: {}",
            response.body
        );
        assert!(
            response.body.contains("\"code\":\"INVALID_SCHEMA\""),
            "got: {}",
            response.body
        );
    }

    /// Negative: a malformed request degrades to an error body without
    /// crashing or hanging the server, and the keep-alive loop survives it:
    /// the next request on the same socket gets a healthy 200. A line with
    /// no path is unparseable at the request-line level; the server closes
    /// that connection (clean EOF, no half-answered body) and the next
    /// socket still works.
    #[test]
    fn negative_a_malformed_request_does_not_kill_keep_alive() {
        use std::io::{Read, Write};

        let server = std::sync::Arc::new(Server::in_memory());
        let (_handle, local) = spawn_http_thread(server, "127.0.0.1:0").expect("bind");
        let mut stream = std::net::TcpStream::connect(local).expect("connect");

        // The malformed line parses as method=THIS path=IS — an unknown
        // route, so the server answers a 404 error body (no crash) and,
        // since no `connection: close` was sent, keeps the connection open.
        stream
            .write_all(b"THIS IS NOT HTTP\r\n\r\n")
            .expect("write bad");
        // Read exactly the headers plus the content-length body (the
        // connection stays open, so `read_to_string` would block until the
        // 30-second keep-alive read timeout).
        let mut head = String::new();
        let mut content_length = 0usize;
        let mut byte = [0u8; 1];
        loop {
            stream.read_exact(&mut byte).expect("read byte");
            head.push(byte[0] as char);
            if head.ends_with("\r\n\r\n") {
                break;
            }
        }
        if let Some(line) = head
            .lines()
            .find(|l| l.to_ascii_lowercase().starts_with("content-length:"))
        {
            content_length = line
                .split_whitespace()
                .nth(1)
                .and_then(|n| n.parse().ok())
                .unwrap_or(0);
        }
        let mut body = vec![0u8; content_length];
        if !body.is_empty() {
            stream.read_exact(&mut body).expect("read body");
        }
        assert!(
            head.starts_with("HTTP/1.1 404"),
            "malformed line got: {head}"
        );

        // The keep-alive loop survived the malformed request: the very next
        // request on the same socket gets a healthy 200.
        stream
            .write_all(b"GET /api/v1/health HTTP/1.1\r\nhost: t\r\nconnection: close\r\n\r\n")
            .expect("write next");
        let mut follow_up = String::new();
        stream
            .read_to_string(&mut follow_up)
            .expect("read follow-up");
        assert!(follow_up.starts_with("HTTP/1.1 200"), "got: {follow_up}");
        assert!(follow_up.contains("\"status\":\"ok\""), "got: {follow_up}");

        // A single-token line has no path; the server closes the
        // connection (clean EOF, no half-answered body) without crashing.
        drop(stream);
        let mut ghost = std::net::TcpStream::connect(local).expect("connect ghost");
        ghost.write_all(b"GARBAGE\r\n\r\n").expect("write ghost");
        let mut ghost_out = String::new();
        ghost
            .read_to_string(&mut ghost_out)
            .expect("read ghost eof");
        assert_eq!(ghost_out, "", "unparseable line got: {ghost_out}");
        drop(ghost);

        // And a fresh socket still gets a healthy 200.
        let mut fresh = std::net::TcpStream::connect(local).expect("connect fresh");
        fresh
            .write_all(b"GET /api/v1/health HTTP/1.1\r\nhost: t\r\nconnection: close\r\n\r\n")
            .expect("write fresh");
        let mut out = String::new();
        fresh.read_to_string(&mut out).expect("read fresh");
        assert!(out.starts_with("HTTP/1.1 200"), "got: {out}");
        // Same as the other live-socket test: the accept loop is eternal
        // by design, so it is intentionally not joined.
    }

    /// Regression: the daemon (`ukma --mcp` / warm daemon) and the HTTP
    /// surface must share **one** gateway — one `Arc<Gateway>` behind both
    /// `Server` instances. A write through one side must be visible through
    /// the other (matching etag, not a `NOT_FOUND`), which was not the case
    /// when `ukma-server` built a second, separate in-memory registry and
    /// exposed a hardcoded 5-operation subset instead of the 243-operation
    /// registry surface.
    #[test]
    fn the_daemon_and_the_server_share_one_stateful_gateway() {
        use serde_json::json;

        // One gateway, two surfaces: the daemon side keeps its own
        // `Arc<Gateway>` clone (what `ukma --mcp` holds) and the HTTP
        // surface is built from the same `Arc` — not a second gateway.
        // The memory service is bound explicitly to a fresh in-memory
        // instance: the factory default profile is now `sqlite`, and the
        // plain `default_gateway()` wiring would resolve the process-wide
        // durable shared runtime (fixed ids/etags would then meet records
        // committed by an earlier run of this same test).
        let services = ukma_mcp::Services::in_memory()
            .with_memory(std::sync::Arc::new(memory_domain::MemoryService::new()));
        // Local-trusted profile: this test drives the shared gateway directly
        // (the daemon side), so the envelope's scopes are the grant — the HTTP
        // surface binds its own resolver per request on top of it.
        let shared = std::sync::Arc::new(ukma_mcp::gateway::local_trusted(
            ukma_mcp::build(&services).expect("the default handler set registers cleanly"),
        ));
        let daemon_side = std::sync::Arc::clone(&shared);
        let server = Server::from_arc(std::sync::Arc::clone(&shared));

        let context = |scopes: &[&str]| RequestContext {
            request_id: "reg-1".into(),
            trace_id: "trace-reg".into(),
            scope: ScopeRef {
                tenant_id: "t".into(),
                project_id: "p".into(),
                repo_id: None,
                workspace_id: None,
                agent_id: None,
                session_id: None,
            },
            principal_id: "principal".into(),
            scopes: scopes.iter().map(|scope| scope.to_string()).collect(),
            deadline_at: None,
            consistency: Consistency::Eventual,
            required_generation: None,
            snapshot_id: None,
            idempotency_key: Some("reg-1".into()),
            expected_etag: Some("\"e\"".into()),
            delegation_token: None,
        };
        let resource = json!({
            "path": "ukma://t/p/memory/notes",
            "domain": "memory",
            "entity_id": "notes",
        });

        // Write through the daemon side.
        let write = daemon_side.dispatch(RequestEnvelope {
            api_version: "1.2.3".into(),
            operation: "namespace.write".into(),
            context: context(&["namespace:write"]),
            input: json!({
                "resource": resource,
                "content_ref": "artifact-1",
                "expected_etag": null,
            }),
        });
        assert!(write.error.is_none(), "write failed: {:?}", write.error);
        let written_etag = write
            .data
            .as_ref()
            .expect("write receipt")
            .get("etag")
            .and_then(Value::as_str)
            .expect("etag in receipt");

        // Read it back through the HTTP surface's `Server` (a different
        // object, the same `Arc<Gateway>`).
        let read = server.gateway().dispatch(RequestEnvelope {
            api_version: "1.2.3".into(),
            operation: "namespace.get_attrs".into(),
            context: context(&["memory:read"]),
            input: json!({ "resource": resource }),
        });
        assert!(read.error.is_none(), "read failed: {:?}", read.error);
        let read_etag = read
            .data
            .as_ref()
            .expect("read receipt")
            .get("etag")
            .and_then(Value::as_str)
            .expect("etag in read");
        assert_eq!(
            written_etag, read_etag,
            "a write through one surface must be visible through the other"
        );
    }
}
