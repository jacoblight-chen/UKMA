//! LLM-backed query planning (M9-S10-T7, ADR-065/ADR-071).
//!
//! `QueryPlanner` is a port owned by `memory-domain` whose default is the
//! deterministic `HeuristicPlanner`. This crate — the only place an LLM touches
//! memory — installs the model-backed planner, `LlmPlanner`, and enforces the
//! contract the domain's docs state: **a plan is never worth an error**.
//!
//! The fail-safe rule, applied on every path:
//! - the provider reports unavailable → the heuristic plan;
//! - the model call errors (transport, timeout, rate limit) → the heuristic plan;
//! - the model answers but its JSON does not validate → the heuristic plan.
//!
//! In none of these cases is an error surfaced to the caller: retrieval must
//! degrade to the deterministic plan, not fail. A model plan is used only when
//! it parses to a valid intent and a set of valid, bounded queries.

use std::sync::Arc;

use intelligence_core::llm_provider::{ChatMessage, LlmProvider};
use memory_domain::query_plan::{
    HeuristicPlanner, Intent, PlannedQuery, QueryKind, QueryPlan, QueryPlanner, MAX_PLANNED_QUERIES,
};

/// System prompt: ask the model to classify intent and emit the queries worth
/// running, as JSON. The grammar mirrors the wire `QueryPlan` exactly.
const PLANNER_PROMPT: &str = "You plan memory retrieval for a single user request. \
Classify the intent as one of: chit_chat, recall, procedure, lookup. \
Then list the queries worth running, each with a channel (keyword, semantic, \
identifier), the exact text to run, and a weight in (0, 1]. \
If the request needs no memory lookup, return an empty query list. \
Answer with ONLY a JSON object: \
{\"intent\": \"<intent>\", \"queries\": [{\"kind\": \"<channel>\", \"text\": \"<text>\", \"weight\": <weight>}]}";

/// A query planner that asks a model, and falls back to the heuristic planner
/// whenever the model cannot produce a usable plan.
pub struct LlmPlanner {
    llm: Arc<dyn LlmProvider>,
    fallback: HeuristicPlanner,
}

impl LlmPlanner {
    /// Build around a provider; the fallback is always the deterministic plan.
    pub fn new(llm: Arc<dyn LlmProvider>) -> Self {
        Self {
            llm,
            fallback: HeuristicPlanner::new(),
        }
    }

    /// OP-D3 (2026-12-31): no caller in this workspace (`scripts/audit/dead_public.py`).
    /// Kept as public surface — a test-shaped planner constructor (its own doc says "tests"); removing it is an API-change
    /// decision, recorded in `docs/UKMA_L0-L5_Optimization_Plan.md`.
    /// Build around a provider with an explicit fallback (tests).
    pub fn with_fallback(llm: Arc<dyn LlmProvider>, fallback: HeuristicPlanner) -> Self {
        Self { llm, fallback }
    }

    /// Whether the model is usable right now. `false` means every `plan` call
    /// will use the heuristic (never an error).
    pub fn model_available(&self) -> bool {
        self.llm.available()
    }

    /// Turn the model's raw text into a validated plan, or `None` when the
    /// response does not validate (the caller then falls back).
    fn parse_model_plan(raw: &str) -> Option<QueryPlan> {
        let value: serde_json::Value = serde_json::from_str(raw).ok()?;
        let intent = parse_intent(value.get("intent")?.as_str()?)?;
        let queries_value = value.get("queries")?.as_array()?;
        let mut queries: Vec<PlannedQuery> = Vec::new();
        for element in queries_value {
            let kind = parse_kind(element.get("kind")?.as_str()?)?;
            let text = element.get("text")?.as_str()?.trim();
            if text.is_empty() {
                continue;
            }
            let weight = element.get("weight")?.as_f64()?;
            // A weight outside (0, 1] is a malformed row: drop it, and if every
            // row is malformed the whole response is unusable.
            if !(0.0 < weight && weight <= 1.0) {
                continue;
            }
            queries.push(PlannedQuery {
                kind,
                text: text.to_string(),
                weight,
            });
        }
        queries.truncate(MAX_PLANNED_QUERIES);
        // De-duplicate identical texts, keeping the higher weight (the domain
        // merge would do this anyway; doing it here keeps the plan honest).
        let mut deduped: Vec<PlannedQuery> = Vec::new();
        for query in queries {
            if let Some(existing) = deduped
                .iter_mut()
                .find(|existing| existing.text.eq_ignore_ascii_case(&query.text))
            {
                existing.weight = existing.weight.max(query.weight);
            } else {
                deduped.push(query);
            }
        }
        if deduped.is_empty() && !queries_value.is_empty() {
            // The model asked for queries but none validated: treat the whole
            // response as unusable rather than silently returning a skip.
            return None;
        }
        Some(QueryPlan {
            intent,
            queries: deduped,
            skipped_reason: None,
        })
    }
}

fn parse_intent(token: &str) -> Option<Intent> {
    match token {
        "chit_chat" => Some(Intent::ChitChat),
        "recall" => Some(Intent::Recall),
        "procedure" => Some(Intent::Procedure),
        "lookup" => Some(Intent::Lookup),
        _ => None,
    }
}

fn parse_kind(token: &str) -> Option<QueryKind> {
    match token {
        "keyword" => Some(QueryKind::Keyword),
        "semantic" => Some(QueryKind::Semantic),
        "identifier" => Some(QueryKind::Identifier),
        _ => None,
    }
}

impl QueryPlanner for LlmPlanner {
    fn plan(&self, text: &str) -> QueryPlan {
        // The model is never worth an error: unavailable, transport failure, or
        // an unusable answer all fall back to the deterministic plan.
        if !self.llm.available() {
            return self.fallback.plan(text);
        }
        let messages = [ChatMessage::system(PLANNER_PROMPT), ChatMessage::user(text)];
        let response = match self.llm.chat(&messages, &[], Some(256), Some(0.0)) {
            Ok(response) => response,
            Err(_) => return self.fallback.plan(text),
        };
        match Self::parse_model_plan(&response.content) {
            Some(plan) => {
                if plan.queries.is_empty() {
                    QueryPlan::skip(
                        plan.intent,
                        "the model judged no retrieval worthwhile for this request",
                    )
                } else {
                    plan
                }
            }
            None => self.fallback.plan(text),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use intelligence_core::llm_provider::{ChatResponse, LlmError};
    use std::sync::{Mutex, Once};

    /// A scripted provider: a fixed answer, or an error, or "unavailable".
    #[derive(Debug, Clone)]
    struct ScriptLlm {
        mode: Mode,
        answer: String,
        calls: Arc<Mutex<Vec<String>>>,
    }

    #[derive(Debug, Clone, PartialEq)]
    enum Mode {
        Available,
        Unavailable,
        Transport,
    }

    impl ScriptLlm {
        fn available(answer: &str) -> Self {
            Self::with(Mode::Available, answer)
        }
        fn unavailable() -> Self {
            Self::with(Mode::Unavailable, "")
        }
        fn transport() -> Self {
            Self::with(Mode::Transport, "")
        }
        fn with(mode: Mode, answer: &str) -> Self {
            static INIT: Once = Once::new();
            INIT.call_once(|| {});
            Self {
                mode,
                answer: answer.to_string(),
                calls: Arc::new(Mutex::new(Vec::new())),
            }
        }
    }

    impl LlmProvider for ScriptLlm {
        fn chat(
            &self,
            messages: &[ChatMessage],
            _tools: &[intelligence_core::llm_provider::ToolDefinition],
            _max_tokens: Option<u32>,
            _temperature: Option<f32>,
        ) -> intelligence_core::llm_provider::LlmResult<ChatResponse> {
            self.calls.lock().unwrap().push(
                messages
                    .last()
                    .map(|m| m.content.clone())
                    .unwrap_or_default(),
            );
            match self.mode {
                Mode::Transport => Err(LlmError::Transport {
                    reason: "simulated outage".into(),
                }),
                Mode::Available => Ok(ChatResponse {
                    content: self.answer.clone(),
                    tool_calls: Vec::new(),
                    prompt_tokens: None,
                    completion_tokens: None,
                }),
                Mode::Unavailable => Err(LlmError::Unavailable {
                    reason: "simulated".into(),
                }),
            }
        }
        fn available(&self) -> bool {
            self.mode == Mode::Available
        }
        fn id(&self) -> &str {
            "script"
        }
    }

    #[test]
    fn an_unavailable_model_falls_back_to_the_heuristic() {
        let planner = LlmPlanner::new(Arc::new(ScriptLlm::unavailable()));
        let plan = planner.plan("where is the deploy key documented");
        let heuristic = HeuristicPlanner::new().plan("where is the deploy key documented");
        assert_eq!(plan, heuristic);
    }

    #[test]
    fn a_transport_error_falls_back_to_the_heuristic() {
        let planner = LlmPlanner::new(Arc::new(ScriptLlm::transport()));
        let plan = planner.plan("how do i rotate the signing key");
        let heuristic = HeuristicPlanner::new().plan("how do i rotate the signing key");
        assert_eq!(plan, heuristic);
    }

    #[test]
    fn a_valid_model_answer_is_used() {
        let answer = r#"{"intent":"recall","queries":[{"kind":"semantic","text":"the deploy key","weight":1.0},{"kind":"keyword","text":"deploy key","weight":0.7}]}"#;
        let planner = LlmPlanner::new(Arc::new(ScriptLlm::available(answer)));
        let plan = planner.plan("where is the deploy key documented");
        assert_eq!(plan.intent, Intent::Recall);
        assert_eq!(plan.queries.len(), 2);
        assert_eq!(plan.queries[0].text, "the deploy key");
    }

    #[test]
    fn a_malformed_model_answer_falls_back() {
        // No "queries" array at all.
        let planner = LlmPlanner::new(Arc::new(ScriptLlm::available(r#"{"intent":"recall"}"#)));
        let plan = planner.plan("where is the deploy key documented");
        let heuristic = HeuristicPlanner::new().plan("where is the deploy key documented");
        assert_eq!(plan, heuristic);
    }

    #[test]
    fn an_invalid_intent_falls_back() {
        let planner = LlmPlanner::new(Arc::new(ScriptLlm::available(
            r#"{"intent":"unknown","queries":[]}"#,
        )));
        let plan = planner.plan("where is the deploy key documented");
        let heuristic = HeuristicPlanner::new().plan("where is the deploy key documented");
        assert_eq!(plan, heuristic);
    }

    #[test]
    fn an_out_of_range_weight_is_dropped_and_a_all_invalid_row_falls_back() {
        // One row with weight 0 (invalid) and one valid row: the valid row is
        // kept, so the plan is used.
        let mixed = r#"{"intent":"recall","queries":[{"kind":"semantic","text":"deploy key","weight":0.0},{"kind":"keyword","text":"key","weight":0.5}]}"#;
        let planner = LlmPlanner::new(Arc::new(ScriptLlm::available(mixed)));
        let plan = planner.plan("where is the deploy key documented");
        assert_eq!(plan.queries.len(), 1);
        assert_eq!(plan.queries[0].text, "key");

        // Every row invalid (weight 0): the whole answer is unusable → fallback.
        let all_bad = r#"{"intent":"recall","queries":[{"kind":"semantic","text":"deploy key","weight":0.0}]}"#;
        let planner = LlmPlanner::new(Arc::new(ScriptLlm::available(all_bad)));
        let plan = planner.plan("where is the deploy key documented");
        let heuristic = HeuristicPlanner::new().plan("where is the deploy key documented");
        assert_eq!(plan, heuristic);
    }

    #[test]
    fn the_model_can_skip_retrieval() {
        let answer = r#"{"intent":"chit_chat","queries":[]}"#;
        let planner = LlmPlanner::new(Arc::new(ScriptLlm::available(answer)));
        let plan = planner.plan("hi");
        assert_eq!(plan.intent, Intent::ChitChat);
        assert!(plan.is_empty());
        assert!(plan.skipped_reason.is_some());
    }

    #[test]
    fn model_queries_are_capped_at_the_ceiling() {
        // Five rows; the ceiling is MAX_PLANNED_QUERIES.
        let answer = r#"{"intent":"recall","queries":[
            {"kind":"keyword","text":"a","weight":0.9},
            {"kind":"keyword","text":"b","weight":0.9},
            {"kind":"keyword","text":"c","weight":0.9},
            {"kind":"keyword","text":"d","weight":0.9},
            {"kind":"keyword","text":"e","weight":0.9}
        ]}"#;
        let planner = LlmPlanner::new(Arc::new(ScriptLlm::available(answer)));
        let plan = planner.plan("a b c d e");
        assert!(plan.queries.len() <= MAX_PLANNED_QUERIES);
    }
}
