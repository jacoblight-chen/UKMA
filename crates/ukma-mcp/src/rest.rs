//! REST surface (§31.2).
//!
//! Every domain operation is `POST /api/v1/{domain}/{operation}` — reads are POST
//! too. `GET` exists only for health and job status, as the registry declares.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use ukma_contracts::generated::{OperationSpec, OPERATIONS};

/// Path prefix of the public API.
pub const API_PREFIX: &str = "/api/v1";
/// Health route.
pub const HEALTH_PATH: &str = "/api/v1/health";
/// Job status route prefix.
pub const JOB_PATH_PREFIX: &str = "/api/v1/jobs/";
/// Job progress stream route suffix (M9-S17): `GET /api/v1/jobs/{id}/stream`.
///
/// NDJSON rather than a single body, so a caller can watch a long job without
/// holding a request open on a snapshot that will be stale by the time it lands.
pub const JOB_STREAM_SUFFIX: &str = "/stream";
/// Prometheus scrape route (ADR-072). Deliberately outside `/api/v1`: it is an
/// operator surface, not a registered operation.
pub const METRICS_PATH: &str = "/metrics";
/// Chat-stream route (SSE). Deliberately outside the operation registry: it is
/// an auxiliary streaming surface (like `JOB_STREAM_SUFFIX`), not a registered
/// operation, so adding it does not touch the closed schema (SCHEMA_CLOSED).
pub const CHAT_STREAM_PATH: &str = "/api/v1/llm/chat/stream";
/// One resolved route.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    /// A registered operation.
    Operation {
        /// Canonical operation id.
        operation_id: &'static str,
        /// HTTP method the registry declares.
        method: &'static str,
        /// Path.
        path: &'static str,
    },
    /// `GET /api/v1/health`.
    Health,
    /// `GET /metrics` — Prometheus text exposition (ADR-072).
    Metrics,
    /// `GET /api/v1/jobs/{id}`.
    JobStatus {
        /// Job id from the path.
        job_id: String,
    },
    /// `GET /api/v1/jobs/{id}/stream` ? one JSON object per line (M9-S17).
    JobStream {
        /// Job id from the path.
        job_id: String,
    },
    /// `GET /api/v1/llm/chat/stream` ? SSE chat-completion stream.
    ChatStream,
    /// The path exists but the method is not allowed.
    MethodNotAllowed {
        /// Method that is allowed.
        allowed: &'static str,
    },
    /// Nothing is registered at this path.
    NotFound,
}

/// Split a registry `server_method` into `(method, path)`.
pub fn route_of(server_method: &str) -> Option<(&str, &str)> {
    let mut parts = server_method.split_whitespace();
    let method = parts.next()?;
    let path = parts.next()?;
    if parts.next().is_some() || !path.starts_with(API_PREFIX) {
        return None;
    }
    Some((method, path))
}

/// The REST route index (RM-F7): path → registered spec. `resolve` and
/// `operation_of_path` are one map lookup per request instead of a linear
/// scan of the registry. A duplicate route fails the build of the index.
fn route_index() -> &'static BTreeMap<&'static str, &'static OperationSpec> {
    static INDEX: OnceLock<BTreeMap<&'static str, &'static OperationSpec>> = OnceLock::new();
    INDEX.get_or_init(|| {
        let mut map = BTreeMap::new();
        for spec in OPERATIONS {
            if let Some((_, route)) = route_of(spec.server_method) {
                assert!(
                    map.insert(route, spec).is_none(),
                    "duplicate REST route `{route}` in the registry"
                );
            }
        }
        map
    })
}

/// Resolve an HTTP request to a route.
pub fn resolve(method: &str, path: &str) -> Route {
    let method = method.to_ascii_uppercase();
    let path_only = path.split('?').next().unwrap_or(path).to_string();

    if path_only == HEALTH_PATH {
        return if method == "GET" {
            Route::Health
        } else {
            Route::MethodNotAllowed { allowed: "GET" }
        };
    }
    if path_only == METRICS_PATH {
        return if method == "GET" {
            Route::Metrics
        } else {
            Route::MethodNotAllowed { allowed: "GET" }
        };
    }
    if path_only == CHAT_STREAM_PATH {
        return if method == "GET" {
            Route::ChatStream
        } else {
            Route::MethodNotAllowed { allowed: "GET" }
        };
    }
    if let Some(rest) = path_only.strip_prefix(JOB_PATH_PREFIX) {
        if let Some(job_id) = rest.strip_suffix(JOB_STREAM_SUFFIX) {
            if !job_id.is_empty() && !job_id.contains('/') {
                return if method == "GET" {
                    Route::JobStream {
                        job_id: job_id.to_string(),
                    }
                } else {
                    Route::MethodNotAllowed { allowed: "GET" }
                };
            }
            return Route::NotFound;
        }
        if !rest.is_empty() && !rest.contains('/') {
            return if method == "GET" {
                Route::JobStatus {
                    job_id: rest.to_string(),
                }
            } else {
                Route::MethodNotAllowed { allowed: "GET" }
            };
        }
    }

    let registered = route_index().get(path_only.as_str()).copied();
    match registered {
        Some(spec) => match route_of(spec.server_method) {
            Some((_declared, route)) if route == path_only => {
                if method == "POST" {
                    Route::Operation {
                        operation_id: spec.operation_id,
                        method: "POST",
                        path: spec
                            .server_method
                            .split_whitespace()
                            .nth(1)
                            .unwrap_or(route),
                    }
                } else {
                    Route::MethodNotAllowed { allowed: "POST" }
                }
            }
            _ => Route::NotFound,
        },
        None => Route::NotFound,
    }
}

/// Operation id of a REST path, when registered.
pub fn operation_of_path(path: &str) -> Option<&'static str> {
    route_index().get(path).map(|spec| spec.operation_id)
}

/// Health payload.
pub fn health_json() -> String {
    serde_json::json!({
        "spec_version": "0.2.1",
        "api_major": 1,
        "status": "ok",
        "operations": OPERATIONS.len(),
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_registered_route_parses_and_resolves() {
        for spec in OPERATIONS {
            let (method, path) = route_of(spec.server_method).expect("parsable route");
            assert_eq!(method, "POST");
            assert_eq!(operation_of_path(path), Some(spec.operation_id));
            match resolve("POST", path) {
                Route::Operation { operation_id, .. } => {
                    assert_eq!(operation_id, spec.operation_id);
                }
                other => panic!("{path} resolved to {other:?}"),
            }
        }
    }

    #[test]
    fn reads_are_posted_and_get_is_refused() {
        match resolve("GET", "/api/v1/code/get_symbol") {
            Route::MethodNotAllowed { allowed } => assert_eq!(allowed, "POST"),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn health_and_job_status_are_the_only_get_routes() {
        assert_eq!(resolve("GET", "/api/v1/health"), Route::Health);
        assert_eq!(
            resolve("POST", "/api/v1/health"),
            Route::MethodNotAllowed { allowed: "GET" }
        );
        assert_eq!(
            resolve("GET", "/api/v1/jobs/job-1"),
            Route::JobStatus {
                job_id: "job-1".to_string()
            }
        );
        assert_eq!(
            resolve("POST", "/api/v1/jobs/job-1"),
            Route::MethodNotAllowed { allowed: "GET" }
        );
        let json: serde_json::Value = serde_json::from_str(&health_json()).unwrap();
        assert_eq!(json["status"], "ok");
        assert_eq!(json["operations"], OPERATIONS.len());
    }

    #[test]
    fn unknown_paths_and_bad_methods_are_reported() {
        assert_eq!(resolve("POST", "/api/v1/nope/nothing"), Route::NotFound);
        assert_eq!(
            resolve("DELETE", "/api/v1/code/get_symbol"),
            Route::MethodNotAllowed { allowed: "POST" }
        );
        assert_eq!(resolve("GET", "/api/v1/jobs/"), Route::NotFound);
        assert_eq!(
            resolve("GET", "/api/v1/jobs/job-1/stream"),
            Route::JobStream {
                job_id: "job-1".to_string()
            }
        );
        assert_eq!(
            resolve("POST", "/api/v1/jobs/job-1/stream"),
            Route::MethodNotAllowed { allowed: "GET" }
        );
        // A stream request for a missing id is a 404, not a status read.
        assert_eq!(resolve("GET", "/api/v1/jobs//stream"), Route::NotFound);
        assert!(route_of("GET /health").is_none());
        assert!(route_of("POST /api/v1/x extra").is_none());
        // Query strings are ignored.
        assert!(matches!(
            resolve("POST", "/api/v1/code/get_symbol?x=1"),
            Route::Operation { .. }
        ));
    }

    #[test]
    fn the_chat_stream_route_is_a_get_outside_the_registry() {
        assert_eq!(resolve("GET", CHAT_STREAM_PATH), Route::ChatStream);
        assert_eq!(
            resolve("POST", CHAT_STREAM_PATH),
            Route::MethodNotAllowed { allowed: "GET" }
        );
        // It is an auxiliary surface, not a registered operation.
        assert_eq!(operation_of_path(CHAT_STREAM_PATH), None);
    }
}
