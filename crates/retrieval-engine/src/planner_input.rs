//! W-4.4 planner input-side operations: `query_expansion`, `dedup_turns`,
//! `rewrite`.
//!
//! These are the pure, deterministic pre-processing steps that shape the raw
//! conversation and query before they reach the intent planner. Each is a
//! total, side-effect-free function so the three-operation golden is testable
//! without a model.
//!
//! Honest boundary: the planner input side did not previously exist as a
//! discrete policy; this module adds the **pure operations** the plan row
//! names, without touching the wire-level API.

/// A conversation turn (role, content).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Turn {
    /// The speaker role (e.g. "user", "assistant").
    pub role: String,
    /// The turn content.
    pub content: String,
}

/// `query_expansion`: expand one raw query into the candidate queries the
/// planner should consider — the trimmed original plus its normalised form,
/// de-duplicated (case-insensitively) so an already-normalised query yields a
/// single candidate.
pub fn query_expansion(query: &str) -> Vec<String> {
    let original = query.trim().to_string();
    let mut out: Vec<String> = Vec::new();
    if !original.is_empty() {
        out.push(original.clone());
    }
    let normalized = rewrite(&original);
    if !normalized.is_empty() && !out.iter().any(|q| q.eq_ignore_ascii_case(&normalized)) {
        out.push(normalized);
    }
    out
}

/// `rewrite`: normalise a query — trim, collapse internal whitespace runs to a
/// single space, and lowercase.
pub fn rewrite(query: &str) -> String {
    query
        .trim()
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// `dedup_turns`: remove turns that are exact duplicates of an earlier turn
/// (role + content), preserving first-seen order.
pub fn dedup_turns(turns: &[Turn]) -> Vec<Turn> {
    let mut seen: Vec<String> = Vec::new();
    let mut out: Vec<Turn> = Vec::new();
    for turn in turns {
        let key = format!("{}\u{1F}{}", turn.role, turn.content);
        if !seen.contains(&key) {
            seen.push(key);
            out.push(turn.clone());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(role: &str, content: &str) -> Turn {
        Turn {
            role: role.to_string(),
            content: content.to_string(),
        }
    }

    #[test]
    fn query_expansion_yields_trimmed_original_plus_normalised() {
        // The original is trimmed (leading/trailing only; internal runs kept);
        // the normalised form collapses whitespace and lowercases.
        let out = query_expansion("  Hello   World  ");
        assert_eq!(out, vec!["Hello   World", "hello world"]);
    }

    #[test]
    fn query_expansion_of_an_already_normalised_query_is_single() {
        let out = query_expansion("hello world");
        assert_eq!(out, vec!["hello world"]);
    }

    #[test]
    fn query_expansion_of_blank_is_empty() {
        assert!(query_expansion("   ").is_empty());
    }

    #[test]
    fn rewrite_trims_collapses_and_lowercases() {
        assert_eq!(rewrite("  Foo\t\tBAR\n  Baz  "), "foo bar baz");
    }

    #[test]
    fn dedup_turns_removes_exact_duplicates_preserving_order() {
        let out = dedup_turns(&[
            turn("user", "hi"),
            turn("assistant", "hello"),
            turn("user", "hi"),
            turn("user", "bye"),
        ]);
        assert_eq!(out.len(), 3);
        assert_eq!(out[2].content, "bye");
    }
}
