//! LLM intent planner (W-4.1, §3.5): the model-backed primary that replaces the
//! best-effort [`IntentExpander`](crate) clamp as the planning source of truth.
//!
//! Contract (architecture §3.5 / A.3, IntentAnalyzer):
//! - **Input**: a compressed session summary (`<= [SUMMARY_MAX_CHARS]`) plus the
//!   last [RECENT_MESSAGE_COUNT] messages.
//! - **Output**: JSON `{reasoning, queries:[{query, context_type, intent,
//!   priority 1-5 (default 3)}]}`.
//! - **Ceiling**: [MAX_PLANNED_QUERIES]=3 (the code ceiling; the architecture
//!   doc's "0-5" is stale).
//! - **0 queries == chit-chat -> do not retrieve.**
//! - **Fail-closed**: a response that does not validate (or an unavailable /
//!   erroring model) returns the raw original query — it never fabricates a
//!   plan and never surfaces an error.
//!
//! The LLM call is a port ([`PlannerLlm`]); everything else is pure and
//! deterministic, so the three-state golden (multi-query / 0-query /
//! parse-fail -> raw) and the ceiling are testable without a model. The
//! existing `IntentExpander` clamp is left untouched and remains the fallback
//! for the caller.

use serde::{Deserialize, Serialize};

/// The code ceiling on planned queries (the architecture doc's "0-5" is stale;
/// the LLM planner caps at 3).
pub const MAX_PLANNED_QUERIES: usize = 3;
/// The compressed-summary budget, in characters.
pub const SUMMARY_MAX_CHARS: usize = 30_000;
/// How many recent messages the planner draws on.
pub const RECENT_MESSAGE_COUNT: usize = 5;
/// The priority a row gets when it omits one (1-5, default 3).
pub const DEFAULT_PRIORITY: u8 = 3;
/// The valid priority range.
pub const PRIORITY_MIN: u8 = 1;
pub const PRIORITY_MAX: u8 = 5;

/// The content-type scope a planned query targets (mirrors the wire tokens).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlannerContextType {
    Memory,
    Resource,
    Skill,
}

impl PlannerContextType {
    /// Wire token.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Memory => "memory",
            Self::Resource => "resource",
            Self::Skill => "skill",
        }
    }

    /// Parse a wire token; `None` for an unknown token.
    pub fn from_token(token: &str) -> Option<Self> {
        match token {
            "memory" => Some(Self::Memory),
            "resource" => Some(Self::Resource),
            "skill" => Some(Self::Skill),
            _ => None,
        }
    }
}

/// What a planned query wants (mirrors the wire intent tokens).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlannerIntent {
    /// A greeting / acknowledgement — nothing to look up.
    ChitChat,
    /// A question that wants semantically related memories.
    Recall,
    /// A request to follow a known procedure.
    Procedure,
    /// A request for one specific record by identifier.
    Lookup,
}

impl PlannerIntent {
    /// Wire token.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ChitChat => "chit_chat",
            Self::Recall => "recall",
            Self::Procedure => "procedure",
            Self::Lookup => "lookup",
        }
    }

    /// Parse a wire token; `None` for an unknown token.
    pub fn from_token(token: &str) -> Option<Self> {
        match token {
            "chit_chat" => Some(Self::ChitChat),
            "recall" => Some(Self::Recall),
            "procedure" => Some(Self::Procedure),
            "lookup" => Some(Self::Lookup),
            _ => None,
        }
    }
}

/// One planned typed query.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlannerQuery {
    /// The text to run.
    pub query: String,
    /// The content-type scope, when constrained.
    pub context_type: Option<PlannerContextType>,
    /// What the query wants.
    pub intent: PlannerIntent,
    /// 1-5, higher is more urgent.
    pub priority: u8,
}

/// A validated plan: `reasoning` plus the queries worth running.
///
/// An empty `queries` list means "chit-chat — do not retrieve".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlannerPlan {
    /// Why the plan looks the way it does.
    pub reasoning: String,
    /// The queries to run, most useful first. Empty == do not retrieve.
    pub queries: Vec<PlannerQuery>,
}

impl PlannerPlan {
    /// Whether this plan asks for no retrieval (chit-chat).
    pub fn is_empty(&self) -> bool {
        self.queries.is_empty()
    }
}

/// The outcome of planning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlannerOutcome {
    /// A validated plan; `queries` empty means "chit-chat, do not retrieve".
    Planned(PlannerPlan),
    /// Fail-closed: the model was unavailable / errored, or the response did not
    /// validate. The raw original query is returned — never a fabricated plan
    /// and never an error.
    FailClosed { original: String },
}

impl PlannerOutcome {
    /// OP-D3 (2026-12-31): no caller in this workspace (`scripts/audit/dead_public.py`).
    /// Kept as public surface — the validated-plan predicate alongside `is_heuristic`; removing it is an API-change
    /// decision, recorded in `docs/UKMA_L0-L5_Optimization_Plan.md`.
    /// Whether this is a validated plan.
    pub fn is_planned(&self) -> bool {
        matches!(self, Self::Planned(_))
    }

    /// Whether this is a fail-closed (raw) outcome.
    pub fn is_fail_closed(&self) -> bool {
        matches!(self, Self::FailClosed { .. })
    }

    /// Whether this outcome leads to a retrieval:
    /// - a plan with queries -> yes;
    /// - a chit-chat (empty) plan -> no;
    /// - fail-closed -> yes (the raw query is retrieved verbatim).
    pub fn requires_retrieval(&self) -> bool {
        match self {
            Self::Planned(plan) => !plan.is_empty(),
            Self::FailClosed { .. } => true,
        }
    }
}

/// Port: the LLM call. `None` from [`complete`](Self::complete) means the model
/// is unavailable / the transport / timeout / rate-limit errored — the caller
/// then fails closed to the raw query.
pub trait PlannerLlm: Send + Sync {
    /// Whether the model is usable right now.
    fn available(&self) -> bool;
    /// Produce the raw JSON response, or `None` on unavailable / error.
    fn complete(&self, summary: &str, recent_messages: &[&str]) -> Option<String>;
}

/// Plan a retrieval with the model, failing closed to the raw original query.
///
/// `original` is the caller's raw query; `summary` is the (possibly longer)
/// compressed session summary; `recent_messages` is the message history (the
/// last [RECENT_MESSAGE_COUNT] are used).
pub fn plan(
    llm: &dyn PlannerLlm,
    original: &str,
    summary: &str,
    recent_messages: &[&str],
) -> PlannerOutcome {
    if !llm.available() {
        return PlannerOutcome::FailClosed {
            original: original.to_string(),
        };
    }
    let capped_summary = cap_chars(summary, SUMMARY_MAX_CHARS);
    let recent = last_n(recent_messages, RECENT_MESSAGE_COUNT);
    let raw = match llm.complete(&capped_summary, &recent) {
        Some(raw) => raw,
        None => {
            return PlannerOutcome::FailClosed {
                original: original.to_string(),
            }
        }
    };
    match validate_response(&raw) {
        Some(plan) => PlannerOutcome::Planned(plan),
        None => PlannerOutcome::FailClosed {
            original: original.to_string(),
        },
    }
}

/// Turn the model's raw response into a validated plan, or `None` when it does
/// not validate (the caller then fails closed).
///
/// Validation is strict and fail-closed: a row with an empty query, an unknown
/// intent token, an out-of-range priority, or an unknown context-type token
/// invalidates the whole response (we never trust a partially malformed plan).
fn validate_response(raw: &str) -> Option<PlannerPlan> {
    let value: serde_json::Value = serde_json::from_str(raw).ok()?;
    let obj = value.as_object()?;
    let reasoning = obj
        .get("reasoning")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let rows = obj.get("queries")?.as_array()?;
    let mut queries: Vec<PlannerQuery> = Vec::new();
    for row in rows {
        let row = row.as_object()?;
        let query = row
            .get("query")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|q| !q.is_empty())?;
        let intent = row
            .get("intent")
            .and_then(|v| v.as_str())
            .and_then(PlannerIntent::from_token)?;
        let context_type = match row.get("context_type") {
            None | Some(serde_json::Value::Null) => None,
            Some(serde_json::Value::String(token)) => {
                Some(PlannerContextType::from_token(token.trim())?)
            }
            Some(_) => return None,
        };
        let priority = match row.get("priority") {
            None => DEFAULT_PRIORITY,
            Some(serde_json::Value::Number(n)) => {
                let p = n.as_u64()?;
                if p < PRIORITY_MIN as u64 || p > PRIORITY_MAX as u64 {
                    return None;
                }
                p as u8
            }
            Some(_) => return None,
        };
        queries.push(PlannerQuery {
            query: query.to_string(),
            context_type,
            intent,
            priority,
        });
    }
    // The ceiling (code bound; the architecture doc's "0-5" is stale).
    queries.truncate(MAX_PLANNED_QUERIES);
    // De-duplicate identical (query, intent) rows, keeping the higher priority.
    let mut deduped: Vec<PlannerQuery> = Vec::new();
    for query in queries {
        if let Some(existing) = deduped.iter_mut().find(|existing| {
            existing.query.eq_ignore_ascii_case(&query.query) && existing.intent == query.intent
        }) {
            existing.priority = existing.priority.max(query.priority);
        } else {
            deduped.push(query);
        }
    }
    Some(PlannerPlan {
        reasoning,
        queries: deduped,
    })
}

/// Truncate a string to at most `max` characters (char-boundary safe).
fn cap_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        s.chars().take(max).collect()
    }
}

/// The last `n` items (all of them when there are fewer).
fn last_n<'a>(items: &'a [&'a str], n: usize) -> Vec<&'a str> {
    if items.len() <= n {
        items.to_vec()
    } else {
        items[items.len() - n..].to_vec()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fixed-response model.
    struct FixedLlm {
        available: bool,
        response: Option<String>,
    }

    impl FixedLlm {
        fn ok(json: &str) -> Self {
            Self {
                available: true,
                response: Some(json.to_string()),
            }
        }
        fn unavailable() -> Self {
            Self {
                available: false,
                response: None,
            }
        }
        fn error() -> Self {
            Self {
                available: true,
                response: None,
            }
        }
    }

    impl PlannerLlm for FixedLlm {
        fn available(&self) -> bool {
            self.available
        }
        fn complete(&self, _summary: &str, _recent_messages: &[&str]) -> Option<String> {
            self.response.clone()
        }
    }

    #[test]
    fn multi_query_plan_is_validated() {
        let llm = FixedLlm::ok(
            r#"{"reasoning":"two looks","queries":[
                {"query":"deploy key","context_type":"memory","intent":"recall","priority":2},
                {"query":"ukma://tenant/project","intent":"lookup"}
            ]}"#,
        );
        let out = plan(&llm, "raw", "summary", &["m1", "m2"]);
        let retrieval = out.requires_retrieval();
        match out {
            PlannerOutcome::Planned(p) => {
                assert_eq!(p.queries.len(), 2);
                assert_eq!(p.queries[0].query, "deploy key");
                assert_eq!(p.queries[0].context_type, Some(PlannerContextType::Memory));
                assert_eq!(p.queries[0].priority, 2);
                // Omitted priority defaults to 3; omitted context_type is None.
                assert_eq!(p.queries[1].priority, DEFAULT_PRIORITY);
                assert_eq!(p.queries[1].context_type, None);
                assert!(retrieval);
            }
            other => panic!("expected Planned, got {other:?}"),
        }
    }

    #[test]
    fn the_ceiling_is_three() {
        let llm = FixedLlm::ok(
            r#"{"reasoning":"too many","queries":[
                {"query":"a","intent":"recall","priority":1},
                {"query":"b","intent":"recall","priority":2},
                {"query":"c","intent":"recall","priority":3},
                {"query":"d","intent":"recall","priority":4},
                {"query":"e","intent":"recall","priority":5}
            ]}"#,
        );
        let out = plan(&llm, "raw", "s", &[]);
        match out {
            PlannerOutcome::Planned(p) => {
                assert_eq!(p.queries.len(), MAX_PLANNED_QUERIES);
                assert_eq!(
                    p.queries
                        .iter()
                        .map(|q| q.query.as_str())
                        .collect::<Vec<_>>(),
                    vec!["a", "b", "c"]
                );
            }
            other => panic!("expected Planned, got {other:?}"),
        }
    }

    #[test]
    fn zero_queries_is_chit_chat_and_retrieves_nothing() {
        let llm = FixedLlm::ok(r#"{"reasoning":"just a greeting","queries":[]}"#);
        let out = plan(&llm, "raw", "s", &[]);
        let retrieval = out.requires_retrieval();
        match out {
            PlannerOutcome::Planned(p) => {
                assert!(p.is_empty());
                assert!(!retrieval);
            }
            other => panic!("expected Planned(empty), got {other:?}"),
        }
    }

    #[test]
    fn a_malformed_response_fails_closed_to_the_raw_query() {
        let llm = FixedLlm::ok("this is not json at all");
        let out = plan(&llm, "my raw query", "s", &[]);
        assert_eq!(
            out,
            PlannerOutcome::FailClosed {
                original: "my raw query".to_string()
            }
        );
        assert!(out.is_fail_closed());
        assert!(out.requires_retrieval());
    }

    #[test]
    fn a_row_with_an_unknown_intent_token_fails_the_whole_response() {
        let llm =
            FixedLlm::ok(r#"{"reasoning":"bad row","queries":[{"query":"ok","intent":"bogus"}]}"#);
        let out = plan(&llm, "raw", "s", &[]);
        assert!(out.is_fail_closed());
    }

    #[test]
    fn an_out_of_range_priority_fails_the_whole_response() {
        let llm = FixedLlm::ok(
            r#"{"reasoning":"bad prio","queries":[{"query":"x","intent":"recall","priority":9}]}"#,
        );
        let out = plan(&llm, "raw", "s", &[]);
        assert!(out.is_fail_closed());
    }

    #[test]
    fn an_unavailable_model_fails_closed() {
        let llm = FixedLlm::unavailable();
        let out = plan(&llm, "raw", "s", &[]);
        assert!(out.is_fail_closed());
    }

    #[test]
    fn a_transport_error_fails_closed() {
        let llm = FixedLlm::error();
        let out = plan(&llm, "raw", "s", &[]);
        assert!(out.is_fail_closed());
    }

    #[test]
    fn the_summary_is_capped_and_only_the_last_five_messages_are_used() {
        // The cap + trim are exercised directly on the helpers.
        let long = "x".repeat(SUMMARY_MAX_CHARS + 500);
        assert_eq!(
            cap_chars(&long, SUMMARY_MAX_CHARS).chars().count(),
            SUMMARY_MAX_CHARS
        );
        let short = "hello";
        assert_eq!(cap_chars(short, SUMMARY_MAX_CHARS), "hello");
        let many = ["m1", "m2", "m3", "m4", "m5", "m6", "m7"];
        assert_eq!(
            last_n(&many, RECENT_MESSAGE_COUNT),
            vec!["m3", "m4", "m5", "m6", "m7"]
        );
        let few = ["m1", "m2"];
        assert_eq!(last_n(&few, RECENT_MESSAGE_COUNT), vec!["m1", "m2"]);
    }
}
