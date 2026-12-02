//! L0/L1 sidecars: abstract and overview summaries (ADR-067, M9-S06).
//!
//! Progressive disclosure needs a cheap answer before the expensive one. Each
//! record can carry two sidecars:
//!
//! - **L0 `abstract`** — one line, at most [`ABSTRACT_MAX_CHARS`];
//! - **L1 `overview`** — a bounded paragraph, at most [`OVERVIEW_MAX_CHARS`].
//!
//! Both are *derived* artefacts: [`summarise`] is deterministic and never calls a
//! model, so the sidecar can be recomputed byte-identically at any time. The
//! freshness block records how much of the record the sidecar actually saw, so a
//! caller can tell a complete summary from a sampled one.

use serde::{Deserialize, Serialize};

/// Maximum length of an L0 abstract, in characters.
pub const ABSTRACT_MAX_CHARS: usize = 200;
/// Maximum length of an L1 overview, in characters.
pub const OVERVIEW_MAX_CHARS: usize = 1_000;

/// How much of the record a sidecar saw.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Freshness {
    /// Content parts the record has (summary, key facts, body).
    pub total_entries: u32,
    /// Parts the sidecar was built from.
    pub sampled_entries: u32,
    /// Child changes the sidecar does not reflect yet.
    pub pending_child_changes: u32,
}

impl Freshness {
    /// Whether the sidecar covers everything it should.
    pub fn is_current(self) -> bool {
        self.pending_child_changes == 0 && self.total_entries == self.sampled_entries
    }
}

/// The two sidecars of one record.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SummarySidecar {
    /// Memory id the sidecars describe.
    pub memory_id: String,
    /// L0: one line.
    pub abstract_line: String,
    /// L1: bounded paragraph.
    pub overview: String,
    /// How many times the sidecar was regenerated.
    pub generation: u64,
    /// Instant of the last regeneration.
    pub generated_at: i64,
    /// Coverage of the record.
    pub freshness: Freshness,
}

impl SummarySidecar {
    /// Build a sidecar from a record's parts.
    pub fn build(
        memory_id: impl Into<String>,
        summary: &str,
        key_facts: &[String],
        body: &str,
        generated_at: i64,
        generation: u64,
    ) -> Self {
        let (abstract_line, overview, freshness) = summarise(summary, key_facts, body);
        Self {
            memory_id: memory_id.into(),
            abstract_line,
            overview,
            generation,
            generated_at,
            freshness,
        }
    }
}

/// Deterministic extractive summary of a record.
///
/// The abstract is the first sentence of the summary (or the summary itself when
/// it has none). The overview adds the key facts and the head of the body, cut at
/// a word boundary. Nothing here is model-generated, so the result is stable for
/// a given record and can be regenerated at any time.
pub fn summarise(summary: &str, key_facts: &[String], body: &str) -> (String, String, Freshness) {
    let mut total = 0u32;
    let mut sampled = 0u32;

    let summary = summary.trim();
    if !summary.is_empty() {
        total += 1;
        sampled += 1;
    }
    if !key_facts.is_empty() {
        total += 1;
        sampled += 1;
    }
    let body = body.trim();
    if !body.is_empty() {
        total += 1;
        if body.chars().count() <= OVERVIEW_MAX_CHARS {
            sampled += 1;
        }
    }

    let abstract_line = cap(first_sentence(summary), ABSTRACT_MAX_CHARS);

    let mut parts: Vec<String> = Vec::new();
    if !abstract_line.is_empty() {
        parts.push(abstract_line.clone());
    }
    if !key_facts.is_empty() {
        let facts = key_facts
            .iter()
            .map(|fact| fact.trim())
            .filter(|fact| !fact.is_empty())
            .collect::<Vec<_>>()
            .join("; ");
        if !facts.is_empty() {
            parts.push(facts);
        }
    }
    if !body.is_empty() {
        parts.push(cap(body, OVERVIEW_MAX_CHARS));
    }
    let overview = cap(&parts.join("\n\n"), OVERVIEW_MAX_CHARS);

    (
        abstract_line,
        overview,
        Freshness {
            total_entries: total,
            sampled_entries: sampled,
            pending_child_changes: 0,
        },
    )
}

/// The first sentence of `text`, or the whole text when it has no terminator.
fn first_sentence(text: &str) -> &str {
    let mut end = text.len();
    for (index, character) in text.char_indices() {
        if matches!(character, '.' | '!' | '?' | '\n') {
            end = index + character.len_utf8();
            break;
        }
    }
    text[..end].trim()
}

/// Truncate to `max` characters at a word boundary, marking the cut.
fn cap(text: &str, max: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut cut: String = text.chars().take(max).collect();
    if let Some(position) = cut.rfind(' ') {
        if position > max / 2 {
            cut.truncate(position);
        }
    }
    cut.push('…');
    cut
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_abstract_is_one_line_and_bounded() {
        let long = "the first sentence is here. ".repeat(40);
        let (abstract_line, _, _) = summarise(&long, &[], "");
        assert!(abstract_line.chars().count() <= ABSTRACT_MAX_CHARS + 1);
        assert!(abstract_line.starts_with("the first sentence is here."));
        assert!(!abstract_line.contains('\n'));
    }

    #[test]
    fn the_overview_adds_facts_and_body() {
        let (_, overview, freshness) = summarise(
            "the build uses sqlite",
            &["sqlite".to_string(), "wal".to_string()],
            "the full body text",
        );
        assert!(overview.contains("the build uses sqlite"));
        assert!(overview.contains("sqlite; wal"));
        assert!(overview.contains("the full body text"));
        assert!(overview.chars().count() <= OVERVIEW_MAX_CHARS + 1);
        assert_eq!(freshness.total_entries, 3);
        assert_eq!(freshness.sampled_entries, 3);
        assert!(freshness.is_current());
    }

    #[test]
    fn a_long_body_is_sampled_not_claimed_whole() {
        let body = "word ".repeat(OVERVIEW_MAX_CHARS);
        let (_, overview, freshness) = summarise("summary", &[], &body);
        assert!(overview.chars().count() <= OVERVIEW_MAX_CHARS + 1);
        assert_eq!(freshness.total_entries, 2);
        assert_eq!(freshness.sampled_entries, 1, "the body was truncated");
        assert!(!freshness.is_current(), "the caller can see the gap");
    }

    #[test]
    fn summarising_is_deterministic() {
        let args = ("a summary. more", vec!["fact".to_string()], "body text");
        let first = summarise(args.0, &args.1, args.2);
        let second = summarise(args.0, &args.1, args.2);
        assert_eq!(first, second, "a sidecar is reproducible byte for byte");
    }

    #[test]
    fn an_empty_record_still_produces_a_valid_sidecar() {
        let sidecar = SummarySidecar::build("mem:1", "", &[], "", 10, 1);
        assert!(sidecar.abstract_line.is_empty());
        assert!(sidecar.overview.is_empty());
        assert_eq!(sidecar.freshness.total_entries, 0);
        assert!(sidecar.freshness.is_current());
    }
}
