//! W-4.2 `find` QUICK entry: a single query, `min_score` default 0.35, and no
//! recursive navigation.
//!
//! The QUICK channel is a pure vector-score filter. It runs **one** query
//! (it never recurses into sub-queries or navigation) and keeps only the
//! candidates whose score meets the threshold. The threshold defaults to
//! [QUICK_DEFAULT_MIN_SCORE]=0.35; a caller may override it.
//!
//! Honest boundary: the existing `find` channel (code-intelligence, pure vector
//! score, no LLM) is confirmed present; this module adds the **pure policy**
//! the plan row names — the default threshold plus the single-query,
//! non-recursive contract — without touching the wire-level API.

/// The default `min_score` for the QUICK `find` entry.
pub const QUICK_DEFAULT_MIN_SCORE: f64 = 0.35;

/// A scored candidate from a single QUICK query.
#[derive(Debug, Clone, PartialEq)]
pub struct QuickCandidate {
    /// The matched id.
    pub id: String,
    /// The vector score (`0.0..=1.0`).
    pub score: f64,
}

/// The result of a QUICK find.
#[derive(Debug, Clone, PartialEq)]
pub struct QuickFindResult {
    /// The threshold that was applied (the default, or the caller's override).
    pub min_score: f64,
    /// The surviving candidates, highest score first.
    pub matches: Vec<QuickCandidate>,
}

/// A single, non-recursive QUICK find.
///
/// Filters `candidates` (the matches of exactly one query) to those with
/// `score >= threshold` (`None` -> the default 0.35) and sorts them by score
/// descending. The QUICK channel never recurses: no sub-query expansion or
/// navigation happens here — only the supplied single-query candidates are
/// filtered.
pub fn quick_find(candidates: Vec<QuickCandidate>, min_score: Option<f64>) -> QuickFindResult {
    let threshold = min_score.unwrap_or(QUICK_DEFAULT_MIN_SCORE);
    let mut matches: Vec<QuickCandidate> = candidates
        .into_iter()
        .filter(|c| c.score >= threshold)
        .collect();
    matches.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    QuickFindResult {
        min_score: threshold,
        matches,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cand(id: &str, score: f64) -> QuickCandidate {
        QuickCandidate {
            id: id.to_string(),
            score,
        }
    }

    #[test]
    fn the_default_threshold_is_0_35_and_filters_inclusively() {
        let out = quick_find(
            vec![cand("a", 0.35), cand("b", 0.349), cand("c", 0.9)],
            None,
        );
        assert_eq!(out.min_score, QUICK_DEFAULT_MIN_SCORE);
        // 0.35 is inclusive; 0.349 is dropped; sorted by score descending.
        assert_eq!(
            out.matches
                .iter()
                .map(|c| c.id.as_str())
                .collect::<Vec<_>>(),
            vec!["c", "a"]
        );
    }

    #[test]
    fn a_custom_threshold_overrides_the_default() {
        let out = quick_find(
            vec![cand("a", 0.4), cand("b", 0.6), cand("c", 0.8)],
            Some(0.5),
        );
        assert_eq!(out.min_score, 0.5);
        assert_eq!(
            out.matches
                .iter()
                .map(|c| c.id.as_str())
                .collect::<Vec<_>>(),
            vec!["c", "b"]
        );
    }

    #[test]
    fn an_empty_result_when_nothing_meets_the_threshold() {
        let out = quick_find(vec![cand("a", 0.1)], Some(0.9));
        assert!(out.matches.is_empty());
    }
}
