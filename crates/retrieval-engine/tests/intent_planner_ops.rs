//! W-4.1 LLM intent planner: the three-state golden (multi-query / 0-query /
//! parse-fail -> raw) plus the code ceiling (3) and the fail-closed paths.
//!
//! The LLM is a port; a fixed-response double pins each state. The goldens are
//! exact so the contract (schema, ceiling, fail-closed-to-raw) is verified
//! without a model.

use retrieval_engine::intent_planner::{
    plan, PlannerContextType, PlannerIntent, PlannerLlm, PlannerOutcome, MAX_PLANNED_QUERIES,
};

/// A fixed-response model double.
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

/// State 1: a valid multi-query response is validated exactly.
#[test]
fn multi_query_state_is_validated_to_the_exact_plan() {
    let llm = FixedLlm::ok(
        r#"{"reasoning":"a recall plus a lookup","queries":[
            {"query":"where is the deploy key documented","context_type":"memory","intent":"recall","priority":2},
            {"query":"ukma://tenant/project","intent":"lookup","priority":5}
        ]}"#,
    );
    let out = plan(&llm, "raw", "summary", &["m1", "m2", "m3"]);
    let retrieval = out.requires_retrieval();
    match out {
        PlannerOutcome::Planned(p) => {
            assert_eq!(p.reasoning, "a recall plus a lookup");
            assert_eq!(p.queries.len(), 2);
            // Query 0: exact golden.
            assert_eq!(p.queries[0].query, "where is the deploy key documented");
            assert_eq!(p.queries[0].context_type, Some(PlannerContextType::Memory));
            assert_eq!(p.queries[0].intent, PlannerIntent::Recall);
            assert_eq!(p.queries[0].priority, 2);
            // Query 1: priority given; context_type omitted -> None.
            assert_eq!(p.queries[1].query, "ukma://tenant/project");
            assert_eq!(p.queries[1].context_type, None);
            assert_eq!(p.queries[1].intent, PlannerIntent::Lookup);
            assert_eq!(p.queries[1].priority, 5);
            assert!(retrieval);
        }
        other => panic!("expected Planned, got {other:?}"),
    }
}

/// A row that omits `priority` defaults to 3.
#[test]
fn an_omitted_priority_defaults_to_three() {
    let llm = FixedLlm::ok(
        r#"{"reasoning":"n","queries":[{"query":"x","context_type":"skill","intent":"procedure"}]}"#,
    );
    let out = plan(&llm, "raw", "s", &[]);
    match out {
        PlannerOutcome::Planned(p) => {
            assert_eq!(p.queries[0].priority, 3);
            assert_eq!(p.queries[0].context_type, Some(PlannerContextType::Skill));
            assert_eq!(p.queries[0].intent, PlannerIntent::Procedure);
        }
        other => panic!("expected Planned, got {other:?}"),
    }
}

/// State 2: 0 queries is chit-chat and retrieves nothing.
#[test]
fn zero_query_state_is_chit_chat_and_retrieves_nothing() {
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

/// The code ceiling is 3: a response with more rows is truncated to the first 3.
#[test]
fn the_ceiling_is_three_and_truncates_to_the_first_three() {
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

/// State 3: a response that does not validate fails closed to the raw query.
#[test]
fn a_malformed_response_fails_closed_to_the_raw_query() {
    let llm = FixedLlm::ok("definitely not json");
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

/// A row with an unknown intent token invalidates the whole response.
#[test]
fn an_unknown_intent_token_fails_the_whole_response() {
    let llm = FixedLlm::ok(r#"{"reasoning":"bad","queries":[{"query":"ok","intent":"bogus"}]}"#);
    assert!(plan(&llm, "raw", "s", &[]).is_fail_closed());
}

/// An out-of-range priority invalidates the whole response.
#[test]
fn an_out_of_range_priority_fails_the_whole_response() {
    let llm = FixedLlm::ok(
        r#"{"reasoning":"bad","queries":[{"query":"x","intent":"recall","priority":0}]}"#,
    );
    assert!(plan(&llm, "raw", "s", &[]).is_fail_closed());
}

/// An unavailable model fails closed.
#[test]
fn an_unavailable_model_fails_closed() {
    let llm = FixedLlm::unavailable();
    assert!(plan(&llm, "raw", "s", &[]).is_fail_closed());
}

/// A transport / timeout / rate-limit error fails closed.
#[test]
fn a_transport_error_fails_closed() {
    let llm = FixedLlm::error();
    assert!(plan(&llm, "raw", "s", &[]).is_fail_closed());
}

/// A `queries` that is not an array fails closed.
#[test]
fn a_non_array_queries_field_fails_closed() {
    let llm = FixedLlm::ok(r#"{"reasoning":"n","queries":"not-an-array"}"#);
    assert!(plan(&llm, "raw", "s", &[]).is_fail_closed());
}
