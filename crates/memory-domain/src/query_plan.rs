//! Query planning (ADR-071, S10): intent → 0..N typed queries.
//!
//! A single free-text string is the wrong input for a memory system: "hi" should
//! not embed anything, "where is the deploy key documented" wants a semantic
//! query, and `ukma://tenant/project` wants an identifier lookup. The planner
//! turns one string into the queries worth running, and — importantly — can
//! return *none*.
//!
//! The default planner here is deterministic so retrieval is reproducible and
//! testable without a model. `QueryPlanner` is a port: an LLM-backed planner is
//! installed by the extraction crate and must fall back to this one when the
//! model is unavailable (a plan is never worth an error).

use serde::{Deserialize, Serialize};

/// How many queries a plan may carry.
///
/// A ceiling keeps a chatty planner from turning one request into a fan-out
/// (MC-RETRIEVE-05).
pub const MAX_PLANNED_QUERIES: usize = 4;

/// RRF constant used to merge the rankings of several planned queries.
///
/// The same constant the channel fusion uses, so "found by two queries" and
/// "found by two channels" mean the same thing.
pub const PLAN_RRF_K: f64 = 60.0;

/// What the caller seems to want.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Intent {
    /// Greeting, acknowledgement, or nothing to look up.
    ChitChat,
    /// A question that wants semantically related memories.
    Recall,
    /// A request to follow a known procedure.
    Procedure,
    /// A request for one specific record by identifier.
    Lookup,
}

impl Intent {
    /// Wire token.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ChitChat => "chit_chat",
            Self::Recall => "recall",
            Self::Procedure => "procedure",
            Self::Lookup => "lookup",
        }
    }
}

/// Which channel a planned query is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueryKind {
    /// Terms for the lexical channel.
    Keyword,
    /// Text for the vector channel.
    Semantic,
    /// An identifier that must match literally.
    Identifier,
}

/// One query the planner wants run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlannedQuery {
    /// Which channel it is for.
    pub kind: QueryKind,
    /// The text to run.
    pub text: String,
    /// Relative weight when several queries contribute (`0 < weight <= 1`).
    pub weight: f64,
}

/// The result of planning: an intent and the queries worth running.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueryPlan {
    /// What the caller seems to want.
    pub intent: Intent,
    /// Queries to run, most useful first. Empty means "do not retrieve".
    pub queries: Vec<PlannedQuery>,
    /// Why the plan is empty, when it is.
    pub skipped_reason: Option<String>,
}

impl QueryPlan {
    /// A plan that retrieves nothing.
    pub fn skip(intent: Intent, reason: impl Into<String>) -> Self {
        Self {
            intent,
            queries: Vec::new(),
            skipped_reason: Some(reason.into()),
        }
    }

    /// Whether the plan asks for no retrieval at all.
    pub fn is_empty(&self) -> bool {
        self.queries.is_empty()
    }

    /// The distinct query texts, most useful first.
    pub fn texts(&self) -> Vec<&str> {
        let mut texts: Vec<&str> = Vec::new();
        for query in &self.queries {
            if !texts.contains(&query.text.as_str()) {
                texts.push(query.text.as_str());
            }
        }
        texts
    }
}

/// Port: turn one request string into a plan.
pub trait QueryPlanner: Send + Sync {
    /// Plan a request. Implementations must not fail: an unusable model means
    /// "fall back", not "return an error".
    fn plan(&self, text: &str) -> QueryPlan;
}

/// What one planned query produced.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueryResult {
    /// Which channel the query was for.
    pub kind: QueryKind,
    /// The text that was run.
    pub text: String,
    /// Its weight in the merge.
    pub weight: f64,
    /// How many hits it produced on its own.
    pub hits: usize,
}

/// The plan a search ran and what each query found.
///
/// Returned only when the caller asked (`plan: true`), so the default response
/// is exactly the v1.2.3 page (MC-RETRIEVE-06).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SearchReport {
    /// The plan, when one was made.
    pub plan: Option<QueryPlan>,
    /// One row per planned query.
    pub query_results: Vec<QueryResult>,
    /// Hits left after de-duplication across queries.
    pub merged: usize,
}

/// Words that carry no lookup intent on their own.
const CHIT_CHAT: [&str; 18] = [
    "hi", "hello", "hey", "thanks", "thank", "ok", "okay", "sure", "yes", "no", "cool", "nice",
    "bye", "goodbye", "你好", "謝謝", "好", "再見",
];

/// Words that ask for a procedure rather than a fact.
const PROCEDURE_CUES: [&str; 6] = [
    "how do i",
    "how to",
    "steps",
    "procedure",
    "runbook",
    "如何",
];

/// The deterministic planner.
///
/// Shape rules, not a model: a plan that cannot be explained cannot be debugged.
#[derive(Debug, Default, Clone, Copy)]
pub struct HeuristicPlanner;

impl HeuristicPlanner {
    /// Build the planner.
    pub fn new() -> Self {
        Self
    }

    /// Classify a request without looking at any stored memory.
    pub fn intent_of(text: &str) -> Intent {
        let normalized = text.trim().to_lowercase();
        if normalized.is_empty() {
            return Intent::ChitChat;
        }
        let words: Vec<&str> = normalized.split_whitespace().collect();
        if words.iter().all(|word| {
            let bare = word.trim_matches(|c: char| !c.is_alphanumeric() && !is_cjk(c));
            bare.is_empty() || CHIT_CHAT.contains(&bare)
        }) {
            return Intent::ChitChat;
        }
        if looks_like_identifier(&normalized) {
            return Intent::Lookup;
        }
        if PROCEDURE_CUES.iter().any(|cue| normalized.contains(cue)) {
            return Intent::Procedure;
        }
        Intent::Recall
    }

    /// Build a plan for `text`.
    pub fn plan_of(text: &str) -> QueryPlan {
        let intent = Self::intent_of(text);
        let trimmed = text.trim();
        if intent == Intent::ChitChat {
            return QueryPlan::skip(
                intent,
                "the request carries no retrieval intent; answering it needs no memory lookup",
            );
        }
        let mut queries: Vec<PlannedQuery> = Vec::new();
        // The whole request is the semantic query: it keeps the phrasing, which
        // is what an embedding is good at.
        push_unique(
            &mut queries,
            PlannedQuery {
                kind: QueryKind::Semantic,
                text: trimmed.to_string(),
                weight: 1.0,
            },
        );
        // The content words are the lexical query: stop-word removal helps BM25
        // more than it hurts the embedding.
        let keywords = content_words(trimmed);
        if !keywords.is_empty() && keywords != trimmed.to_lowercase() {
            push_unique(
                &mut queries,
                PlannedQuery {
                    kind: QueryKind::Keyword,
                    text: keywords,
                    weight: 0.8,
                },
            );
        }
        if intent == Intent::Lookup {
            if let Some(identifier) = identifier_of(trimmed) {
                push_unique(
                    &mut queries,
                    PlannedQuery {
                        kind: QueryKind::Identifier,
                        text: identifier,
                        weight: 1.0,
                    },
                );
            }
        }
        queries.truncate(MAX_PLANNED_QUERIES);
        QueryPlan {
            intent,
            queries,
            skipped_reason: None,
        }
    }
}

impl QueryPlanner for HeuristicPlanner {
    fn plan(&self, text: &str) -> QueryPlan {
        Self::plan_of(text)
    }
}

fn push_unique(queries: &mut Vec<PlannedQuery>, candidate: PlannedQuery) {
    let normalized = candidate.text.trim().to_lowercase();
    if normalized.is_empty() {
        return;
    }
    // Two planned queries that say the same thing are one query run twice; the
    // merge keeps the higher weight.
    if let Some(existing) = queries
        .iter_mut()
        .find(|query| query.text.trim().to_lowercase() == normalized)
    {
        if candidate.weight > existing.weight {
            existing.weight = candidate.weight;
        }
        return;
    }
    queries.push(candidate);
}

/// Words that carry no discriminative power in a BM25 query.
const STOP_WORDS: [&str; 24] = [
    "the", "a", "an", "is", "are", "was", "were", "of", "to", "in", "on", "for", "and", "or",
    "with", "what", "where", "who", "when", "which", "that", "this", "it", "be",
];

fn content_words(text: &str) -> String {
    let mut kept: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        let bare: String = word
            .chars()
            .filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_' || *c == '.')
            .collect();
        if bare.is_empty() {
            continue;
        }
        if STOP_WORDS.contains(&bare.to_lowercase().as_str()) {
            continue;
        }
        kept.push(bare);
    }
    kept.join(" ")
}

fn is_cjk(character: char) -> bool {
    matches!(character as u32, 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF)
}

/// A token shaped like an identifier, path, or dotted name.
fn looks_like_identifier(text: &str) -> bool {
    identifier_of(text).is_some()
}

fn identifier_of(text: &str) -> Option<String> {
    for word in text.split_whitespace() {
        let bare = word.trim_matches(|c: char| {
            !c.is_alphanumeric() && c != '_' && c != '-' && c != '.' && c != '/'
        });
        if bare.len() < 4 {
            continue;
        }
        let has_digit = bare.chars().any(|c| c.is_ascii_digit());
        let separator =
            bare.contains('_') || bare.contains('-') || bare.contains('.') || bare.contains('/');
        let inner_upper = bare.chars().skip(1).any(|c| c.is_ascii_uppercase());
        if separator || (has_digit && inner_upper) || (has_digit && bare.len() >= 6) {
            return Some(bare.to_string());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    // MC-RETRIEVE-01
    #[test]
    fn a_greeting_plans_no_retrieval() {
        for text in ["hi", "thanks!", "ok", "", "   ", "你好"] {
            let plan = HeuristicPlanner.plan(text);
            assert_eq!(plan.intent, Intent::ChitChat, "`{text}` is not a request");
            assert!(plan.is_empty(), "`{text}` must not retrieve");
            assert!(
                plan.skipped_reason.is_some(),
                "an empty plan explains itself"
            );
        }
    }

    // MC-RETRIEVE-02
    #[test]
    fn duplicate_queries_are_merged_and_the_plan_is_bounded() {
        let plan = HeuristicPlanner.plan("deploy key rotation deploy key rotation");
        assert!(!plan.is_empty());
        assert!(plan.queries.len() <= MAX_PLANNED_QUERIES);
        let mut seen: Vec<String> = Vec::new();
        for query in &plan.queries {
            let normalized = query.text.trim().to_lowercase();
            assert!(
                !seen.contains(&normalized),
                "`{normalized}` was planned twice"
            );
            seen.push(normalized);
        }
    }

    // MC-RETRIEVE-03
    #[test]
    fn an_identifier_request_plans_a_literal_lookup() {
        let plan = HeuristicPlanner.plan("where is ukma://acme/prod/session/s-9 documented?");
        assert_eq!(plan.intent, Intent::Lookup);
        assert!(
            plan.queries
                .iter()
                .any(|query| query.kind == QueryKind::Identifier),
            "an identifier earns its own query: {plan:?}"
        );
        // The semantic query is still there: an identifier lookup is a hint, not
        // a replacement for meaning.
        assert!(plan
            .queries
            .iter()
            .any(|query| query.kind == QueryKind::Semantic));
    }

    // MC-RETRIEVE-06
    #[test]
    fn a_plain_question_plans_semantic_and_lexical_queries() {
        let plan = HeuristicPlanner.plan("what port does staging run on");
        assert_eq!(plan.intent, Intent::Recall);
        assert_eq!(
            plan.queries
                .iter()
                .filter(|query| query.kind == QueryKind::Semantic)
                .count(),
            1
        );
        let keyword = plan
            .queries
            .iter()
            .find(|query| query.kind == QueryKind::Keyword)
            .expect("a keyword query");
        assert!(
            !keyword.text.contains("what"),
            "a stop word must not survive into the lexical query: {}",
            keyword.text
        );
    }

    #[test]
    fn a_procedure_request_is_recognised() {
        let plan = HeuristicPlanner.plan("how do i rotate the deploy key");
        assert_eq!(plan.intent, Intent::Procedure);
        assert!(!plan.is_empty());
    }
}
