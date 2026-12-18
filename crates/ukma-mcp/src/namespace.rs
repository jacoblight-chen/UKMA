//! `ukma://` namespace resolver (ADR-067, M9-S06).
//!
//! One address grammar for everything the memory domain holds, so an agent (or a
//! human) can browse memory the way it browses a filesystem:
//!
//! ```text
//! ukma://<tenant>/<project>                      domains
//! ukma://<tenant>/<project>/memory               record kinds
//! ukma://<tenant>/<project>/memory/<kind>        record ids of that kind
//! ukma://<tenant>/<project>/memory/<kind>/<id>   one record
//! ukma://<tenant>/<project>/session              session ids
//! ukma://<tenant>/<project>/session/<id>         one session
//! ```
//!
//! **Scope rule:** the tenant and project in the URI must be the caller's own.
//! A namespace can never widen visibility — a foreign path is
//! `CROSS_SCOPE_DENIED`, not an empty listing.

use std::sync::Arc;

use memory_domain::domain::{
    DetailLevel, GetSession, ListMemoryQuery, ListSessions, MemoryKind, PageRequest, Ref,
    RetrieveMemory,
};
use memory_domain::service::MemoryService;
use serde_json::{json, Value};

use crate::error::GatewayError;

/// Scheme prefix of a namespace URI.
pub const SCHEME: &str = "ukma://";

/// One addressable node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Uri {
    /// Tenant segment.
    pub tenant: String,
    /// Project segment.
    pub project: String,
    /// Remaining segments (`memory/<kind>/<id>`, `session/<id>`, ...).
    pub segments: Vec<String>,
}

impl Uri {
    /// The domain segment, when the URI is deep enough.
    pub fn domain(&self) -> Option<&str> {
        self.segments.first().map(String::as_str)
    }

    /// Extend the URI with one segment.
    pub fn child(&self, segment: &str) -> Uri {
        let mut segments = self.segments.clone();
        segments.push(segment.to_string());
        Uri {
            tenant: self.tenant.clone(),
            project: self.project.clone(),
            segments,
        }
    }
}

impl std::fmt::Display for Uri {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{SCHEME}{}/{}", self.tenant, self.project)?;
        for segment in &self.segments {
            write!(f, "/{segment}")?;
        }
        Ok(())
    }
}

/// Parse a `ukma://` URI.
pub fn parse(uri: &str) -> Result<Uri, GatewayError> {
    let rest = uri
        .strip_prefix(SCHEME)
        .ok_or_else(|| invalid(format!("a namespace URI must start with {SCHEME}")))?;
    let rest = rest.trim_end_matches('/');
    let mut parts = rest.split('/');
    let tenant = parts.next().unwrap_or_default();
    let project = parts.next().unwrap_or_default();
    if tenant.is_empty() || project.is_empty() {
        return Err(invalid(
            "a namespace URI needs a tenant and a project: ukma://<tenant>/<project>",
        ));
    }
    let segments: Vec<String> = parts
        .filter(|segment| !segment.is_empty())
        .map(str::to_string)
        .collect();
    Ok(Uri {
        tenant: tenant.to_string(),
        project: project.to_string(),
        segments,
    })
}

/// The record kinds a `memory` node exposes.
const MEMORY_KINDS: [MemoryKind; 4] = [
    MemoryKind::Working,
    MemoryKind::Episodic,
    MemoryKind::Semantic,
    MemoryKind::Procedural,
];

fn invalid(message: impl Into<String>) -> GatewayError {
    GatewayError::new("INVALID_ARGUMENT", message.into(), false)
}

fn cross_scope() -> GatewayError {
    GatewayError::new(
        "CROSS_SCOPE_DENIED",
        "a namespace can never widen the caller's tenant/project",
        false,
    )
}

/// Refuse a URI that names another tenant or project.
fn require_own_scope(uri: &Uri, tenant_id: &str, project_id: &str) -> Result<(), GatewayError> {
    if uri.tenant != tenant_id || uri.project != project_id {
        return Err(cross_scope());
    }
    Ok(())
}

fn parse_kind(token: &str) -> Result<MemoryKind, GatewayError> {
    MemoryKind::parse(token).ok_or_else(|| invalid(format!("unknown record kind `{token}`")))
}

/// List the children of a node.
pub fn ls(
    service: &Arc<MemoryService>,
    ctx: &ukma_contracts::RequestContext,
    uri: &str,
    limit: u32,
) -> Result<Value, GatewayError> {
    let uri = parse(uri)?;
    require_own_scope(&uri, &ctx.scope.tenant_id, &ctx.scope.project_id)?;
    let limit = limit.clamp(1, 200) as usize;
    let mut children: Vec<Value> = Vec::new();
    match (uri.domain(), uri.segments.len()) {
        (None, _) => {
            for domain in ["memory", "session"] {
                children.push(json!({
                    "uri": uri.child(domain).to_string(),
                    "name": domain,
                    "kind": "domain",
                }));
            }
        }
        (Some("memory"), 1) => {
            for kind in MEMORY_KINDS {
                children.push(json!({
                    "uri": uri.child(kind.as_str()).to_string(),
                    "name": kind.as_str(),
                    "kind": "record_kind",
                }));
            }
        }
        (Some("memory"), 2) => {
            let kind = parse_kind(&uri.segments[1])?;
            let page = service
                .list_memory(
                    ctx,
                    &ListMemoryQuery {
                        kinds: vec![kind],
                        page: PageRequest {
                            cursor: None,
                            limit: limit as u32,
                        },
                        tenant_wide: false,
                    },
                )
                .map_err(crate::error::from_domain)?;
            for item in page.items {
                children.push(json!({
                    "uri": uri.child(&item.reference.id).to_string(),
                    "name": item.reference.id,
                    "kind": "record",
                }));
            }
        }
        (Some("session"), 1) => {
            let page = service
                .session_list(
                    ctx,
                    &ListSessions {
                        state: None,
                        page: PageRequest {
                            cursor: None,
                            limit: limit as u32,
                        },
                    },
                )
                .map_err(crate::error::from_domain)?;
            for item in page.items {
                children.push(json!({
                    "uri": uri.child(&item.session_id).to_string(),
                    "name": item.session_id,
                    "kind": "session",
                }));
            }
        }
        (Some(other), _) if other != "memory" && other != "session" => {
            return Err(invalid(format!("unknown namespace domain `{other}`")));
        }
        _ => {}
    }
    Ok(json!({ "uri": uri.to_string(), "children": children }))
}

/// Walk a subtree breadth-first.
pub fn tree(
    service: &Arc<MemoryService>,
    ctx: &ukma_contracts::RequestContext,
    uri: &str,
    depth: u32,
) -> Result<Value, GatewayError> {
    let root = parse(uri)?;
    require_own_scope(&root, &ctx.scope.tenant_id, &ctx.scope.project_id)?;
    let depth = depth.clamp(1, 4);
    let mut entries: Vec<Value> = Vec::new();
    let mut frontier = vec![(root.clone(), 0u32)];
    while let Some((node, level)) = frontier.pop() {
        entries.push(json!({
            "uri": node.to_string(),
            "kind": if node.segments.is_empty() {
                "root"
            } else {
                "node"
            },
            "depth": level,
        }));
        if level >= depth {
            continue;
        }
        let listed = ls(service, ctx, &node.to_string(), 50)?;
        for child in listed["children"].as_array().cloned().unwrap_or_default() {
            if let Some(uri) = child["uri"].as_str() {
                frontier.push((parse(uri)?, level + 1));
            }
        }
    }
    entries.sort_by(|left, right| left["uri"].as_str().cmp(&right["uri"].as_str()));
    Ok(json!({ "uri": root.to_string(), "entries": entries }))
}

/// Describe one node.
///
/// **No-existence-leak rule (M9-S06-T6):** a `stat` never answers `exists: true`
/// for a node the caller cannot actually see. Containers (the root, `memory`,
/// `session`) always exist for an in-scope caller; a record or session node is
/// answered from the domain, so a missing one is a `NOT_FOUND` — never a silent
/// `exists: true`; and an unknown domain is an argument error, exactly like `ls`.
pub fn stat(
    service: &Arc<MemoryService>,
    ctx: &ukma_contracts::RequestContext,
    uri: &str,
) -> Result<Value, GatewayError> {
    let uri = parse(uri)?;
    require_own_scope(&uri, &ctx.scope.tenant_id, &ctx.scope.project_id)?;
    match (uri.domain(), uri.segments.len()) {
        (Some("memory"), 3) => {
            let kind = parse_kind(&uri.segments[1])?;
            let view = service
                .retrieve(
                    ctx,
                    &RetrieveMemory {
                        memory: Ref::new(&uri.segments[2], kind, ""),
                        detail: DetailLevel::Abstract,
                        max_tokens: 100_000,
                    },
                )
                .map_err(crate::error::from_domain)?;
            Ok(json!({
                "uri": uri.to_string(),
                "kind": "record",
                "exists": true,
                "record_kind": kind.as_str(),
                "etag": view.version,
                "token_count": view.token_count,
                "abstract": view.abstract_line,
                "freshness": view.freshness.map(|freshness| json!({
                    "total_entries": freshness.total_entries,
                    "sampled_entries": freshness.sampled_entries,
                    "pending_child_changes": freshness.pending_child_changes,
                })),
            }))
        }
        (Some("session"), 2) => {
            let view = service
                .session_get(
                    ctx,
                    &GetSession {
                        session_id: uri.segments[1].clone(),
                        include_turns: false,
                    },
                )
                .map_err(crate::error::from_domain)?;
            Ok(json!({
                "uri": uri.to_string(),
                "kind": "session",
                "exists": true,
                "state": view.state,
                "turn_count": view.turn_count,
                "etag": view.etag,
            }))
        }
        // The root, the `memory` node and a `memory/<kind>` node are real
        // containers for an in-scope caller (the 3-segment record path is the
        // arm above). A path deeper than a record is not addressable — a
        // record has no children — so it is refused rather than "exists".
        (None, _) => Ok(container(&uri)),
        (Some("memory"), _) => {
            if uri.segments.len() > 3 {
                return Err(invalid(
                    "a record is the deepest memory address; it has no children",
                ));
            }
            Ok(container(&uri))
        }
        (Some("session"), _) => {
            if uri.segments.len() > 2 {
                return Err(invalid(
                    "a session is the deepest session address; it has no children",
                ));
            }
            Ok(container(&uri))
        }
        // An unknown domain is refused, not "exists": claiming it would leak
        // that a path the namespace does not define was addressed.
        (Some(other), _) => Err(invalid(format!("unknown namespace domain `{other}`"))),
    }
}

fn container(uri: &Uri) -> Value {
    json!({
        "uri": uri.to_string(),
        "kind": "container",
        "exists": true,
    })
}

/// Search inside a subtree for a literal pattern.
pub fn grep(
    service: &Arc<MemoryService>,
    ctx: &ukma_contracts::RequestContext,
    uri: &str,
    pattern: &str,
    limit: u32,
) -> Result<Value, GatewayError> {
    let uri = parse(uri)?;
    require_own_scope(&uri, &ctx.scope.tenant_id, &ctx.scope.project_id)?;
    if pattern.trim().is_empty() {
        return Err(invalid("pattern must be non-empty"));
    }
    let limit = limit.clamp(1, 200) as usize;
    // Matching is per record: a `memory/<kind>` node greps that kind, the
    // `memory` node greps every kind.
    let kinds: Vec<MemoryKind> = match uri.segments.len() {
        1 => MEMORY_KINDS.to_vec(),
        2 => vec![parse_kind(&uri.segments[1])?],
        _ => return Err(invalid("grep needs a `memory` or `memory/<kind>` node")),
    };
    let mut matches: Vec<Value> = Vec::new();
    for kind in kinds {
        let page = service
            .list_memory(
                ctx,
                &ListMemoryQuery {
                    kinds: vec![kind],
                    page: PageRequest {
                        cursor: None,
                        limit: 200,
                    },
                    tenant_wide: false,
                },
            )
            .map_err(crate::error::from_domain)?;
        for item in page.items {
            let view = match service.retrieve(
                ctx,
                &RetrieveMemory {
                    memory: Ref::new(&item.reference.id, kind, &item.version),
                    detail: DetailLevel::Full,
                    max_tokens: 200_000,
                },
            ) {
                Ok(view) => view,
                // A record the caller may not read fully is skipped, not lied about.
                Err(_) => continue,
            };
            // Search everything a reader would see: the summary, the key facts
            // and the body. An episode keeps its substance in the facts, so
            // searching only the body would miss most records.
            let mut parts: Vec<String> = Vec::new();
            parts.push(view.summary.clone().unwrap_or_default());
            parts.extend(view.key_facts.clone());
            parts.push(view.content.clone().unwrap_or_default());
            let haystack = parts.join("\n");
            if let Some(position) = haystack.find(pattern) {
                let start = haystack[..position]
                    .rfind('\n')
                    .map_or(0, |index| index + 1);
                let end = haystack[position..]
                    .find('\n')
                    .map_or(haystack.len(), |index| position + index);
                matches.push(json!({
                    "uri": uri
                        .child(kind.as_str())
                        .child(&item.reference.id)
                        .to_string(),
                    "line": haystack[start..end].trim(),
                }));
                if matches.len() >= limit {
                    return Ok(json!({ "uri": uri.to_string(), "matches": matches }));
                }
            }
        }
    }
    Ok(json!({ "uri": uri.to_string(), "matches": matches }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_uri_parses_into_tenant_project_and_segments() {
        let uri = parse("ukma://acme/repo/memory/semantic/mem:1").expect("parses");
        assert_eq!(uri.tenant, "acme");
        assert_eq!(uri.project, "repo");
        assert_eq!(uri.segments, ["memory", "semantic", "mem:1"]);
        assert_eq!(uri.domain(), Some("memory"));
        assert_eq!(uri.to_string(), "ukma://acme/repo/memory/semantic/mem:1");
    }

    #[test]
    fn a_trailing_slash_is_the_same_node() {
        assert_eq!(
            parse("ukma://acme/repo/memory/").expect("parses"),
            parse("ukma://acme/repo/memory").expect("parses")
        );
    }

    #[test]
    fn a_uri_needs_a_scheme_tenant_and_project() {
        for bad in ["acme/repo", "ukma://", "ukma://acme", "ukma:///repo"] {
            assert!(parse(bad).is_err(), "{bad} must not parse");
        }
    }

    #[test]
    fn a_foreign_tenant_is_refused() {
        let uri = parse("ukma://other/repo/memory").expect("parses");
        let error = require_own_scope(&uri, "acme", "repo").expect_err("foreign");
        assert_eq!(error.code, "CROSS_SCOPE_DENIED");
    }

    #[test]
    fn an_unknown_kind_is_refused() {
        assert!(parse_kind("telepathic").is_err());
        assert_eq!(parse_kind("semantic").expect("known"), MemoryKind::Semantic);
    }
}
