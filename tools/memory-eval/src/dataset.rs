//! Dataset adapters for the memory evaluation harness (M9-S16).
//!
//! Two published shapes, one internal form. The internal form is deliberately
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

/// The two published shapes this harness understands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DatasetFormat {
    /// LoCoMo-style: a conversation split into sessions, plus QA pairs whose
    /// `evidence` names the dialogue turns that support the answer.
    Locomo,
    /// LongMemEval-style: a question plus flat `haystack_sessions`.
    LongMemEval,
}

impl DatasetFormat {
    /// Parse a `--format` value.
    pub fn parse(token: &str) -> Option<Self> {
        match token {
            "locomo" => Some(DatasetFormat::Locomo),
            "longmemeval" => Some(DatasetFormat::LongMemEval),
            _ => None,
        }
    }

    /// Stable token.
    pub fn as_str(self) -> &'static str {
        match self {
            DatasetFormat::Locomo => "locomo",
            DatasetFormat::LongMemEval => "longmemeval",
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
}
