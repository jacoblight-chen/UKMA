//! W-4.1 / W-4.4 — the LLM intent planner wired in as the **primary**
//! planner of the retrieval flow.
//!
//! The pure policy lives in `retrieval_engine::intent_planner` (the
//! model-backed primary, the three-state fail-closed contract, the query
//! cap) and `retrieval_engine::planner_input` (the three input-side
//! operations: `query_expansion`, `rewrite`, `dedup_turns`). This module is
//! the **wiring**: it shapes the raw query + conversation with the three
//! input-side operations, runs `plan()` (the LLM primary) against a
//! `PlannerLlm` port, maps the outcome onto the `TypedQuery` shape of
//! [`crate::retrieval::plan_retrieval`] (honouring its invariants), and on
//! fail-closed falls back to the `IntentExpander` clamp / baseline query.
//!
//! Honest boundary (publish the split, not just the value):
//! - the **fail-closed half** (model unavailable / error / parse-fail →
//!   baseline query) is fully deterministic and green without a model;
//! - the **planned half** (valid JSON → typed queries; 0-query → chit-chat
//!   → no retrieval) is green with a fixed-response model stub;
//! - the **live LLM** (a real model backend behind `PlannerLlm`) needs a
//!   model backend — a named deviation. The seam is [`PlannerLlm`].

use std::sync::Arc;

use retrieval_engine::intent_planner::{
    plan, PlannerContextType, PlannerLlm, PlannerOutcome, PlannerQuery, RECENT_MESSAGE_COUNT,
};
use retrieval_engine::planner_input::{dedup_turns, query_expansion, rewrite, Turn};

use crate::retrieval::{
    apply_context_type_policy, plan_retrieval, ContextType, IntentExpander, QueryPlan,
    ResolvedRetrievalTargets, SessionInfo, TypedQuery,
};

/// The LLM intent planner wired in as the **primary** planner of the
/// retrieval flow. It shapes the raw input with the three input-side
/// operations, runs `plan()` (the model-backed primary) against a
/// `PlannerLlm` port, maps the outcome onto `TypedQuery` (honouring
/// `plan_retrieval`'s invariants), and on fail-closed falls back to the
/// `IntentExpander` clamp / baseline query.
pub struct LlmRetrievalPlanner {
    llm: Arc<dyn PlannerLlm>,
}

/// The outcome of the primary planning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LlmPlan {
    /// The LLM planner produced queries to run (invariants 1–4 honoured).
    /// `expansion` is the candidate surface from `query_expansion` (the
    /// input-side op that expands the raw query).
    Retrieve {
        queries: Vec<TypedQuery>,
        reasoning: String,
        expansion: Vec<String>,
    },
    /// Chit-chat: the planner produced 0 queries — there is nothing to
    /// retrieve.
    ChitChat { reasoning: String },
    /// Fail-closed: the model was unavailable / errored / failed to parse.
    /// Falls back to the `IntentExpander` clamp, else the baseline query.
    Fallback { plan: QueryPlan },
}

impl LlmRetrievalPlanner {
    /// Build the primary planner over a `PlannerLlm` port (the seam: a real
    /// model backend in production, a fixed-response stub in tests).
    pub fn new(llm: Arc<dyn PlannerLlm>) -> Self {
        Self { llm }
    }

    /// Run the primary planning.
    ///
    /// `fallback` is the `IntentExpander` clamp, consulted **only on
    /// fail-closed** (the LLM primary never overrides a healthy clamp — the
    /// clamp is a fallback, not a second truth).
    pub fn plan(
        &self,
        query: &str,
        targets: &ResolvedRetrievalTargets,
        session: Option<&SessionInfo>,
        context_types: &[ContextType],
        target_abstract: &str,
        fallback: Option<&IntentExpander>,
    ) -> LlmPlan {
        // The three input-side operations shape the raw input: `rewrite`
        // normalises the query; `query_expansion` yields the candidate
        // surface (whose first element is the trimmed original);
        // `dedup_turns` de-duplicates the conversation that becomes
        // `recent_messages`.
        let normalized = rewrite(query);
        let expansion = query_expansion(&normalized);
        let original = expansion.first().cloned().unwrap_or(normalized);

        let summary = session
            .map(|s| s.latest_archive_overview.as_str())
            .unwrap_or("");

        let mut recent_owned: Vec<String> = session
            .map(|s| {
                let turns: Vec<Turn> = s
                    .current_messages
                    .iter()
                    .map(|(role, content)| Turn {
                        role: role.clone(),
                        content: content.clone(),
                    })
                    .collect();
                dedup_turns(&turns)
                    .into_iter()
                    .rev()
                    .take(RECENT_MESSAGE_COUNT)
                    .map(|t| t.content)
                    .collect()
            })
            .unwrap_or_default();
        // `rev().take(n)` yields the last n in reverse; restore forward order.
        recent_owned.reverse();
        let recent_refs: Vec<&str> = recent_owned.iter().map(String::as_str).collect();

        let outcome = plan(self.llm.as_ref(), &original, summary, &recent_refs);

        match outcome {
            PlannerOutcome::Planned(plan) if !plan.queries.is_empty() => {
                let mut queries: Vec<TypedQuery> = plan
                    .queries
                    .iter()
                    .map(|pq| to_typed(pq, targets))
                    .collect();
                // Invariant 3: the context-type policy (single → forced on
                // every query; several → an out-of-set context is set to
                // None). Invariant 1 (caller scope) is applied in `to_typed`.
                apply_context_type_policy(&mut queries, context_types);
                LlmPlan::Retrieve {
                    queries,
                    reasoning: plan.reasoning.clone(),
                    expansion,
                }
            }
            PlannerOutcome::Planned(plan) => LlmPlan::ChitChat {
                reasoning: plan.reasoning.clone(),
            },
            PlannerOutcome::FailClosed { .. } => {
                // Invariant 2: a planner failure falls back to the baseline
                // query (and the `IntentExpander` clamp, when present).
                let plan = plan_retrieval(
                    query,
                    targets,
                    session,
                    context_types,
                    target_abstract,
                    fallback,
                );
                LlmPlan::Fallback { plan }
            }
        }
    }
}

/// Map a planned query onto the `TypedQuery` shape, honouring invariant 1
/// (the caller scope is authoritative: `target_directories` is reset to the
/// resolved scope) and invariant 4 (the priority is the planner's, already
/// capped to 1..=5 and defaulted to 3 by `plan`).
fn to_typed(pq: &PlannerQuery, targets: &ResolvedRetrievalTargets) -> TypedQuery {
    TypedQuery {
        query: pq.query.clone(),
        context_type: pq.context_type.map(|ct| match ct {
            PlannerContextType::Memory => ContextType::Memory,
            PlannerContextType::Resource => ContextType::Resource,
            PlannerContextType::Skill => ContextType::Skill,
        }),
        intent: pq.intent.as_str().to_string(),
        priority: pq.priority as u32,
        target_directories: targets.target_directories.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn targets() -> ResolvedRetrievalTargets {
        ResolvedRetrievalTargets {
            target_directories: vec![
                "viking://user/u1".to_string(),
                "viking://resources".to_string(),
            ],
            first_explicit_directory: String::new(),
        }
    }

    /// A fixed-response model stub (the green seam in place of the live
    /// LLM, which is a named deviation).
    struct FixedLlm {
        available: bool,
        response: Option<String>,
    }

    impl PlannerLlm for FixedLlm {
        fn available(&self) -> bool {
            self.available
        }
        fn complete(&self, _summary: &str, _recent: &[&str]) -> Option<String> {
            self.response.clone()
        }
    }

    fn two_queries_json() -> String {
        r#"{"reasoning":"two","queries":[{"query":"alpha","context_type":"memory","intent":"recall","priority":2},{"query":"beta","context_type":"resource","intent":"lookup"}]}"#
            .to_string()
    }

    #[test]
    fn the_fail_closed_of_an_unavailable_model_falls_back_to_the_baseline() {
        let p = LlmRetrievalPlanner::new(Arc::new(FixedLlm {
            available: false,
            response: None,
        }));
        let out = p.plan("q", &targets(), None, &[], "", None);
        match out {
            LlmPlan::Fallback { plan } => {
                // The baseline query (priority 1) is present.
                assert!(plan
                    .queries
                    .iter()
                    .any(|q| q.priority == 1 && q.query == "q"));
            }
            other => panic!("expected Fallback, got {other:?}"),
        }
    }

    #[test]
    fn the_fail_closed_of_an_erroring_model_falls_back_to_the_baseline() {
        let p = LlmRetrievalPlanner::new(Arc::new(FixedLlm {
            available: true,
            response: None,
        }));
        let out = p.plan("q", &targets(), None, &[], "", None);
        assert!(matches!(out, LlmPlan::Fallback { .. }));
    }

    #[test]
    fn the_fail_closed_of_a_parse_failure_falls_back_to_the_baseline() {
        let p = LlmRetrievalPlanner::new(Arc::new(FixedLlm {
            available: true,
            response: Some("not json".to_string()),
        }));
        let out = p.plan("q", &targets(), None, &[], "", None);
        assert!(matches!(out, LlmPlan::Fallback { .. }));
    }

    #[test]
    fn a_planned_multi_query_yields_typed_queries_with_the_caller_scope() {
        let p = LlmRetrievalPlanner::new(Arc::new(FixedLlm {
            available: true,
            response: Some(two_queries_json()),
        }));
        let out = p.plan("q", &targets(), None, &[], "", None);
        match out {
            LlmPlan::Retrieve {
                queries,
                reasoning,
                expansion,
            } => {
                assert_eq!(reasoning, "two");
                assert_eq!(queries.len(), 2);
                // The input-side op: the candidate surface is the trimmed
                // original (+ the normalised form when distinct).
                assert_eq!(expansion, vec!["q".to_string()]);
                // Invariant 1: the caller scope is authoritative.
                assert!(queries
                    .iter()
                    .all(|q| q.target_directories == targets().target_directories));
                // The context types mapped from the planner.
                assert_eq!(queries[0].context_type, Some(ContextType::Memory));
                assert_eq!(queries[1].context_type, Some(ContextType::Resource));
                // The priorities carried (2, and the default 3 for the one
                // the model left absent).
                assert_eq!(queries[0].priority, 2);
                assert_eq!(queries[1].priority, 3);
            }
            other => panic!("expected Retrieve, got {other:?}"),
        }
    }

    #[test]
    fn a_zero_query_plan_is_chit_chat_and_retrieves_nothing() {
        let json = r#"{"reasoning":"hi","queries":[]}"#.to_string();
        let p = LlmRetrievalPlanner::new(Arc::new(FixedLlm {
            available: true,
            response: Some(json),
        }));
        let out = p.plan("q", &targets(), None, &[], "", None);
        assert!(matches!(out, LlmPlan::ChitChat { .. }));
    }

    #[test]
    fn a_single_context_type_is_forced_on_every_planned_query() {
        let p = LlmRetrievalPlanner::new(Arc::new(FixedLlm {
            available: true,
            response: Some(two_queries_json()),
        }));
        let out = p.plan("q", &targets(), None, &[ContextType::Skill], "", None);
        match out {
            LlmPlan::Retrieve { queries, .. } => {
                assert!(queries
                    .iter()
                    .all(|q| q.context_type == Some(ContextType::Skill)));
            }
            other => panic!("expected Retrieve, got {other:?}"),
        }
    }

    /// A spy model that records the `recent_messages` it was called with, so
    /// the test can assert the input-side op (`dedup_turns` + the last-5
    /// cap) shaped the planner input.
    struct SpyLlm {
        response: Option<String>,
        seen_recent: Mutex<Vec<String>>,
    }

    impl PlannerLlm for SpyLlm {
        fn available(&self) -> bool {
            true
        }
        fn complete(&self, _summary: &str, recent: &[&str]) -> Option<String> {
            *self.seen_recent.lock().unwrap() = recent.iter().map(|s| s.to_string()).collect();
            self.response.clone()
        }
    }

    #[test]
    fn the_input_side_operations_shape_the_planner_input() {
        let spy = Arc::new(SpyLlm {
            response: Some(r#"{"reasoning":"x","queries":[]}"#.to_string()),
            seen_recent: Mutex::new(Vec::new()),
        });
        let p = LlmRetrievalPlanner::new(spy.clone() as Arc<dyn PlannerLlm>);
        let session = SessionInfo {
            latest_archive_overview: String::new(),
            // An exact duplicate ("user","b") plus 6 distinct contents:
            // `dedup_turns` must drop the duplicate and the last-5 cap must
            // then shape the conversation.
            current_messages: vec![
                ("user".into(), "a".into()),
                ("assistant".into(), "a".into()),
                ("user".into(), "b".into()),
                ("user".into(), "b".into()),
                ("user".into(), "c".into()),
                ("user".into(), "d".into()),
                ("user".into(), "e".into()),
                ("user".into(), "f".into()),
            ],
        };
        let _ = p.plan("q", &targets(), Some(&session), &[], "", None);
        let seen = spy.seen_recent.lock().unwrap();
        // The de-duplicated stream is 7 turns; the last 5 (forward order)
        // are b, c, d, e, f.
        assert_eq!(seen.as_slice(), ["b", "c", "d", "e", "f"]);
    }
}
