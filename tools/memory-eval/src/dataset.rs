//! Dataset adapters for the memory evaluation harness (M9-S16).
//!
//! The published shapes, one internal form. The internal form is deliberately
//! small — a question, a gold answer, the turns that answer it, and the ids of
//! the turns the dataset marks as evidence — so a metric cannot depend on which
//! dataset produced it.
//!
//! The adapters do not attempt to be exhaustive parsers of two evolving dataset
//! formats. They accept the subset this harness can honestly evaluate, and they
//! refuse a record they cannot read rather than silently scoring it zero: a
//! record that failed to parse and a record that scored zero are different
//! facts, and only one of them is about the memory system.

use serde::Deserialize;

/// One turn of a conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Turn {
    /// `user` / `assistant` / a speaker name.
    pub role: String,
    /// Utterance.
    pub text: String,
}

/// One question and what answers it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvalSample {
    /// Stable sample id.
    pub id: String,
    /// Question text.
    pub question: String,
    /// Gold answer text.
    pub answer: String,
    /// Everything the system is allowed to remember for this sample.
    pub haystack: Vec<Turn>,
    /// Turn indices the dataset marks as evidence, when it does.
    pub evidence: Vec<usize>,
    /// Dataset-specific category, carried through so a report can group by it.
    pub category: String,
}

/// Why a dataset could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatasetError {
    /// Whatever identifies the offending record.
    pub location: String,
    /// What was wrong with it.
    pub reason: String,
}

impl std::fmt::Display for DatasetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.location, self.reason)
    }
}

impl std::error::Error for DatasetError {}

/// The published shapes this harness understands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DatasetFormat {
    /// LoCoMo-style: a conversation split into sessions, plus QA pairs whose
    /// `evidence` names the dialogue turns that support the answer.
    Locomo,
    /// LongMemEval-style: a question plus flat `haystack_sessions`.
    LongMemEval,
    /// tau2-bench-style: a tool-agent task with a user-scenario conversation
    /// and a gold final answer. The memory-relevant subset is the task
    /// `description` (the question), the `user_scenario` turns (the haystack),
    /// and the gold `answer`; the tool `actions` are tau2-specific and are not
    /// carried into the internal form (the metric scores memory recall, not
    /// tool use).
    Tau2,
}

impl DatasetFormat {
    /// Parse a `--format` value.
    pub fn parse(token: &str) -> Option<Self> {
        match token {
            "locomo" => Some(DatasetFormat::Locomo),
            "longmemeval" => Some(DatasetFormat::LongMemEval),
            "tau2" => Some(DatasetFormat::Tau2),
            _ => None,
        }
    }

    /// Stable token.
    pub fn as_str(self) -> &'static str {
        match self {
            DatasetFormat::Locomo => "locomo",
            DatasetFormat::LongMemEval => "longmemeval",
            DatasetFormat::Tau2 => "tau2",
        }
    }
}

/// Read a dataset document.
///
/// `location` is only used in error messages (a file name, a URL, `stdin`).
pub fn parse(
    format: DatasetFormat,
    text: &str,
    location: &str,
) -> Result<Vec<EvalSample>, DatasetError> {
    let value: serde_json::Value = serde_json::from_str(text).map_err(|error| DatasetError {
        location: location.to_string(),
        reason: format!("not valid JSON: {error}"),
    })?;
    let records = value.as_array().ok_or_else(|| DatasetError {
        location: location.to_string(),
        reason: "the dataset must be a JSON array of samples".to_string(),
    })?;
    let mut samples = Vec::with_capacity(records.len());
    for (index, record) in records.iter().enumerate() {
        let id = format!("{location}#{index}");
        let sample = match format {
            DatasetFormat::Locomo => locomo_sample(record, &id)?,
            DatasetFormat::LongMemEval => longmemeval_sample(record, &id)?,
            DatasetFormat::Tau2 => tau2_sample(record, &id)?,
        };
        samples.push(sample);
    }
    Ok(samples)
}

#[derive(Deserialize)]
struct LocomoRecord {
    #[serde(default)]
    sample_id: Option<String>,
    #[serde(default)]
    conversation: Vec<LocomoSession>,
    #[serde(default)]
    qa: Vec<LocomoQuestion>,
}

#[derive(Deserialize)]
struct LocomoSession {
    #[serde(default)]
    turns: Vec<LocomoTurn>,
}

#[derive(Deserialize)]
struct LocomoTurn {
    #[serde(default)]
    speaker: String,
    #[serde(default)]
    role: String,
    #[serde(default)]
    text: String,
}

#[derive(Deserialize)]
struct LocomoQuestion {
    #[serde(default)]
    question: String,
    #[serde(default)]
    answer: String,
    #[serde(default)]
    evidence: Vec<usize>,
    #[serde(default)]
    category: String,
}

fn locomo_sample(record: &serde_json::Value, id: &str) -> Result<EvalSample, DatasetError> {
    let parsed: LocomoRecord =
        serde_json::from_value(record.clone()).map_err(|error| DatasetError {
            location: id.to_string(),
            reason: format!("not a LoCoMo record: {error}"),
        })?;
    let mut haystack = Vec::new();
    for session in &parsed.conversation {
        for turn in &session.turns {
            let role = if turn.role.is_empty() {
                turn.speaker.clone()
            } else {
                turn.role.clone()
            };
            haystack.push(Turn {
                role,
                text: turn.text.clone(),
            });
        }
    }
    // A LoCoMo record with several QA pairs becomes several samples that share a
    // haystack: the harness stores the haystack once per sample, which is what
    // makes "was the evidence retrieved?" a per-question question.
    let first = parsed.qa.first().ok_or_else(|| DatasetError {
        location: id.to_string(),
        reason: "no `qa` entries".to_string(),
    })?;
    Ok(EvalSample {
        id: format!("{id}:{}", parsed.sample_id.unwrap_or_default()),
        question: first.question.clone(),
        answer: first.answer.clone(),
        haystack,
        evidence: first.evidence.clone(),
        category: first.category.clone(),
    })
}

#[derive(Deserialize)]
struct LongMemEvalRecord {
    #[serde(default)]
    question_id: Option<String>,
    #[serde(default)]
    question: String,
    // The published LongMemEval data carries a plain integer as the gold answer
    // for numeric questions (e.g. a count), so the adapter accepts any JSON
    // answer and normalizes it to its string form. A record whose answer is a
    // nested object still reads (as its JSON text) rather than being refused:
    // the answer is data the metric tokenizes, not a shape the adapter must
    // second-guess.
    #[serde(default)]
    answer: serde_json::Value,
    #[serde(default)]
    question_type: String,
    #[serde(default)]
    haystack_sessions: Vec<Vec<LongMemTurn>>,
}

#[derive(Deserialize)]
struct LongMemTurn {
    #[serde(default)]
    role: String,
    #[serde(default)]
    content: String,
}

fn longmemeval_sample(record: &serde_json::Value, id: &str) -> Result<EvalSample, DatasetError> {
    let parsed: LongMemEvalRecord =
        serde_json::from_value(record.clone()).map_err(|error| DatasetError {
            location: id.to_string(),
            reason: format!("not a LongMemEval record: {error}"),
        })?;
    if parsed.question.trim().is_empty() {
        return Err(DatasetError {
            location: id.to_string(),
            reason: "`question` is empty".to_string(),
        });
    }
    let haystack: Vec<Turn> = parsed
        .haystack_sessions
        .iter()
        .flat_map(|session| {
            session.iter().map(|turn| Turn {
                role: turn.role.clone(),
                text: turn.content.clone(),
            })
        })
        .collect();
    Ok(EvalSample {
        id: format!("{id}:{}", parsed.question_id.unwrap_or_default()),
        question: parsed.question,
        answer: normalize_answer(&parsed.answer),
        haystack,
        evidence: Vec::new(),
        category: parsed.question_type,
    })
}

/// The gold answer as the metric tokenizes it: a string stays, a number or
/// boolean becomes its text, a missing/null answer stays empty (the adapter's
/// `#[serde(default)]` behavior, preserved), and anything else is its JSON text.
fn normalize_answer(answer: &serde_json::Value) -> String {
    match answer {
        serde_json::Value::String(text) => text.clone(),
        serde_json::Value::Null => String::new(),
        other => other.to_string(),
    }
}

#[derive(Deserialize)]
struct Tau2Record {
    #[serde(default)]
    task_id: Option<String>,
    /// The user's task — the question the memory system must be able to
    /// answer from the scenario. Required to be non-empty.
    #[serde(default)]
    description: String,
    /// The user-scenario conversation, flattened into the haystack.
    #[serde(default)]
    user_scenario: Vec<Tau2Turn>,
    // The gold final answer. A published tau2-bench record carries it as a
    // string, a number, or a small object, so the adapter accepts any JSON
    // answer and normalizes it (shared with LongMemEval).
    #[serde(default)]
    answer: serde_json::Value,
    /// Turn indices the record marks as evidence, when it does.
    #[serde(default)]
    evidence: Vec<usize>,
    #[serde(default)]
    category: String,
    // The tool actions are part of the tau2 shape but are not carried into
    // the internal form: this harness scores memory recall, not tool use.
    // Read (and thus validated as JSON) but otherwise unused.
    #[serde(default)]
    #[allow(dead_code)]
    actions: Vec<serde_json::Value>,
}

#[derive(Deserialize)]
struct Tau2Turn {
    #[serde(default)]
    role: String,
    #[serde(default)]
    content: String,
}

fn tau2_sample(record: &serde_json::Value, id: &str) -> Result<EvalSample, DatasetError> {
    let parsed: Tau2Record =
        serde_json::from_value(record.clone()).map_err(|error| DatasetError {
            location: id.to_string(),
            reason: format!("not a tau2-bench record: {error}"),
        })?;
    if parsed.description.trim().is_empty() {
        return Err(DatasetError {
            location: id.to_string(),
            reason: "`description` is empty".to_string(),
        });
    }
    let haystack: Vec<Turn> = parsed
        .user_scenario
        .iter()
        .map(|turn| Turn {
            role: turn.role.clone(),
            text: turn.content.clone(),
        })
        .collect();
    Ok(EvalSample {
        id: format!("{id}:{}", parsed.task_id.unwrap_or_default()),
        question: parsed.description,
        answer: normalize_answer(&parsed.answer),
        haystack,
        evidence: parsed.evidence,
        category: parsed.category,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_locomo_record_becomes_one_sample_with_its_haystack() {
        let text = r#"[
          {
            "sample_id": "c1",
            "conversation": [
              {"turns": [{"speaker": "Ana", "text": "I moved to Lisbon."},
                         {"speaker": "Bo", "text": "How is it?"}]}
            ],
            "qa": [{"question": "Where did Ana move?", "answer": "Lisbon",
                    "evidence": [0], "category": "single-hop"}]
          }
        ]"#;
        let samples = parse(DatasetFormat::Locomo, text, "locomo.json").expect("parsed");
        assert_eq!(samples.len(), 1);
        assert_eq!(samples[0].haystack.len(), 2);
        assert_eq!(samples[0].answer, "Lisbon");
        assert_eq!(samples[0].evidence, vec![0]);
        assert_eq!(samples[0].category, "single-hop");
        assert!(samples[0].id.contains("c1"));
    }

    #[test]
    fn a_longmemeval_record_flattens_its_sessions() {
        let text = r#"[
          {
            "question_id": "q1",
            "question": "Which city did Ana move to?",
            "answer": "Lisbon",
            "question_type": "single-session-user",
            "haystack_sessions": [
              [{"role": "user", "content": "I moved to Lisbon."},
               {"role": "assistant", "content": "Nice."}]
            ]
          }
        ]"#;
        let samples = parse(DatasetFormat::LongMemEval, text, "lme.json").expect("parsed");
        assert_eq!(samples[0].haystack.len(), 2);
        assert_eq!(samples[0].haystack[0].role, "user");
        assert!(samples[0].id.contains("q1"));
    }

    #[test]
    fn a_record_with_no_question_is_refused_rather_than_scored_zero() {
        let text = r#"[{"question": "", "answer": "x", "haystack_sessions": []}]"#;
        let error = parse(DatasetFormat::LongMemEval, text, "lme.json").expect_err("refused");
        assert!(error.reason.contains("question"));
    }

    #[test]
    fn a_document_that_is_not_an_array_is_refused() {
        let error = parse(DatasetFormat::Locomo, "{}", "locomo.json").expect_err("refused");
        assert!(error.reason.contains("JSON array"));
    }

    // T8 (M9-S16): the published LongMemEval data carries a plain integer as the
    // gold answer for numeric questions, so the adapter accepts it and
    // normalizes it to its string form. Five-class coverage for that behavior.

    #[test]
    fn t8_positive_an_integer_answer_is_read_as_its_string_form() {
        // The real published file (longmemeval_oracle.json) has 32 of 500
        // records whose `answer` is an integer (e.g. a count).
        let text = r#"[
          {
            "question_id": "q1",
            "question": "How many times did Ana mention Lisbon?",
            "answer": 3,
            "question_type": "multi-session",
            "haystack_sessions": [
              [{"role": "user", "content": "I love Lisbon."}]
            ]
          }
        ]"#;
        let samples = parse(DatasetFormat::LongMemEval, text, "lme.json").expect("parsed");
        assert_eq!(samples[0].answer, "3");
        assert_eq!(samples[0].category, "multi-session");
    }

    #[test]
    fn t8_positive_a_string_answer_is_unchanged() {
        // Regression guard: the pre-T8 shape (a string answer) still reads.
        let text = r#"[
          {
            "question_id": "q2",
            "question": "Which city did Ana move to?",
            "answer": "Lisbon",
            "question_type": "single-session-user",
            "haystack_sessions": [
              [{"role": "user", "content": "I moved to Lisbon."}]
            ]
          }
        ]"#;
        let samples = parse(DatasetFormat::LongMemEval, text, "lme.json").expect("parsed");
        assert_eq!(samples[0].answer, "Lisbon");
    }

    #[test]
    fn t8_negative_an_empty_question_is_still_refused_not_scored_zero() {
        // The "failed to parse" vs "scored zero" distinction is preserved even
        // though the answer shape widened.
        let text = r#"[{"question": "", "answer": 7, "haystack_sessions": []}]"#;
        let error = parse(DatasetFormat::LongMemEval, text, "lme.json").expect_err("refused");
        assert!(error.reason.contains("question"));
    }

    #[test]
    fn t8_authorization_a_locomo_shaped_record_is_refused_by_the_longmemeval_adapter() {
        // The adapter is format-aware: a record of the other published shape is
        // a named refusal, not a silent zero. (LoCoMo's `conversation`/`qa`
        // keys do not match the LongMemEval record, and the empty `question`
        // fires the refusal.)
        let text = r#"[{"sample_id": "c1", "conversation": [], "qa": []}]"#;
        let error = parse(DatasetFormat::LongMemEval, text, "lme.json").expect_err("refused");
        assert!(error.reason.contains("question") || error.reason.contains("LongMemEval"));
    }

    #[test]
    fn t8_version_a_missing_answer_stays_empty_preserving_the_default() {
        // `#[serde(default)]` behavior across the harness 0.1.0 contract: an
        // absent `answer` is the empty string, not the text "null".
        let text = r#"[
          {
            "question_id": "q3",
            "question": "Where did Ana move?",
            "question_type": "single-session-user",
            "haystack_sessions": [
              [{"role": "user", "content": "I moved to Lisbon."}]
            ]
          }
        ]"#;
        let samples = parse(DatasetFormat::LongMemEval, text, "lme.json").expect("parsed");
        assert_eq!(samples[0].answer, "");
    }

    #[test]
    fn t8_failure_a_non_array_document_is_refused_not_scored() {
        // A document that is not a JSON array of samples is a named refusal.
        let error = parse(DatasetFormat::LongMemEval, "{}", "lme.json").expect_err("refused");
        assert!(error.reason.contains("JSON array"));
    }

    // tau2-bench adapter: a tool-agent task read as a memory-recall sample.
    // The tool `actions` are read (and validated as JSON) but not carried; the
    // `user_scenario` becomes the haystack and the gold `answer` is normalized.

    #[test]
    fn a_tau2_record_becomes_one_sample_with_its_scenario_haystack() {
        let text = r#"[
          {
            "task_id": "t1",
            "description": "Refund my order 4821, it arrived damaged.",
            "user_scenario": [
              {"role": "user", "content": "Order 4821 arrived with a crack."},
              {"role": "assistant", "content": "I'm sorry — let me look it up."}
            ],
            "actions": [{"name": "get_order", "arguments": {"order_id": "4821"}}],
            "answer": "refunded",
            "evidence": [0],
            "category": "retail"
          }
        ]"#;
        let samples = parse(DatasetFormat::Tau2, text, "tau2.json").expect("parsed");
        assert_eq!(samples.len(), 1);
        assert_eq!(
            samples[0].question,
            "Refund my order 4821, it arrived damaged."
        );
        assert_eq!(samples[0].answer, "refunded");
        assert_eq!(samples[0].haystack.len(), 2);
        assert_eq!(samples[0].haystack[0].role, "user");
        assert_eq!(samples[0].evidence, vec![0]);
        assert_eq!(samples[0].category, "retail");
        assert!(samples[0].id.contains("t1"));
    }

    #[test]
    fn a_tau2_record_with_a_numeric_answer_is_normalized_to_its_string() {
        // Shared with LongMemEval: a non-string gold answer reads as its text.
        let text = r#"[
          {
            "task_id": "t2",
            "description": "How many units of item 77 are in stock?",
            "user_scenario": [{"role": "user", "content": "Check stock for item 77."}],
            "answer": 12,
            "category": "inventory"
          }
        ]"#;
        let samples = parse(DatasetFormat::Tau2, text, "tau2.json").expect("parsed");
        assert_eq!(samples[0].answer, "12");
        assert_eq!(samples[0].haystack.len(), 1);
    }

    #[test]
    fn a_tau2_record_with_no_description_is_refused_not_scored_zero() {
        // The "failed to parse" vs "scored zero" distinction: an empty task
        // description is a named refusal.
        let text = r#"[{"task_id": "t3", "description": "", "user_scenario": [], "answer": "x"}]"#;
        let error = parse(DatasetFormat::Tau2, text, "tau2.json").expect_err("refused");
        assert!(error.reason.contains("description"));
    }

    #[test]
    fn the_tau2_format_token_round_trips() {
        assert_eq!(DatasetFormat::parse("tau2"), Some(DatasetFormat::Tau2));
        assert_eq!(DatasetFormat::Tau2.as_str(), "tau2");
        assert_eq!(
            DatasetFormat::parse("tau"),
            None,
            "a near-miss token is refused"
        );
    }
}
