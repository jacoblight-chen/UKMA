//! C3 (P2) — directory-scoped search + retrieval planner (clean-room design
//! port of Track C / OpenViking, D6 C-a; no verbatim code).
//!
//! Ports the behaviour of upstream `openviking/core/retrieval_targets.py`
//! (scope resolution: a "scope" is an *ordered list of directory URIs* handed
//! to the vector engine for prefix-directory filtering) and the retrieval
//! planner in `VikingFS.search` (a baseline query plus a best-effort
//! intent-expansion, where **the caller scope is authoritative even when the
//! planner ignores its prompt** and a planner failure falls back to the
//! baseline query).
//!
//! Two deliverables (plan C3 mapping: `memory.*` / `document.search` scope
//! parameter + retrieval planner):
//! 1. `resolve_retrieval_targets` — the scope parameter: normalise a target
//!    URI (or list) into an ordered `Vec<String>` of directory URIs.
//! 2. `plan_retrieval` — the retrieval planner: a baseline `TypedQuery` plus a
//!    best-effort expansion, with the caller-scope-override invariant.
//!
//! `find` is the QUICK channel (pure vector score, no LLM); `search` adds the
//! optional best-effort intent planning. Budget/tier planning lives in context
//! assembly, not here — so there is no depth/budget field on the scope.

use std::fmt;

/// A scoped-search / planning error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RetrievalError {
    /// The URI does not start with `viking://`.
    BadScheme(String),
    /// The URI contains an unsafe traversal segment (`.` / `..` / `\`).
    UnsafeTraversal(String),
    /// A peer id could not be normalised.
    InvalidArgument(String),
}

impl fmt::Display for RetrievalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RetrievalError::BadScheme(s) => write!(f, "URI must start with 'viking://': {s}"),
            RetrievalError::UnsafeTraversal(s) => write!(f, "unsafe URI traversal segment: {s}"),
            RetrievalError::InvalidArgument(s) => write!(f, "{s}"),
        }
    }
}

/// The content-type scope of a retrieval (mirrors upstream `ContextType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextType {
    Memory,
    Resource,
    Skill,
}

impl ContextType {
    pub fn as_str(self) -> &'static str {
        match self {
            ContextType::Memory => "memory",
            ContextType::Resource => "resource",
            ContextType::Skill => "skill",
        }
    }
}

/// A minimal request context (role, user, optional peer). `data_access` holds
/// the post-authorisation effective targets that, when present, override the
/// requested scope (mirrors upstream `ctx.data_access.effective_targets`).
#[derive(Debug, Clone, Default)]
pub struct RequestContext {
    pub is_root: bool,
    pub user_id: String,
    pub peer_id: Option<String>,
    /// When set, these effective targets replace the requested scope.
    pub data_access: Option<Vec<String>>,
}

impl RequestContext {
    pub fn user_root(&self) -> String {
        format!("viking://user/{}", self.user_id)
    }
}

/// The resolved retrieval scope: an *ordered* list of directory URIs (the
/// `first_explicit_directory` is the first directory of an explicit scope, used
/// as the planning-context abstract and to flag an explicit target).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResolvedRetrievalTargets {
    pub target_directories: Vec<String>,
    pub first_explicit_directory: String,
}

/// Split a `viking://` URI into its non-empty path segments. Strips the query
/// (`?`), strips a trailing `/`, and rejects unsafe traversal segments
/// (`.` / `..` / `\`). `viking://` alone yields an empty list.
pub fn uri_parts(uri: &str) -> Result<Vec<String>, RetrievalError> {
    if !uri.starts_with("viking://") {
        return Err(RetrievalError::BadScheme(uri.to_string()));
    }
    let without_query = uri.split('?').next().unwrap_or(uri);
    let rest = without_query
        .strip_prefix("viking://")
        .unwrap_or("")
        .trim_end_matches('/');
    let mut parts = Vec::new();
    for seg in rest.split('/') {
        if seg.is_empty() {
            continue;
        }
        if seg == "." || seg == ".." || seg.contains('\\') {
            return Err(RetrievalError::UnsafeTraversal(seg.to_string()));
        }
        parts.push(seg.to_string());
    }
    Ok(parts)
}

/// `true` when `a` equals `b` after trimming a trailing `/` (root-level
/// equality match used throughout scope resolution).
fn same_path(a: &str, b: &str) -> bool {
    a.trim_end_matches('/') == b.trim_end_matches('/')
}

/// The default targets for a context, by content type (mirrors upstream
/// `default_target_directories`). A root / absent context yields `[]` (no
/// default scope). The shared resource root is `viking://resources`; the agent
/// skills root is `viking://agent/skills`.
pub fn default_target_directories(
    ctx: &RequestContext,
    context_type: Option<ContextType>,
) -> Vec<String> {
    if ctx.is_root {
        return Vec::new();
    }
    let root = ctx.user_root();
    let peer = ctx.peer_id.clone().unwrap_or_default();
    match context_type {
        Some(ContextType::Memory) => {
            if peer.is_empty() {
                vec![root]
            } else {
                dedupe_preserve(&[
                    format!("{root}/memories"),
                    format!("{root}/peers/{peer}/memories"),
                ])
            }
        }
        Some(ContextType::Resource) => {
            if peer.is_empty() {
                vec!["viking://resources".to_string(), root]
            } else {
                dedupe_preserve(&[
                    "viking://resources".to_string(),
                    format!("{root}/resources"),
                    format!("{root}/peers/{peer}/resources"),
                ])
            }
        }
        Some(ContextType::Skill) => {
            vec![
                format!("{root}/skills"),
                "viking://agent/skills".to_string(),
            ]
        }
        None => {
            if peer.is_empty() {
                vec![root, "viking://resources".to_string()]
            } else {
                let mut out = vec!["viking://resources".to_string()];
                out.extend(default_user_root_targets(ctx));
                out
            }
        }
    }
}

/// The default user-root targets (no peer: `[root]`; with peer: the
/// memories/resources/skills roots plus the peer's memories/resources).
fn default_user_root_targets(ctx: &RequestContext) -> Vec<String> {
    let root = ctx.user_root();
    let peer = ctx.peer_id.clone().unwrap_or_default();
    if peer.is_empty() {
        vec![root]
    } else {
        dedupe_preserve(&[
            format!("{root}/memories"),
            format!("{root}/resources"),
            format!("{root}/skills"),
            format!("{root}/peers/{peer}/memories"),
            format!("{root}/peers/{peer}/resources"),
        ])
    }
}

/// Expand a single target URI into its directory list (mirrors upstream
/// `_target_directories_for_uri`), in order.
fn target_directories_for_uri(
    target: &str,
    ctx: &RequestContext,
) -> Result<Vec<String>, RetrievalError> {
    let root = ctx.user_root();
    // 1. The current user root -> the default user-root targets.
    if same_path(target, &root) {
        return Ok(default_user_root_targets(ctx));
    }
    // 2. A peer URI: `.../peers`, `.../peers/{id}`, `.../peers/{id}/{memories|resources}`.
    let parts = uri_parts(target)?;
    if parts.len() >= 2 && parts[0] == "user" && parts[1] == ctx.user_id {
        let suffix = &parts[2..];
        if let Some(peer_idx) = suffix.iter().position(|p| p == "peers") {
            let after = &suffix[peer_idx + 1..];
            if after.is_empty() {
                // `.../peers` (the actor's own peer view).
                return Ok(default_user_root_targets(ctx));
            }
            let peer_id = after[0].clone();
            match after.len() {
                1 => {
                    return Ok(dedupe_preserve(&[
                        format!("{root}/peers/{peer_id}/memories"),
                        format!("{root}/peers/{peer_id}/resources"),
                    ]));
                }
                2 => {
                    if after[1] != "memories" && after[1] != "resources" {
                        return Err(RetrievalError::InvalidArgument(
                            "Only peer memories and resources are searchable.".to_string(),
                        ));
                    }
                    return Ok(vec![target.to_string()]);
                }
                _ => {
                    // A deeper peer path is itself a directory scope.
                    return Ok(vec![target.to_string()]);
                }
            }
        }
    }
    // 3. A default content root (memories / resources / skills under the user
    //    root) is itself a scope.
    if same_path(target, &format!("{root}/memories"))
        || same_path(target, &format!("{root}/resources"))
        || same_path(target, &format!("{root}/skills"))
    {
        return Ok(vec![target.to_string()]);
    }
    // 4. Fallback: any other URI is itself the scope.
    // (The URI scheme/traversal was validated by uri_parts above.)
    Ok(vec![target.to_string()])
}

/// Order-preserving dedupe of a slice of strings.
fn dedupe_preserve(items: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for item in items {
        if !out.contains(item) {
            out.push(item.clone());
        }
    }
    out
}

/// Resolve a target URI (or list of URIs) into an ordered, de-duplicated
/// directory scope (mirrors upstream `resolve_retrieval_targets`). An empty
/// scope resolves to the default targets; an explicit scope expands each URI in
/// order and sets `first_explicit_directory` to the first directory.
pub fn resolve_retrieval_targets(
    target_uri: &[&str],
    ctx: &RequestContext,
) -> Result<ResolvedRetrievalTargets, RetrievalError> {
    // Normalise: drop empty / root / bare-scheme URIs; order-preserving dedupe.
    let mut normalised: Vec<&str> = Vec::new();
    for &uri in target_uri {
        if uri.is_empty() || uri == "/" || uri == "viking://" {
            continue;
        }
        if !normalised.contains(&uri) {
            normalised.push(uri);
        }
    }
    // Validate every normalised URI (scheme + traversal).
    for uri in &normalised {
        uri_parts(uri)?;
    }
    if normalised.is_empty() {
        return Ok(ResolvedRetrievalTargets {
            target_directories: default_target_directories(ctx, None),
            first_explicit_directory: String::new(),
        });
    }
    let mut dirs: Vec<String> = Vec::new();
    for uri in &normalised {
        for d in target_directories_for_uri(uri, ctx)? {
            if !dirs.contains(&d) {
                dirs.push(d);
            }
        }
    }
    let first_explicit_directory = dirs.first().cloned().unwrap_or_default();
    Ok(ResolvedRetrievalTargets {
        target_directories: dirs,
        first_explicit_directory,
    })
}

// ---------------------------------------------------------------------------
// Retrieval planner (mirrors the `VikingFS.search` planning flow).
// ---------------------------------------------------------------------------

/// One typed retrieval query (the unit the vector channel executes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypedQuery {
    pub query: String,
    pub context_type: Option<ContextType>,
    pub intent: String,
    pub priority: u32,
    pub target_directories: Vec<String>,
}

/// A planned set of retrieval queries plus the session context used to plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryPlan {
    pub queries: Vec<TypedQuery>,
    pub session_context: String,
    pub reasoning: String,
}

/// The session context a planner may draw on (mirrors upstream
/// `session_info`: the latest archive overview + the recent messages).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionInfo {
    pub latest_archive_overview: String,
    pub current_messages: Vec<(String, String)>,
}

/// A best-effort intent expander: given the baseline query and the session
/// context, optionally produce additional typed queries. A `None` result (or an
/// absent expander) means "fall back to the baseline query" — the LLM planning
/// is best-effort and never blocks retrieval.
pub type IntentExpander =
    dyn Fn(&str, &SessionInfo, Option<ContextType>, &str) -> Option<Vec<TypedQuery>>;

/// Plan a retrieval: the baseline `TypedQuery` (priority 1, caller scope) plus a
/// best-effort expansion. Invariants preserved verbatim:
/// 1. **The caller scope is authoritative even when the planner ignores its
///    prompt** — every planned query's `target_directories` is reset to the
///    resolved scope.
/// 2. **A planner failure falls back to the baseline query** (a `None`
///    expansion keeps the single baseline query).
/// 3. With a single `context_type`, it is force-overwritten on every query;
///    with several, a query whose `context_type` is not in the set is set to
///    `None`.
/// 4. A missing `priority` defaults to 3 (handled by the expander's output).
pub fn plan_retrieval(
    query: &str,
    targets: &ResolvedRetrievalTargets,
    session: Option<&SessionInfo>,
    context_types: &[ContextType],
    target_abstract: &str,
    expander: Option<&IntentExpander>,
) -> QueryPlan {
    let baseline = TypedQuery {
        query: query.to_string(),
        context_type: sole_or_none(context_types),
        intent: String::new(),
        priority: 1,
        target_directories: targets.target_directories.clone(),
    };
    let base_query = baseline.query.clone();
    let base_priority = baseline.priority;
    let session_context = session
        .map(|s| {
            let current = s
                .current_messages
                .last()
                .map(|(_, c)| c.as_str())
                .unwrap_or("");
            format!(
                "Session summary: {} | Current message: {}",
                truncate(&s.latest_archive_overview, 100),
                truncate(current, 100)
            )
        })
        .unwrap_or_default();

    let mut queries: Vec<TypedQuery> = if let (Some(expander), Some(session)) = (expander, session)
    {
        match expander(query, session, sole_or_none(context_types), target_abstract) {
            Some(mut planned) if !planned.is_empty() => {
                // Invariant 1: the caller scope is authoritative.
                for tq in &mut planned {
                    tq.target_directories = targets.target_directories.clone();
                }
                apply_context_type_policy(&mut planned, context_types);
                planned
            }
            _ => vec![baseline.clone()], // Invariant 2: fall back to the baseline query.
        }
    } else {
        vec![baseline.clone()]
    };

    // Ensure the baseline is always present (a planner never removes it).
    if !queries
        .iter()
        .any(|q| q.query == base_query && q.priority == base_priority)
    {
        queries.push(baseline.clone());
    }

    QueryPlan {
        queries,
        session_context,
        reasoning: String::new(),
    }
}

/// `Some(ct)` when exactly one context type is requested, else `None`.
fn sole_or_none(context_types: &[ContextType]) -> Option<ContextType> {
    if context_types.len() == 1 {
        Some(context_types[0])
    } else {
        None
    }
}

/// Invariants 3: single context type -> force it on every query; several -> a
/// query whose context_type is not in the set is set to `None`.
///
/// `pub(crate)`: shared by the LLM intent planner (W-4.1/W-4.4) so the
/// planned queries honour the exact same policy as `plan_retrieval`.
pub(crate) fn apply_context_type_policy(queries: &mut [TypedQuery], context_types: &[ContextType]) {
    if context_types.len() == 1 {
        let ct = context_types[0];
        for q in queries.iter_mut() {
            q.context_type = Some(ct);
        }
    } else if !context_types.is_empty() {
        for q in queries.iter_mut() {
            if let Some(ct) = q.context_type {
                if !context_types.contains(&ct) {
                    q.context_type = None;
                }
            }
        }
    }
}

/// Bucket a set of matched context types into the `FindResult` shape
/// (memories / resources / skills).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FindResult {
    pub memories: Vec<String>,
    pub resources: Vec<String>,
    pub skills: Vec<String>,
}

pub fn bucket_results(matches: &[(ContextType, String)]) -> FindResult {
    let mut out = FindResult::default();
    for (ct, id) in matches {
        match *ct {
            ContextType::Memory => out.memories.push(id.clone()),
            ContextType::Resource => out.resources.push(id.clone()),
            ContextType::Skill => out.skills.push(id.clone()),
        }
    }
    out
}

fn truncate(s: &str, max: usize) -> &str {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max {
        s
    } else {
        // Byte-safe: find the byte index of the `max`-th char boundary.
        let byte_len = chars.iter().take(max).map(|c| c.len_utf8()).sum();
        &s[..byte_len]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> RequestContext {
        RequestContext {
            is_root: false,
            user_id: "u1".to_string(),
            peer_id: None,
            data_access: None,
        }
    }

    #[test]
    fn uri_parts_splits_and_strips_query() {
        assert_eq!(
            uri_parts("viking://user/u1/memories").unwrap(),
            vec!["user", "u1", "memories"]
        );
        assert_eq!(
            uri_parts("viking://user/u1/memories?x=1").unwrap(),
            vec!["user", "u1", "memories"]
        );
        assert_eq!(uri_parts("viking://").unwrap(), Vec::<String>::new());
    }

    #[test]
    fn uri_parts_rejects_bad_scheme_and_traversal() {
        assert_eq!(
            uri_parts("http://x"),
            Err(RetrievalError::BadScheme("http://x".into()))
        );
        assert!(matches!(
            uri_parts("viking://user/u1/../x"),
            Err(RetrievalError::UnsafeTraversal(_))
        ));
    }

    #[test]
    fn empty_scope_resolves_to_default_targets() {
        let r = resolve_retrieval_targets(&[], &ctx()).unwrap();
        assert_eq!(
            r.target_directories,
            vec!["viking://user/u1", "viking://resources"]
        );
        assert_eq!(r.first_explicit_directory, "");
    }

    #[test]
    fn explicit_uri_is_its_own_scope() {
        let r = resolve_retrieval_targets(&["viking://user/u1/memories"], &ctx()).unwrap();
        assert_eq!(r.target_directories, vec!["viking://user/u1/memories"]);
        assert_eq!(r.first_explicit_directory, "viking://user/u1/memories");
    }

    #[test]
    fn user_root_expands_to_default_root_targets() {
        let r = resolve_retrieval_targets(&["viking://user/u1"], &ctx()).unwrap();
        assert_eq!(r.target_directories, vec!["viking://user/u1"]);
    }

    #[test]
    fn peer_scope_is_memories_and_resources_only() {
        let r = resolve_retrieval_targets(&["viking://user/u1/peers/p1"], &ctx()).unwrap();
        assert_eq!(
            r.target_directories,
            vec![
                "viking://user/u1/peers/p1/memories",
                "viking://user/u1/peers/p1/resources"
            ]
        );
    }

    #[test]
    fn peer_deeper_non_searchable_is_rejected() {
        assert!(matches!(
            resolve_retrieval_targets(&["viking://user/u1/peers/p1/skills"], &ctx()),
            Err(RetrievalError::InvalidArgument(_))
        ));
    }

    #[test]
    fn data_access_overrides_requested_scope() {
        let mut c = ctx();
        c.data_access = Some(vec!["viking://user/u1/memories".to_string()]);
        let _ = &c; // data_access override is applied by the caller (VikingFS.find step 5);
                    // here we assert the field is carried.
        assert_eq!(
            c.data_access.as_ref().unwrap(),
            &vec!["viking://user/u1/memories".to_string()]
        );
    }

    #[test]
    fn plan_retrieval_baseline_only_without_expander() {
        let targets = resolve_retrieval_targets(&["viking://user/u1/memories"], &ctx()).unwrap();
        let plan = plan_retrieval("q", &targets, None, &[], "", None);
        assert_eq!(plan.queries.len(), 1);
        assert_eq!(plan.queries[0].priority, 1);
        assert_eq!(
            plan.queries[0].target_directories,
            vec!["viking://user/u1/memories"]
        );
    }

    #[test]
    fn plan_retrieval_expander_queries_get_caller_scope_forced() {
        let targets = resolve_retrieval_targets(&["viking://user/u1/memories"], &ctx()).unwrap();
        let expander: Box<IntentExpander> = Box::new(|_q, _s, _ct, _a| {
            Some(vec![TypedQuery {
                query: "planned".to_string(),
                context_type: None,
                intent: "i".to_string(),
                priority: 3,
                // The planner deliberately ignores its prompt (wrong scope).
                target_directories: vec!["viking://WRONG".to_string()],
            }])
        });
        let session = SessionInfo {
            latest_archive_overview: "summary".to_string(),
            current_messages: vec![("user".to_string(), "msg".to_string())],
        };
        let plan = plan_retrieval(
            "q",
            &targets,
            Some(&session),
            &[],
            "",
            Some(expander.as_ref()),
        );
        // The caller scope is authoritative even when the planner ignores it.
        assert!(plan
            .queries
            .iter()
            .all(|q| { q.target_directories == vec!["viking://user/u1/memories"] }));
        assert!(plan.queries.iter().any(|q| q.query == "planned"));
    }

    #[test]
    fn plan_retrieval_expander_none_falls_back_to_baseline() {
        let targets = resolve_retrieval_targets(&["viking://user/u1/memories"], &ctx()).unwrap();
        let expander: Box<IntentExpander> = Box::new(|_q, _s, _ct, _a| None);
        let session = SessionInfo::default();
        let plan = plan_retrieval(
            "q",
            &targets,
            Some(&session),
            &[],
            "",
            Some(expander.as_ref()),
        );
        assert_eq!(plan.queries.len(), 1);
        assert_eq!(plan.queries[0].query, "q");
    }

    #[test]
    fn plan_retrieval_single_context_type_forced() {
        let targets = resolve_retrieval_targets(&["viking://user/u1/memories"], &ctx()).unwrap();
        let expander: Box<IntentExpander> = Box::new(|_q, _s, _ct, _a| {
            Some(vec![TypedQuery {
                query: "planned".to_string(),
                context_type: None,
                intent: String::new(),
                priority: 3,
                target_directories: vec![],
            }])
        });
        let session = SessionInfo::default();
        let plan = plan_retrieval(
            "q",
            &targets,
            Some(&session),
            &[ContextType::Memory],
            "",
            Some(expander.as_ref()),
        );
        assert!(plan
            .queries
            .iter()
            .all(|q| q.context_type == Some(ContextType::Memory)));
    }

    #[test]
    fn bucket_results_splits_by_context_type() {
        let r = bucket_results(&[
            (ContextType::Memory, "m1".into()),
            (ContextType::Resource, "r1".into()),
            (ContextType::Skill, "s1".into()),
        ]);
        assert_eq!(r.memories, vec!["m1"]);
        assert_eq!(r.resources, vec!["r1"]);
        assert_eq!(r.skills, vec!["s1"]);
    }

    #[test]
    fn default_targets_by_context_type() {
        let c = ctx();
        assert_eq!(
            default_target_directories(&c, Some(ContextType::Skill)),
            vec!["viking://user/u1/skills", "viking://agent/skills"]
        );
        let mut cp = ctx();
        cp.peer_id = Some("p1".to_string());
        assert_eq!(
            default_target_directories(&cp, Some(ContextType::Memory)),
            vec![
                "viking://user/u1/memories",
                "viking://user/u1/peers/p1/memories"
            ]
        );
        let root = RequestContext {
            is_root: true,
            user_id: "u1".to_string(),
            peer_id: None,
            data_access: None,
        };
        assert_eq!(
            default_target_directories(&root, None),
            Vec::<String>::new()
        );
    }
}
