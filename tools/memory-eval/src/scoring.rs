//! Retrieval scoring (M9-S16).
//!
//! The harness measures **retrieval**, not answer generation: it has no reader
//! model, so it cannot claim a QA score. Two metrics, both defined on what the
//! system returned:
//!
//! - `hit@k` — did any of the top-k summaries contain the gold answer's tokens?
//! - `mrr` — 1/rank of the first summary that did, or 0.
//!
//! `answer_f1` is a token-overlap F1 between the gold answer and the best
//! retrieved summary. It is reported because it is the conventional number, and
//! it is reported *next to* the disclosure that no reader model was involved —
//! an F1 computed this way is a lower bound on a reader's score, never an estimate
//! of it.

/// Metrics for one sample.
#[derive(Debug, Clone, PartialEq)]
pub struct SampleScore {
    /// Whether any retrieved summary contained the gold tokens.
    pub hit: bool,
    /// Reciprocal rank of the first containing summary.
    pub reciprocal_rank: f64,
    /// Token-overlap F1 against the best retrieved summary.
    pub answer_f1: f64,
    /// How many results were retrieved.
    pub retrieved: usize,
}

/// Aggregate metrics over a run.
#[derive(Debug, Clone, PartialEq)]
pub struct Aggregate {
    /// Samples scored.
    pub samples: usize,
    /// Fraction with `hit`.
    pub hit_rate: f64,
    /// Mean reciprocal rank.
    pub mrr: f64,
    /// Mean answer F1.
    pub mean_answer_f1: f64,
}

/// Lowercase alphanumeric tokens, so punctuation and case cannot decide a match.
pub fn tokens(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(|token| token.to_lowercase())
        .collect()
}

/// Whether `text` contains every token of `answer`.
///
/// "Every" rather than "any" is deliberate: a gold answer of two content words is
/// rarely answered by a summary that happens to share one of them, and a metric
/// that rewards that is measuring the wrong thing.
pub fn contains_answer(text: &str, answer: &str) -> bool {
    let wanted = tokens(answer);
    if wanted.is_empty() {
        return false;
    }
    let haystack = tokens(text);
    wanted.iter().all(|token| haystack.contains(token))
}

/// Token-overlap F1 between `answer` and `summary`.
pub fn answer_f1(answer: &str, summary: &str) -> f64 {
    let reference = tokens(answer);
    let candidate = tokens(summary);
    if reference.is_empty() || candidate.is_empty() {
        return 0.0;
    }
    let mut matched = 0usize;
    let mut remaining = candidate.clone();
    for token in &reference {
        if let Some(position) = remaining.iter().position(|candidate| candidate == token) {
            remaining.remove(position);
            matched += 1;
        }
    }
    if matched == 0 {
        return 0.0;
    }
    let precision = matched as f64 / candidate.len() as f64;
    let recall = matched as f64 / reference.len() as f64;
    2.0 * precision * recall / (precision + recall)
}

/// Score one sample against the summaries the system returned, best first.
pub fn score(answer: &str, summaries: &[String]) -> SampleScore {
    let mut reciprocal_rank = 0.0;
    for (index, summary) in summaries.iter().enumerate() {
        if contains_answer(summary, answer) {
            reciprocal_rank = 1.0 / (index as f64 + 1.0);
            break;
        }
    }
    let answer_f1 = summaries
        .iter()
        .map(|summary| answer_f1(answer, summary))
        .fold(0.0_f64, f64::max);
    SampleScore {
        hit: reciprocal_rank > 0.0,
        reciprocal_rank,
        answer_f1,
        retrieved: summaries.len(),
    }
}

/// Score one sample against the dataset's *evidence indices* (M9-S16-T6).
///
/// When a sample names the haystack turns that support its answer, retrieval is
/// judged on whether those turns came back — not on whether some summary
/// happens to repeat the answer's words. That is the metric the dataset
/// authors defined, and it is the one that does not reward a lucky paraphrase.
/// `answer_f1` stays token overlap, because there is no reader model.
pub fn score_by_evidence(
    answer: &str,
    evidence: &[usize],
    returned_indices: &[usize],
    summaries: &[String],
) -> SampleScore {
    let mut reciprocal_rank = 0.0;
    if !evidence.is_empty() {
        for (rank, index) in returned_indices.iter().enumerate() {
            if evidence.contains(index) {
                reciprocal_rank = 1.0 / (rank as f64 + 1.0);
                break;
            }
        }
    } else {
        return score(answer, summaries);
    }
    let answer_f1 = summaries
        .iter()
        .map(|summary| answer_f1(answer, summary))
        .fold(0.0_f64, f64::max);
    SampleScore {
        hit: reciprocal_rank > 0.0,
        reciprocal_rank,
        answer_f1,
        retrieved: summaries.len(),
    }
}

/// Aggregate per-sample scores.
pub fn aggregate(scores: &[SampleScore]) -> Aggregate {
    if scores.is_empty() {
        return Aggregate {
            samples: 0,
            hit_rate: 0.0,
            mrr: 0.0,
            mean_answer_f1: 0.0,
        };
    }
    let count = scores.len() as f64;
    Aggregate {
        samples: scores.len(),
        hit_rate: scores.iter().filter(|score| score.hit).count() as f64 / count,
        mrr: scores
            .iter()
            .map(|score| score.reciprocal_rank)
            .sum::<f64>()
            / count,
        mean_answer_f1: scores.iter().map(|score| score.answer_f1).sum::<f64>() / count,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_must_be_fully_present_to_count_as_a_hit() {
        assert!(contains_answer("Ana moved to Lisbon last year", "Lisbon"));
        assert!(!contains_answer("Ana moved to Porto", "Lisbon"));
        assert!(!contains_answer("Lisbon is nice", "moved to Lisbon"));
    }

    #[test]
    fn a_hit_at_rank_two_scores_one_half() {
        let summaries = vec![
            "unrelated text".to_string(),
            "Ana moved to Lisbon".to_string(),
        ];
        let scored = score("Lisbon", &summaries);
        assert!(scored.hit);
        assert!((scored.reciprocal_rank - 0.5).abs() < 1e-9);
        assert_eq!(scored.retrieved, 2);
    }

    #[test]
    fn no_hit_scores_zero_rather_than_failing() {
        let scored = score("Lisbon", &["Porto was lovely".to_string()]);
        assert!(!scored.hit);
        assert_eq!(scored.reciprocal_rank, 0.0);
    }

    #[test]
    fn f1_is_symmetric_in_overlap_not_in_length() {
        assert!((answer_f1("Lisbon", "Lisbon") - 1.0).abs() < 1e-9);
        // One of four candidate tokens matches one of one reference tokens.
        let partial = answer_f1("Lisbon", "Lisbon is a city in Portugal");
        assert!(partial > 0.0 && partial < 1.0);
        assert_eq!(answer_f1("Lisbon", "Paris"), 0.0);
    }

    #[test]
    fn an_empty_run_aggregates_to_zero_instead_of_dividing_by_zero() {
        let aggregate = aggregate(&[]);
        assert_eq!(aggregate.samples, 0);
        assert_eq!(aggregate.hit_rate, 0.0);
    }

    #[test]
    fn mc_eval_t6_evidence_indices_decide_the_hit_when_present() {
        // The retrieved summary happens to contain the answer word but is not
        // the evidence turn: retrieval is judged on the evidence, so this is a
        // miss at that rank.
        let summaries = vec![
            "user: Lisbon is a city".to_string(),
            "assistant: the trip was in spring".to_string(),
        ];
        let scored = score_by_evidence("Lisbon", &[1], &[0, 1], &summaries);
        assert!(scored.hit, "evidence turn 1 was retrieved at rank 2");
        assert!((scored.reciprocal_rank - 0.5).abs() < 1e-9);

        // No evidence retrieved.
        let missed = score_by_evidence("Lisbon", &[7], &[0, 1], &summaries);
        assert!(!missed.hit);
        assert_eq!(missed.reciprocal_rank, 0.0);
    }

    #[test]
    fn mc_eval_t6_a_sample_without_evidence_falls_back_to_answer_matching() {
        let summaries = vec!["user: we moved to Lisbon".to_string()];
        let scored = score_by_evidence("Lisbon", &[], &[0], &summaries);
        assert!(scored.hit);
        assert!((scored.reciprocal_rank - 1.0).abs() < 1e-9);
    }
}
