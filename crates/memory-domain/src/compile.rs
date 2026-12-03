//! Context compilation: turn stored memory into a readable artifact (M9-S16).
//!
//! Three shapes, all deterministic:
//!
//! - `wiki` — one section per memory kind, newest record first;
//! - `knowledge_graph` — nodes from records, edges from shared key facts;
//! - `daily_report` — one section per UTC day, newest day first.
//!
//! Determinism is the point. A compilation that depends on a model cannot be
//! reproduced from the store, diffed against the previous one, or audited. Every
//! section carries the ids of the records it was built from, so "where did this
//! line come from?" has an answer per line, not per document.

use std::collections::BTreeMap;

use crate::reconsolidation::MemoryRecord;
use crate::time::format_rfc3339;

/// Which compilation to produce.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CompileKind {
    /// Prose grouped by memory kind.
    Wiki,
    /// Nodes and edges derived from key facts.
    KnowledgeGraph,
    /// One section per UTC day.
    DailyReport,
}

impl CompileKind {
    /// Stable wire token.
    pub fn as_str(self) -> &'static str {
        match self {
            CompileKind::Wiki => "wiki",
            CompileKind::KnowledgeGraph => "knowledge_graph",
            CompileKind::DailyReport => "daily_report",
        }
    }

    /// Parse a wire token.
    pub fn parse(token: &str) -> Option<Self> {
        match token {
            "wiki" => Some(CompileKind::Wiki),
            "knowledge_graph" => Some(CompileKind::KnowledgeGraph),
            "daily_report" => Some(CompileKind::DailyReport),
            _ => None,
        }
    }
}

/// One record offered to the compiler.
///
/// `kind` lives on the store's item, not on the record's revisions, so it has to
/// be carried alongside: a wiki grouped by an invented kind would be a claim the
/// store cannot back.
#[derive(Debug, Clone, PartialEq)]
pub struct CompileRecord {
    /// Memory id.
    pub id: String,
    /// Kind token (`working` / `episodic` / `semantic` / `procedural`).
    pub kind: String,
    /// The record and its revisions.
    pub record: MemoryRecord,
}

/// One record the compilation consulted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledSource {
    /// Memory id.
    pub memory_id: String,
    /// Kind token.
    pub kind: String,
    /// Head revision cited.
    pub revision: u64,
}

/// One section of a compiled document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledSection {
    /// Heading text.
    pub heading: String,
    /// Body (markdown).
    pub body: String,
    /// Records this section was built from. Never empty: a section with no source
    /// is an assertion the store cannot back.
    pub source_ids: Vec<String>,
}

/// A compiled context document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledContext {
    /// Shape compiled.
    pub kind: CompileKind,
    /// Title, naming the shape and the number of records used.
    pub title: String,
    /// Sections, in the order the reader should see them.
    pub sections: Vec<CompiledSection>,
    /// Every record consulted, deduplicated, in id order.
    pub sources: Vec<CompiledSource>,
    /// Records in the window the compiler did not use, because of the budget.
    pub skipped: u32,
}

impl CompiledContext {
    /// The artifact body: a title and the sections, as markdown.
    pub fn render(&self) -> String {
        let mut out = format!("# {}\n\n", self.title);
        if self.sections.is_empty() {
            // An empty compilation says so: an empty string would look like a
            // successful compilation of nothing.
            out.push_str("_No records matched this window._\n");
            return out;
        }
        for section in &self.sections {
            out.push_str(&format!("## {}\n\n{}\n\n", section.heading, section.body));
            out.push_str(&format!("_Sources: {}_\n\n", section.source_ids.join(", ")));
        }
        out
    }

    /// Every id the compilation cited, in first-citation order.
    pub fn cited(&self) -> Vec<String> {
        let mut seen: Vec<String> = Vec::new();
        for section in &self.sections {
            for id in &section.source_ids {
                if !seen.contains(id) {
                    seen.push(id.clone());
                }
            }
        }
        seen
    }
}

/// Compile `records` into `kind`, keeping at most `max_items` records.
///
/// The budget bounds the work and the artifact, not the window: a caller that
/// asks for everything since Monday and a small document gets the newest records
/// and a `skipped` count that says how many it did not see.
pub fn compile(kind: CompileKind, records: &[CompileRecord], max_items: usize) -> CompiledContext {
    // Newest first, then by id, so the artifact is stable across runs even when
    // two records share an instant (a batch write does).
    let mut ordered: Vec<&CompileRecord> = records.iter().collect();
    ordered.sort_by(|a, b| {
        b.record
            .head()
            .created_at
            .cmp(&a.record.head().created_at)
            .then_with(|| a.id.cmp(&b.id))
    });
    let total = ordered.len();
    let kept: Vec<&CompileRecord> = ordered.into_iter().take(max_items).collect();
    let skipped = (total - kept.len()) as u32;

    let mut sources: Vec<CompiledSource> = kept
        .iter()
        .map(|entry| CompiledSource {
            memory_id: entry.id.clone(),
            kind: entry.kind.clone(),
            revision: entry.record.head().revision,
        })
        .collect();
    sources.sort_by(|a, b| a.memory_id.cmp(&b.memory_id));

    let sections = match kind {
        CompileKind::Wiki => compile_wiki(&kept),
        CompileKind::DailyReport => compile_daily(&kept),
        CompileKind::KnowledgeGraph => compile_graph(&kept),
    };
    CompiledContext {
        kind,
        title: format!("{} ({} records)", title_for(kind), kept.len()),
        sections,
        sources,
        skipped,
    }
}

fn title_for(kind: CompileKind) -> &'static str {
    match kind {
        CompileKind::Wiki => "Memory wiki",
        CompileKind::KnowledgeGraph => "Memory knowledge graph",
        CompileKind::DailyReport => "Memory daily report",
    }
}

fn compile_wiki(records: &[&CompileRecord]) -> Vec<CompiledSection> {
    let mut groups: BTreeMap<&str, Vec<&CompileRecord>> = BTreeMap::new();
    for entry in records {
        groups.entry(entry.kind.as_str()).or_default().push(entry);
    }
    groups
        .into_iter()
        .map(|(heading, entries)| CompiledSection {
            heading: heading.to_string(),
            body: entries
                .iter()
                .map(|entry| format!("- **{}** - {}", entry.id, entry.record.head().summary))
                .collect::<Vec<_>>()
                .join("\n"),
            source_ids: entries.iter().map(|entry| entry.id.clone()).collect(),
        })
        .collect()
}

fn compile_daily(records: &[&CompileRecord]) -> Vec<CompiledSection> {
    let mut groups: BTreeMap<i64, Vec<&CompileRecord>> = BTreeMap::new();
    for entry in records {
        let day = entry.record.head().created_at.div_euclid(86_400);
        groups.entry(day).or_default().push(entry);
    }
    let mut days: Vec<(i64, Vec<&CompileRecord>)> = groups.into_iter().collect();
    days.sort_by_key(|entry| std::cmp::Reverse(entry.0));
    days.into_iter()
        .map(|(day, entries)| CompiledSection {
            heading: format_rfc3339(day * 86_400),
            body: entries
                .iter()
                .map(|entry| format!("- `{}` {}", entry.id, entry.record.head().summary))
                .collect::<Vec<_>>()
                .join("\n"),
            source_ids: entries.iter().map(|entry| entry.id.clone()).collect(),
        })
        .collect()
}

fn compile_graph(records: &[&CompileRecord]) -> Vec<CompiledSection> {
    // A node per record and one edge per shared key fact: a fact is the only
    // relation the store already holds for every record, so the graph is derived
    // from it rather than invented.
    if records.is_empty() {
        // A graph of nothing has no nodes. Emitting an empty `Nodes` section would
        // be a section that cites no source, which the renderer would then print
        // as a successful compilation of zero records.
        return Vec::new();
    }
    let mut by_fact: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for entry in records {
        for fact in &entry.record.head().key_facts {
            by_fact
                .entry(fact.clone())
                .or_default()
                .push(entry.id.clone());
        }
    }
    let mut sections = vec![CompiledSection {
        heading: "Nodes".to_string(),
        body: records
            .iter()
            .map(|entry| {
                let head = entry.record.head();
                format!("- `{}` r{} - {}", entry.id, head.revision, head.summary)
            })
            .collect::<Vec<_>>()
            .join("\n"),
        source_ids: records.iter().map(|entry| entry.id.clone()).collect(),
    }];
    let mut edges: Vec<(String, Vec<String>)> = by_fact
        .into_iter()
        .filter(|(_, ids)| ids.len() > 1)
        .map(|(fact, mut ids)| {
            // Sorted, so the edge list does not depend on the input order.
            ids.sort();
            (fact, ids)
        })
        .collect();
    edges.sort();
    if !edges.is_empty() {
        let mut cited: Vec<String> = Vec::new();
        for (_, ids) in &edges {
            for id in ids.iter() {
                if !cited.contains(id) {
                    cited.push(id.clone());
                }
            }
        }
        cited.sort();
        sections.push(CompiledSection {
            heading: "Edges".to_string(),
            body: edges
                .iter()
                .map(|(fact, ids)| format!("- `{}` connects {}", fact, ids.join(", ")))
                .collect::<Vec<_>>()
                .join("\n"),
            source_ids: cited,
        });
    }
    sections
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::MemoryPatch;

    fn record(id: &str, kind: &str, summary: &str, at: i64, facts: Vec<&str>) -> CompileRecord {
        let mut stored = MemoryRecord::new(
            id,
            summary,
            format!("{summary} body"),
            Vec::new(),
            at,
            "tester",
        );
        if !facts.is_empty() {
            stored
                .append(
                    &MemoryPatch {
                        key_facts: Some(facts.into_iter().map(str::to_string).collect()),
                        ..MemoryPatch::default()
                    },
                    Vec::new(),
                    at,
                    "tester",
                )
                .expect("key facts are a valid patch");
        }
        CompileRecord {
            id: id.to_string(),
            kind: kind.to_string(),
            record: stored,
        }
    }

    #[test]
    fn every_section_names_the_records_it_used() {
        let records = vec![
            record(
                "m1",
                "semantic",
                "the build uses sqlite",
                100,
                vec!["sqlite"],
            ),
            record("m2", "episodic", "the build is fast", 200, vec!["sqlite"]),
        ];
        for kind in [
            CompileKind::Wiki,
            CompileKind::KnowledgeGraph,
            CompileKind::DailyReport,
        ] {
            let compiled = compile(kind, &records, 10);
            assert!(!compiled.sections.is_empty(), "{}", kind.as_str());
            for section in &compiled.sections {
                assert!(
                    !section.source_ids.is_empty(),
                    "{} produced a section with no source",
                    kind.as_str()
                );
            }
            assert_eq!(compiled.cited().len(), 2, "{}", kind.as_str());
        }
    }

    #[test]
    fn a_wiki_groups_by_the_kind_the_store_reports() {
        let records = vec![
            record("m1", "semantic", "a", 100, Vec::new()),
            record("m2", "episodic", "b", 200, Vec::new()),
            record("m3", "semantic", "c", 300, Vec::new()),
        ];
        let compiled = compile(CompileKind::Wiki, &records, 10);
        let headings: Vec<&str> = compiled
            .sections
            .iter()
            .map(|section| section.heading.as_str())
            .collect();
        assert_eq!(headings, vec!["episodic", "semantic"]);
        let semantic = compiled
            .sections
            .iter()
            .find(|section| section.heading == "semantic")
            .expect("semantic");
        // Newest first inside the group.
        assert!(semantic.body.find("m3").unwrap() < semantic.body.find("m1").unwrap());
    }

    #[test]
    fn the_newest_records_survive_a_small_budget_and_the_rest_are_counted() {
        let records = vec![
            record("m1", "semantic", "oldest", 100, Vec::new()),
            record("m2", "semantic", "newest", 300, Vec::new()),
            record("m3", "semantic", "middle", 200, Vec::new()),
        ];
        let compiled = compile(CompileKind::DailyReport, &records, 2);
        assert_eq!(compiled.skipped, 1);
        assert_eq!(compiled.sources.len(), 2);
        assert!(compiled.render().contains("newest"));
        assert!(!compiled.render().contains("oldest"));
    }

    #[test]
    fn an_empty_compilation_says_so_rather_than_rendering_nothing() {
        for kind in [
            CompileKind::Wiki,
            CompileKind::KnowledgeGraph,
            CompileKind::DailyReport,
        ] {
            let compiled = compile(kind, &[], 10);
            assert!(
                compiled.sections.is_empty(),
                "{} emitted a section for an empty store",
                kind.as_str()
            );
            assert!(compiled.sources.is_empty());
            assert!(compiled.render().contains("No records matched"));
        }
    }

    #[test]
    fn the_graph_only_draws_an_edge_for_a_shared_fact() {
        let records = vec![
            record("m1", "semantic", "a", 1, vec!["sqlite"]),
            record("m2", "semantic", "b", 2, vec!["sqlite"]),
            record("m3", "semantic", "c", 3, vec!["postgres"]),
        ];
        let compiled = compile(CompileKind::KnowledgeGraph, &records, 10);
        let edges = compiled
            .sections
            .iter()
            .find(|section| section.heading == "Edges")
            .expect("edges");
        assert!(edges.body.contains("sqlite"));
        assert!(!edges.body.contains("postgres"));
        assert_eq!(edges.source_ids, vec!["m1".to_string(), "m2".to_string()]);
    }
}
