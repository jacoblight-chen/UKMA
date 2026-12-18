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
pub mod embedding;
pub mod judge;
pub mod scoring;

pub use embedding::EmbeddingArm;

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

/// What the embedding channel was for a run (report disclosure).
///
/// `None` in a `RunReport` means the run was lexical-only — the baseline the
/// original reports were byte-identical to.
#[derive(Debug, Clone, PartialEq)]
pub struct EmbeddingDisclosure {
    /// Channel name as requested (`static`).
    pub channel: String,
    /// Profile id the service registered the model under.
    pub profile_id: String,
    /// Vector dimension the model actually encodes.
    pub dimension: usize,
    /// Where the model was loaded from.
    pub location: String,
}

/// The judge arm's outcome for a run (S11-S07, ADR-087).
#[derive(Debug, Clone, PartialEq)]
pub struct JudgeSummary {
    /// The judge model: the provider's stable id (a versioned model name;
    /// the provider trait exposes no separate version accessor, so the
    /// report's `version` field repeats it).
    pub model: String,
    /// One verdict per sample, aligned 1:1 with `RunReport.outcomes`.
    pub per_sample: Vec<judge::JudgeVerdict>,
}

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
    /// The judge arm's outcome, when `--judge` was enabled (S11-S07).
    /// `None` keeps the report byte-identical to the retrieval-only
    /// baseline, so a reported number still diff-checks against an older run.
    pub judge: Option<JudgeSummary>,
    /// The embedding channel, when `--embedding` was enabled. `None` keeps
    /// the lexical-only baseline bytes; a `Some` report can never be
    /// confused with a lexical run, because the channel is disclosed.
    pub embedding: Option<EmbeddingDisclosure>,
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
    run_with(format, location, dataset_text, top_k, None, None)
}

/// The unified entry point: every sample against a fresh store, with the
/// optional judge arm (S11-S07) and the optional embedding arm (vector
/// channel). `run` and `run_with_judge` are thin wrappers over this, so a
/// report's arms always agree with its disclosures.
pub fn run_with(
    format: DatasetFormat,
    location: &str,
    dataset_text: &str,
    top_k: u32,
    judge_arm: Option<&judge::JudgeArm>,
    embedding: Option<&EmbeddingArm>,
) -> Result<RunReport, DatasetError> {
    let samples = dataset::parse(format, dataset_text, location)?;
    let embedding_disclosure = embedding.map(|arm| EmbeddingDisclosure {
        channel: "static".to_string(),
        profile_id: arm.profile_id.clone(),
        dimension: arm.dimension,
        location: arm.location.to_string_lossy().into_owned(),
    });
    let mut outcomes = Vec::with_capacity(samples.len());
    let mut per_sample = Vec::with_capacity(samples.len());
    for sample in &samples {
        match judge_arm {
            None => {
                outcomes.push(run_sample_full(sample, top_k, embedding).0);
            }
            Some(arm) => {
                let (outcome, retrieved) = run_sample_full(sample, top_k, embedding);
                per_sample.push(arm.verdict(&sample.question, &sample.answer, &retrieved));
                outcomes.push(outcome);
            }
        }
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
        judge: judge_arm.map(|arm| JudgeSummary {
            model: arm.model().to_string(),
            per_sample,
        }),
        embedding: embedding_disclosure,
    })
}

/// Run every sample against a fresh store, with the judge arm enabled
/// (S11-S07, ADR-087). The judge scores each sample's retrieval against
/// the gold answer; a per-sample judge failure is recorded as an
/// `error` verdict, never a crash and never a guessed score.
pub fn run_with_judge(
    format: DatasetFormat,
    location: &str,
    dataset_text: &str,
    top_k: u32,
    arm: &judge::JudgeArm,
) -> Result<RunReport, DatasetError> {
    run_with(format, location, dataset_text, top_k, Some(arm), None)
}

/// Run one sample against a fresh store; also returns the retrieved
/// summaries so the judge arm can score them (S11-S07). `embedding` wires
/// the vector channel when the caller asked for one; `None` is the
/// lexical-only baseline (`MemoryService::new()` runs without an embedder).
fn run_sample_full(
    sample: &EvalSample,
    top_k: u32,
    embedding: Option<&EmbeddingArm>,
) -> (SampleOutcome, Vec<String>) {
    let service = match embedding {
        None => MemoryService::new(),
        Some(arm) => MemoryService::new().with_embedder(arm.embedder(), arm.profile_id.clone()),
    };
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
                tenant_wide: false,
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
    (
        SampleOutcome {
            id: sample.id.clone(),
            category: sample.category.clone(),
            score: scoring::score_by_evidence(
                &sample.answer,
                &sample.evidence,
                &returned_indices,
                &summaries,
            ),
        },
        summaries,
    )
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
    // The embedding block appears only when the vector channel ran, so a
    // lexical-only report stays byte-identical to the original baseline and
    // a vector report can never be mistaken for one.
    if let Some(embedding) = &report.embedding {
        config.insert(
            "embedding".into(),
            json!({
                "channel": embedding.channel,
                "profile_id": embedding.profile_id,
                "dimension": embedding.dimension,
                "model_dir": embedding.location,
            }),
        );
    }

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

    // The judge block appears only when the judge arm was enabled
    // (S11-S07), so the retrieval-only report stays byte-identical to the
    // baseline. A non-deterministic judge makes the full report
    // non-reproducible; with a deterministic judge (e.g. a test double)
    // the same dataset and top_k still produce the same bytes.
    let judge_summary = report.judge.as_ref();
    if let Some(summary) = judge_summary {
        let scored: Vec<f64> = summary
            .per_sample
            .iter()
            .filter_map(|verdict| verdict.score)
            .collect();
        let errors = summary.per_sample.len() - scored.len();
        let mut block = Map::new();
        block.insert("enabled".into(), json!(true));
        block.insert("model".into(), json!(summary.model));
        block.insert("version".into(), json!(summary.model));
        block.insert(
            "note".into(),
            json!("the provider trait exposes the versioned model name as its stable id; `version` repeats it"),
        );
        block.insert("scored".into(), json!(scored.len()));
        block.insert("errors".into(), json!(errors));
        block.insert(
            "mean_score".into(),
            if scored.is_empty() {
                Value::Null
            } else {
                json!(round(scored.iter().sum::<f64>() / scored.len() as f64))
            },
        );
        disclosure.insert("judge".into(), Value::Object(block));
    }

    let samples: Vec<Value> = report
        .outcomes
        .iter()
        .enumerate()
        .map(|(position, outcome)| {
            let mut sample = json!({
                "id": outcome.id,
                "category": outcome.category,
                "hit": outcome.score.hit,
                "reciprocal_rank": round(outcome.score.reciprocal_rank),
                "answer_f1": round(outcome.score.answer_f1),
                "retrieved": outcome.score.retrieved,
            });
            if let Some(summary) = judge_summary {
                let verdict = &summary.per_sample[position];
                let mut judge = Map::new();
                judge.insert("status".into(), json!(verdict.status));
                judge.insert(
                    "score".into(),
                    match verdict.score {
                        Some(score) => json!(score),
                        None => Value::Null,
                    },
                );
                judge.insert("detail".into(), json!(verdict.detail));
                sample["judge"] = Value::Object(judge);
            }
            sample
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

    // ── the optional vector channel (wiring, not a quality claim) ────────

    #[test]
    fn the_vector_channel_runs_and_is_disclosed_when_an_arm_is_wired() {
        // The repository's toy fixture (4 dimensions) proves the channel
        // *executes* inside the harness: the corpus is embedded at index
        // time, the query at search time, and the report discloses the
        // channel. The fixture's semantics carry no meaning, so this test
        // asserts wiring and disclosure — never a retrieval number.
        let arm =
            EmbeddingArm::from_options("static", Some(embedding::fixture_dir().to_str().unwrap()))
                .expect("the fixture model must load");
        let report =
            run_with(DatasetFormat::Locomo, "l.json", LOCOMO, 5, None, Some(&arm)).expect("ran");
        let disclosure = report.embedding.as_ref().expect("the channel is disclosed");
        assert_eq!(disclosure.channel, "static");
        assert_eq!(disclosure.dimension, 4);
        assert_eq!(report.outcomes.len(), 1, "the sample still ran");
        let value = render(&report);
        assert_eq!(value["config"]["embedding"]["channel"], json!("static"));
        assert_eq!(value["config"]["embedding"]["dimension"], json!(4));
    }

    #[test]
    fn a_lexical_only_report_does_not_claim_a_vector_channel() {
        // Negative path: no arm wired → no embedding block, so a baseline
        // report can never be mistaken for a vector run.
        let report = run(DatasetFormat::Locomo, "l.json", LOCOMO, 5).expect("ran");
        assert!(report.embedding.is_none());
        let value = render(&report);
        assert!(value["config"].get("embedding").is_none());
    }

    // ── S11-S07: the judge arm (ADR-087), via the S11-S01 wiring ─────────

    use intelligence_core::llm_provider::NullLlm;
    use judge::JudgeArm;
    use std::sync::Arc;
    use ukma_composition::llm::LlmRuntime;

    /// A deterministic judge double: the same input, the same score.
    fn scored_judge() -> JudgeArm {
        match JudgeArm::new(LlmRuntime::with_provider(Arc::new(NullLlm::new("0.85")))) {
            Ok(arm) => arm,
            Err(error) => panic!("a configured runtime wires the arm: {error}"),
        }
    }

    /// A judge double whose calls fail: the failure path must be honest.
    fn failing_judge() -> JudgeArm {
        struct FailingLlm;
        impl intelligence_core::llm_provider::LlmProvider for FailingLlm {
            fn chat(
                &self,
                _messages: &[intelligence_core::llm_provider::ChatMessage],
                _tools: &[intelligence_core::llm_provider::ToolDefinition],
                _max_tokens: Option<u32>,
                _temperature: Option<f32>,
            ) -> intelligence_core::llm_provider::LlmResult<
                intelligence_core::llm_provider::ChatResponse,
            > {
                Err(intelligence_core::llm_provider::LlmError::Transport {
                    reason: "the judge endpoint is unreachable".to_string(),
                })
            }
            fn available(&self) -> bool {
                false
            }
            fn id(&self) -> &str {
                "failing-llm"
            }
        }
        match JudgeArm::new(LlmRuntime::with_provider(Arc::new(FailingLlm))) {
            Ok(arm) => arm,
            Err(error) => panic!("a configured runtime wires the arm: {error}"),
        }
    }

    #[test]
    fn the_judge_arm_scores_the_run_and_discloses_model_and_version() {
        // Positive path: the judge runs, the report carries the verdicts, and
        // the disclosure names the judge model + version (ADR-087).
        let report = run_with_judge(
            DatasetFormat::Locomo,
            "locomo.json",
            LOCOMO,
            DEFAULT_TOP_K,
            &scored_judge(),
        )
        .expect("ran");
        let value = render(&report);
        let judge = value["disclosure"]["judge"]
            .as_object()
            .expect("judge block");
        assert_eq!(judge.get("enabled"), Some(&json!(true)));
        assert_eq!(judge.get("model"), Some(&json!("null-llm")));
        assert_eq!(judge.get("version"), Some(&json!("null-llm")));
        assert_eq!(judge.get("scored"), Some(&json!(1)));
        assert_eq!(judge.get("errors"), Some(&json!(0)));
        assert_eq!(judge.get("mean_score"), Some(&json!(0.85)));
        let sample_judge = value["samples"][0]["judge"]
            .as_object()
            .expect("sample judge");
        assert_eq!(sample_judge.get("status"), Some(&json!("scored")));
        assert_eq!(sample_judge.get("score"), Some(&json!(0.85)));
    }

    #[test]
    fn a_judge_failure_records_an_error_verdict_instead_of_crashing() {
        // Failure path: one broken judge call must not hide the retrieval
        // score of the same run — it is recorded as an error verdict.
        let report = run_with_judge(
            DatasetFormat::Locomo,
            "locomo.json",
            LOCOMO,
            DEFAULT_TOP_K,
            &failing_judge(),
        )
        .expect("ran");
        assert!(report.outcomes[0].score.hit, "retrieval still scores");
        let value = render(&report);
        let judge = value["disclosure"]["judge"]
            .as_object()
            .expect("judge block");
        assert_eq!(judge.get("scored"), Some(&json!(0)));
        assert_eq!(judge.get("errors"), Some(&json!(1)));
        assert_eq!(judge.get("mean_score"), Some(&Value::Null));
        assert_eq!(value["samples"][0]["judge"]["status"], json!("error"));
    }

    #[test]
    fn an_unwired_judge_arm_is_refused_and_the_report_stays_judge_free() {
        // Fail-closed (authorization-class) path: no configured provider =>
        // a named refusal naming the missing variable names (never the
        // values), and a run without `--judge` stays byte-identical to the
        // retrieval-only baseline (no judge block anywhere).
        let error = match JudgeArm::new(LlmRuntime::default()) {
            Ok(_) => panic!("an unwired runtime must be refused, but the arm wired"),
            Err(error) => error,
        };
        assert!(
            error.contains("UKMA_LLM_") || error.contains("unwired"),
            "the refusal must name what is missing: {error}"
        );
        assert!(
            !error.contains("sk-"),
            "the refusal must never name credential material"
        );
        let value = render(&run(DatasetFormat::Locomo, "l.json", LOCOMO, 5).expect("ran"));
        assert!(value["disclosure"].get("judge").is_none(), "no judge block");
        for sample in value["samples"].as_array().expect("samples") {
            assert!(sample.get("judge").is_none(), "no sample judge block");
        }
    }

    #[test]
    fn the_version_is_the_versioned_model_name_repeated() {
        // Version path: the provider trait exposes the versioned model name
        // as its stable id, so the disclosure's `version` repeats it (and
        // the harness version stays at the top level, as before).
        let report = run_with_judge(
            DatasetFormat::Locomo,
            "locomo.json",
            LOCOMO,
            DEFAULT_TOP_K,
            &scored_judge(),
        )
        .expect("ran");
        let value = render(&report);
        let judge = value["disclosure"]["judge"]
            .as_object()
            .expect("judge block");
        assert_eq!(judge.get("version"), judge.get("model"));
        assert_eq!(value["harness_version"], json!(HARNESS_VERSION));
    }

    #[test]
    fn a_deterministic_judge_renders_the_same_report_twice() {
        // Reproducibility with the judge arm: a deterministic judge keeps
        // the report byte-stable, so a reported judge number diff-checks.
        let first = render(
            &run_with_judge(DatasetFormat::Locomo, "l.json", LOCOMO, 5, &scored_judge())
                .expect("ran"),
        );
        let second = render(
            &run_with_judge(DatasetFormat::Locomo, "l.json", LOCOMO, 5, &scored_judge())
                .expect("ran"),
        );
        assert_eq!(first, second, "the judge report is not reproducible");
    }
}
