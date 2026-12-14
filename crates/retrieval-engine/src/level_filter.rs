//! W-4.3 level constraint (L0/L1/L2 tiered search) + metadata filter alignment.
//!
//! The tiered-search invariant: a query issued at level **L** returns *only*
//! level-L results — it never falls back to a coarser or finer level (an L0
//! query does not fall back to L2, and an L2 query does not fall back to L0).
//! The metadata filter aligns on exact key/value pairs: a candidate survives
//! only if it carries **all** of the requested pairs.
//!
//! Honest boundary: the L0/L1 sidecars (W-2.5, ADR-067) and the L0/L1/L2
//! layered-context contract are confirmed present; this module adds the **pure
//! policy** the plan row names — the level isolation plus the metadata-filter
//! alignment — without touching the wire-level API.

/// The retrieval level (L0/L1/L2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetrievalLevel {
    L0,
    L1,
    L2,
}

/// A level-tagged, metadata-carrying candidate.
#[derive(Debug, Clone, PartialEq)]
pub struct LevelCandidate {
    /// The matched id.
    pub id: String,
    /// The level it was found at.
    pub level: RetrievalLevel,
    /// Its metadata key/value pairs.
    pub metadata: Vec<(String, String)>,
}

/// The level-constrained, metadata-filtered result.
#[derive(Debug, Clone, PartialEq)]
pub struct LevelFilterResult {
    /// The level that was requested.
    pub requested_level: RetrievalLevel,
    /// The surviving candidates (only the requested level, metadata-aligned).
    pub matches: Vec<LevelCandidate>,
}

/// Filter `candidates` to the requested level (no cross-level fallback) and,
/// when `metadata` is non-empty, to those carrying **all** of the requested
/// key/value pairs.
pub fn level_filter(
    candidates: Vec<LevelCandidate>,
    level: RetrievalLevel,
    metadata: &[(String, String)],
) -> LevelFilterResult {
    let matches = candidates
        .into_iter()
        .filter(|c| c.level == level)
        .filter(|c| {
            metadata
                .iter()
                .all(|(k, v)| c.metadata.iter().any(|(ck, cv)| ck == k && cv == v))
        })
        .collect();
    LevelFilterResult {
        requested_level: level,
        matches,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cand(id: &str, level: RetrievalLevel, meta: &[(&str, &str)]) -> LevelCandidate {
        LevelCandidate {
            id: id.to_string(),
            level,
            metadata: meta
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        }
    }

    #[test]
    fn an_l0_query_returns_only_l0_and_never_falls_back_to_l2() {
        let out = level_filter(
            vec![
                cand("l0a", RetrievalLevel::L0, &[]),
                cand("l1a", RetrievalLevel::L1, &[]),
                cand("l2a", RetrievalLevel::L2, &[]),
            ],
            RetrievalLevel::L0,
            &[],
        );
        assert_eq!(
            out.matches
                .iter()
                .map(|c| c.id.as_str())
                .collect::<Vec<_>>(),
            vec!["l0a"]
        );
    }

    #[test]
    fn an_l2_query_returns_only_l2_and_never_falls_back_to_l0() {
        let out = level_filter(
            vec![
                cand("l0a", RetrievalLevel::L0, &[]),
                cand("l2a", RetrievalLevel::L2, &[]),
            ],
            RetrievalLevel::L2,
            &[],
        );
        assert_eq!(
            out.matches
                .iter()
                .map(|c| c.id.as_str())
                .collect::<Vec<_>>(),
            vec!["l2a"]
        );
    }

    #[test]
    fn the_metadata_filter_requires_all_requested_pairs() {
        let out = level_filter(
            vec![
                cand(
                    "a",
                    RetrievalLevel::L1,
                    &[("team", "platform"), ("env", "prod")],
                ),
                cand("b", RetrievalLevel::L1, &[("team", "platform")]),
                cand("c", RetrievalLevel::L1, &[("env", "prod")]),
            ],
            RetrievalLevel::L1,
            &[
                ("team".to_string(), "platform".to_string()),
                ("env".to_string(), "prod".to_string()),
            ],
        );
        // Only "a" carries both pairs.
        assert_eq!(
            out.matches
                .iter()
                .map(|c| c.id.as_str())
                .collect::<Vec<_>>(),
            vec!["a"]
        );
    }
}
