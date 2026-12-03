//! Reproducible memory evaluation (M9-S16).
//!
//! The harness exists to answer one question honestly: *given a dataset, what
//! does this build retrieve?* It therefore reports retrieval metrics and a
//! disclosure block, and it refuses to report anything a reader model would have
//! to supply.
//!
//! Reproducibility is the second property: the report contains no timestamp, no
//! absolute path beyond the dataset location the caller passed, and no value that
//! depends on wall-clock time, so two runs over the same dataset produce the same
//! bytes. That is what makes a reported number checkable rather than asserted.

pub mod dataset;
pub mod scoring;

use std::collections::BTreeMap;

use memory_domain::domain::{
    DetailLevel, EpisodeInput, EpisodeOutcome, EpisodeType, MemoryKind, MemoryQuery, SearchMemory,
    StoreEpisode,
};
use memory_domain::service::MemoryService;
use serde_json::{json, Map, Value};
use ukma_contracts::{Consistency, RequestContext, ScopeRef};

pub use dataset::{DatasetError, DatasetFormat, EvalSample, Turn};
pub use scoring::{aggregate, Aggregate, SampleScore};

/// How many results a sample retrieves.
pub const DEFAULT_TOP_K: u32 = 5;

/// Harness identity, recorded in every report so a number can be traced to code.
pub const HARNESS: &str = "ukma-memory-eval";
/// Harness version.
pub const HARNESS_VERSION: &str = "0.1.0";

/// One sample's outcome, as the report shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct SampleOutcome {
    /// Sample id.
    pub id: String,
    /// Category the dataset assigned.
    pub category: String,
    /// Score.
    pub score: SampleScore,
}

/// What a run produced.
#[derive(Debug, Clone, PartialEq)]
pub struct RunReport {
    /// Dataset shape.
    pub format: DatasetFormat,
    /// Where the dataset came from.
    pub location: String,
    /// `sha256:` of the dataset bytes, so a report can be tied to an input.
    pub dataset_digest: String,
    /// Results per sample, in dataset order.
    pub outcomes: Vec<SampleOutcome>,
    /// Aggregate over every sample.
    pub aggregate: Aggregate,
    /// Results per category, for a dataset that labels them.
    pub by_category: BTreeMap<String, Aggregate>,
    /// Results requested per sample.
    pub top_k: u32,
}

fn context(scopes: &[&str], key: &str) -> RequestContext {
    RequestContext {
        request_id: "req-eval".into(),
        trace_id: "trace-eval".into(),
        scope: ScopeRef {
            tenant_id: "tenant-eval".into(),
            project_id: "project-eval".into(),
            repo_id: None,
            workspace_id: None,
            agent_id: Some("agent-eval".into()),
            session_id: Some("session-eval".into()),
        },
        principal_id: "harness".into(),
        scopes: scopes.iter().map(|scope| (*scope).to_string()).collect(),
        deadline_at: None,
        consistency: Consistency::ReadYourWrites,
        required_generation: None,
        snapshot_id: None,
        idempotency_key: Some(key.to_string()),
        expected_etag: None,
        delegation_token: None,
    }
}

/// Run every sample against a fresh store.
///
/// A fresh store per sample is deliberate: sharing one would let sample *n* be
/// answered by sample *n-1*'s turns, which is a different (and easier) benchmark
/// than the one the datasets describe.
pub fn run(
    format: DatasetFormat,
    location: &str,
    dataset_text: &str,
    top_k: u32,
) -> Result<RunReport, DatasetError> {
    let samples = dataset::parse(format, dataset_text, location)?;
    let mut outcomes = Vec::with_capacity(samples.len());
    for sample in &samples {
        outcomes.push(run_sample(sample, top_k));
    }
    let scores: Vec<SampleScore> = outcomes
        .iter()
        .map(|outcome| outcome.score.clone())
        .collect();
    let mut by_category: BTreeMap<String, Vec<SampleScore>> = BTreeMap::new();
    for outcome in &outcomes {
        if outcome.category.is_empty() {
            continue;
        }
        by_category
            .entry(outcome.category.clone())
            .or_default()
            .push(outcome.score.clone());
    }
    let by_category = by_category
        .into_iter()
        .map(|(category, scores)| (category, aggregate(&scores)))
        .collect();
    Ok(RunReport {
        format,
        location: location.to_string(),
        dataset_digest: sha256_hex(dataset_text.as_bytes()),
        outcomes,
        aggregate: aggregate(&scores),
        by_category,
        top_k,
    })
}

fn run_sample(sample: &EvalSample, top_k: u32) -> SampleOutcome {
    let service = MemoryService::new();
    let mut index = 0u32;
    // M9-S16-T6: map a stored record back to the haystack turn it came from, so
    // a dataset's evidence indices can be scored directly.
    let mut turn_of_record: BTreeMap<String, usize> = BTreeMap::new();
    for turn in &sample.haystack {
        // One episode per turn: a turn is the unit a conversation dataset marks as
        // evidence, so it has to be the unit the store holds.
        index += 1;
        let key = format!("{}:{index}", sample.id);
        if let Ok(receipt) = service.store_episode(
            &context(&["memory:read", "memory:write"], &key),
            &StoreEpisode {
                input: EpisodeInput {
                    session_id: "session-eval".into(),
                    agent_id: "agent-eval".into(),
                    agent_depth: 0,
                    episode_type: EpisodeType::ConversationTurn,
                    summary: format!("{}: {}", turn.role, turn.text),
                    full_text_ref: None,
                    key_facts: Vec::new(),
                    outcome: EpisodeOutcome::Success,
                    importance_score: 0.5,
                    evidence: Vec::new(),
                    source_refs: Vec::new(),
                    language: String::new(),
                },
            },
        ) {
            turn_of_record.insert(receipt.resource_id, (index - 1) as usize);
        }
    }
    let (summaries, returned_indices) = match service.search(
        &context(&["memory:read"], "search"),
        &SearchMemory {
            query: MemoryQuery {
                query: sample.question.clone(),
                kinds: vec![MemoryKind::Episodic],
                language: None,
                after: None,
                before: None,
                min_trust: None,
                max_results: top_k,
                detail: DetailLevel::Summary,
                max_tokens: 2_000,
                rerank: None,
                namespaces: Vec::new(),
                plan: false,
            },
        },
    ) {
        Ok(page) => {
            let summaries = page
                .items
                .iter()
                .filter_map(|view| view.summary.clone().or_else(|| view.abstract_line.clone()))
                .collect::<Vec<String>>();
            let indices = page
                .items
                .iter()
                .filter_map(|view| turn_of_record.get(&view.reference.id).copied())
                .collect::<Vec<usize>>();
            (summaries, indices)
        }
        // A search that fails scores zero rather than aborting the run: one broken
        // sample should not hide the score of the other nine hundred.
        Err(_) => (Vec::new(), Vec::new()),
    };
    SampleOutcome {
        id: sample.id.clone(),
        category: sample.category.clone(),
        score: scoring::score_by_evidence(
            &sample.answer,
            &sample.evidence,
            &returned_indices,
            &summaries,
        ),
    }
}

/// Render the report as JSON.
///
/// The disclosure block is part of the report rather than of the documentation:
/// a number copied out of it travels with the statement of what it measures.
pub fn render(report: &RunReport) -> Value {
    let mut config = Map::new();
    config.insert("top_k".into(), json!(report.top_k));
    config.insert("detail".into(), json!("summary"));
    config.insert("plan".into(), json!(false));
    config.insert("rerank".into(), json!("auto"));
    config.insert(
        "index".into(),
        json!("lexical+vector, rebuilt per mutation burst"),
    );
    config.insert(
        "clock".into(),
        json!("not recorded (the report has no timestamp)"),
    );

    let mut disclosure = Map::new();
    disclosure.insert("reader".into(), json!("none (retrieval-only)"));
    disclosure.insert(
        "retrieval_ground_truth".into(),
        json!(
            "dataset evidence indices (0-based over the flattened haystack) when present, \
             gold-answer tokens otherwise"
        ),
    );
    disclosure.insert(
        "measures".into(),
        json!(["hit@k", "mrr", "answer_f1 (token overlap, a lower bound)"]),
    );
    disclosure.insert(
        "does_not_measure".into(),
        json!([
            "end-to-end question answering",
            "reader-model quality",
            "multi-hop reasoning"
        ]),
    );
    disclosure.insert(
        "reproducible".into(),
        json!("the same dataset and top_k produce the same report bytes"),
    );

    let samples: Vec<Value> = report
        .outcomes
        .iter()
        .map(|outcome| {
            json!({
                "id": outcome.id,
                "category": outcome.category,
                "hit": outcome.score.hit,
                "reciprocal_rank": round(outcome.score.reciprocal_rank),
                "answer_f1": round(outcome.score.answer_f1),
                "retrieved": outcome.score.retrieved,
            })
        })
        .collect();
    let by_category: Map<String, Value> = report
        .by_category
        .iter()
        .map(|(category, aggregate)| (category.clone(), aggregate_json(aggregate)))
        .collect();

    json!({
        "harness": HARNESS,
        "harness_version": HARNESS_VERSION,
        "dataset": {
            "format": report.format.as_str(),
            "location": report.location,
            "digest": report.dataset_digest,
            "samples": report.outcomes.len(),
        },
        "config": Value::Object(config),
        "disclosure": Value::Object(disclosure),
        "aggregate": aggregate_json(&report.aggregate),
        "by_category": Value::Object(by_category),
        "samples": samples,
    })
}

fn aggregate_json(aggregate: &Aggregate) -> Value {
    json!({
        "samples": aggregate.samples,
        "hit_rate": round(aggregate.hit_rate),
        "mrr": round(aggregate.mrr),
        "mean_answer_f1": round(aggregate.mean_answer_f1),
    })
}

/// Round to six places so two runs cannot differ in the last float bit.
fn round(value: f64) -> f64 {
    (value * 1_000_000.0).round() / 1_000_000.0
}

/// Lowercase hex `sha256:` of the bytes.
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!(
        "sha256:{}",
        Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOCOMO: &str = r#"[
      {
        "sample_id": "c1",
        "conversation": [
          {"turns": [
            {"speaker": "Ana", "text": "I moved to Lisbon in March."},
            {"speaker": "Bo", "text": "How is the weather there?"}
          ]}
        ],
        "qa": [
          {"question": "Where did Ana move?", "answer": "Lisbon",
           "evidence": [0], "category": "single-hop"}
        ]
      }
    ]"#;

    #[test]
    fn a_run_finds_the_turn_that_answers_the_question() {
        let report = run(DatasetFormat::Locomo, "locomo.json", LOCOMO, DEFAULT_TOP_K).expect("ran");
        assert_eq!(report.outcomes.len(), 1);
        assert!(report.outcomes[0].score.hit, "{:?}", report.outcomes[0]);
        assert_eq!(report.aggregate.samples, 1);
        assert_eq!(report.aggregate.hit_rate, 1.0);
    }

    #[test]
    fn the_report_discloses_that_no_reader_model_was_used() {
        let report = run(DatasetFormat::Locomo, "locomo.json", LOCOMO, DEFAULT_TOP_K).expect("ran");
        let value = render(&report);
        assert_eq!(
            value["disclosure"]["reader"],
            json!("none (retrieval-only)")
        );
        assert_eq!(value["harness"], json!(HARNESS));
        assert_eq!(
            value["dataset"]["digest"],
            json!(sha256_hex(LOCOMO.as_bytes()))
        );
        assert!(value["disclosure"]["does_not_measure"]
            .as_array()
            .is_some_and(|items| !items.is_empty()));
    }

    #[test]
    fn the_same_dataset_renders_the_same_report_twice() {
        let first = render(&run(DatasetFormat::Locomo, "l.json", LOCOMO, 5).expect("ran"));
        let second = render(&run(DatasetFormat::Locomo, "l.json", LOCOMO, 5).expect("ran"));
        assert_eq!(first, second, "the report is not reproducible");
    }
}
