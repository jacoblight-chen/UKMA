//! W-3.9 (ADR-INT-013, U5): the dynamic-boundary report.
//!
//! Complements INV-11: the level labels answer "this is synthetic",
//! this report answers "what is intentionally not done" — a
//! per-synthesizer honest enumeration of the dispatch mechanisms that do
//! not converge statically (the unconverged boundary), plus the per-run
//! statistics (how many edges were produced, and how many of them left
//! the destination unresolved — i.e. did not converge on *this* corpus).
//!
//! INV-11 honesty: a reported edge is never `static_exact`; the report
//! therefore never masquerades a synthesized link for a static one. The
//! report is deterministic: the same synthesizer set and the same
//! context yield a byte-equal report (idempotent re-runs).

use crate::EdgeResolution;

use super::{LanguageSynthesizer, SynthesisContext, SynthesizedEdge};

/// A dispatch mechanism a synthesizer intentionally does not resolve
/// statically (W-3.9, ADR-INT-013).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct UnconvergedDispatch {
    /// Canonical mechanism name (e.g. `computed_event_key`).
    pub mechanism: String,
    /// The honest reason it does not converge statically.
    pub reason: String,
}

impl UnconvergedDispatch {
    /// Construct a mechanism entry.
    pub fn new(mechanism: impl Into<String>, reason: impl Into<String>) -> Self {
        Self {
            mechanism: mechanism.into(),
            reason: reason.into(),
        }
    }
}

/// One per-synthesizer boundary entry: the territory annotation plus the
/// run statistics.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SynthesizerBoundary {
    /// Synthesizer id (the territory key).
    pub id: String,
    /// Territory annotation — the dispatch surface this synthesizer owns.
    pub territory: String,
    /// The mechanisms this synthesizer intentionally does not resolve
    /// statically (the honest unconverged list).
    pub unconverged: Vec<UnconvergedDispatch>,
    /// Edges this synthesizer produced in this run.
    pub edges: usize,
    /// Edges produced in this run whose destination did not resolve
    /// (unconverged here; INV-11: `unresolved`, never `static_exact`).
    pub unresolved: usize,
}

/// The dynamic-boundary report (W-3.9, ADR-INT-013, U5).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DynamicBoundaryReport {
    /// One entry per synthesizer (deterministic order).
    pub synthesizers: Vec<SynthesizerBoundary>,
    /// Total synthesized edges across the run.
    pub total_edges: usize,
    /// Total unresolved (unconverged on this corpus) edges.
    pub total_unresolved: usize,
}

/// A boundary run: the report plus the full-pass edges, so a caller can
/// assert INV-11 against the actual edges.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoundaryRun {
    /// The boundary report (the shape golden).
    pub report: DynamicBoundaryReport,
    /// Edges produced by the full pass (all level-labeled).
    pub edges: Vec<SynthesizedEdge>,
}

impl BoundaryRun {
    /// INV-11 cross-check: no reported edge masquerades as
    /// `static_exact`.
    pub fn inv11_holds(&self) -> bool {
        self.edges
            .iter()
            .all(|edge| edge.resolution() != EdgeResolution::StaticExact)
    }
}

/// Build the dynamic-boundary report: run each synthesizer in a full
/// (unbudgeted) pass, collect the edges, and merge them with the
/// per-synthesizer territory annotations. Deterministic: the same
/// synthesizer set and context yield an equal report and edge list.
pub fn dynamic_boundary_run(
    synthesizers: &[Box<dyn LanguageSynthesizer>],
    ctx: &SynthesisContext<'_>,
) -> BoundaryRun {
    let mut report = DynamicBoundaryReport {
        synthesizers: Vec::new(),
        total_edges: 0,
        total_unresolved: 0,
    };
    let mut edges: Vec<SynthesizedEdge> = Vec::new();
    for synthesizer in synthesizers {
        let synth_edges = synthesizer.synthesize(ctx);
        let unresolved = synth_edges.iter().filter(|edge| !edge.resolved).count();
        report.total_edges += synth_edges.len();
        report.total_unresolved += unresolved;
        report.synthesizers.push(SynthesizerBoundary {
            id: synthesizer.id().to_string(),
            territory: synthesizer.territory(),
            unconverged: synthesizer.unconverged(),
            edges: synth_edges.len(),
            unresolved,
        });
        edges.extend(synth_edges);
    }
    BoundaryRun { report, edges }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CodeEdgeKind, EdgeResolution, Symbol, SymbolKind};

    fn symbol(path: &str, name: &str) -> Symbol {
        Symbol {
            id: format!("{path}::{name}"),
            name: name.to_string(),
            qualified_name: format!("{path}::{name}"),
            kind: SymbolKind::Function,
            definition: crate::CodeLocation {
                file_id: format!("file:{path}"),
                revision: "rev".to_string(),
                line_start: 1,
                line_end: 2,
                qualified_name: Some(format!("{path}::{name}")),
            },
            language: "javascript".to_string(),
            resolution: crate::Resolution::Resolved,
            signature: None,
            visibility: None,
            evidence_ids: Vec::new(),
        }
    }

    /// A test synthesizer with a custom territory annotation.
    struct CustomSynthesizer;

    impl LanguageSynthesizer for CustomSynthesizer {
        fn id(&self) -> &'static str {
            "custom"
        }

        fn synthesize(&self, _ctx: &SynthesisContext<'_>) -> Vec<SynthesizedEdge> {
            vec![SynthesizedEdge {
                source: "custom::m".to_string(),
                target: None,
                kind: CodeEdgeKind::References,
                level: crate::synthesis::SynthesisLevel::CallbackSynthesized,
                resolved: false,
            }]
        }

        fn territory(&self) -> String {
            "custom dispatch surface".to_string()
        }

        fn unconverged(&self) -> Vec<UnconvergedDispatch> {
            vec![UnconvergedDispatch::new(
                "runtime_lookup",
                "the destination is chosen at runtime",
            )]
        }
    }

    #[test]
    fn a_custom_synthesizer_carries_its_territory_annotation() {
        let symbols = vec![symbol("a.rs", "h")];
        let map: std::collections::BTreeMap<String, Symbol> =
            symbols.into_iter().map(|s| (s.id.clone(), s)).collect();
        let files = vec![(
            "a.js".to_string(),
            "javascript".to_string(),
            "x.on('k', h)".to_string(),
        )];
        let ctx = SynthesisContext {
            symbols: &map,
            files: &files,
        };
        let set = vec![Box::new(CustomSynthesizer) as Box<dyn LanguageSynthesizer>];
        let run = dynamic_boundary_run(&set, &ctx);
        assert_eq!(run.report.synthesizers.len(), 1);
        assert_eq!(
            run.report.synthesizers[0].territory,
            "custom dispatch surface"
        );
        assert_eq!(
            run.report.synthesizers[0].unconverged[0].mechanism,
            "runtime_lookup"
        );
        assert_eq!(run.report.total_unresolved, 1);
        assert!(run.inv11_holds());
    }

    #[test]
    fn a_plain_corpus_yields_zero_edges_but_a_full_annotation() {
        let map: std::collections::BTreeMap<String, Symbol> = std::collections::BTreeMap::new();
        let files = vec![(
            "plain.js".to_string(),
            "javascript".to_string(),
            "function hello() {\n    return 1;\n}\n".to_string(),
        )];
        let ctx = SynthesisContext {
            symbols: &map,
            files: &files,
        };
        let set =
            vec![Box::new(crate::synthesis::CallbackSynthesizer) as Box<dyn LanguageSynthesizer>];
        let run = dynamic_boundary_run(&set, &ctx);
        assert_eq!(run.report.total_edges, 0);
        assert_eq!(run.report.total_unresolved, 0);
        assert_eq!(run.report.synthesizers.len(), 1);
        assert!(!run.report.synthesizers[0].unconverged.is_empty());
        assert!(run.inv11_holds());
    }

    #[test]
    fn the_report_is_idempotent() {
        let map: std::collections::BTreeMap<String, Symbol> = std::collections::BTreeMap::new();
        let files = vec![
            (
                "a.js".to_string(),
                "javascript".to_string(),
                "el.addEventListener('click', h);\n".to_string(),
            ),
            (
                "b.go".to_string(),
                "go".to_string(),
                "x.handler = func() { return; }\n".to_string(),
            ),
        ];
        let ctx = SynthesisContext {
            symbols: &map,
            files: &files,
        };
        let set = vec![
            Box::new(crate::synthesis::CallbackSynthesizer) as Box<dyn LanguageSynthesizer>,
            Box::new(crate::synthesis::EventEmitterSynthesizer) as Box<dyn LanguageSynthesizer>,
        ];
        let first = dynamic_boundary_run(&set, &ctx);
        let second = dynamic_boundary_run(&set, &ctx);
        assert_eq!(first.report, second.report);
        assert_eq!(first.edges, second.edges);
    }

    #[test]
    fn an_unresolved_edge_is_counted_never_silently_dropped() {
        let map: std::collections::BTreeMap<String, Symbol> = std::collections::BTreeMap::new();
        let files = vec![(
            "b.go".to_string(),
            "go".to_string(),
            "x.handler = func() { return; }\n".to_string(),
        )];
        let ctx = SynthesisContext {
            symbols: &map,
            files: &files,
        };
        let set =
            vec![Box::new(crate::synthesis::CallbackSynthesizer) as Box<dyn LanguageSynthesizer>];
        let run = dynamic_boundary_run(&set, &ctx);
        assert_eq!(run.report.total_edges, 1);
        assert_eq!(run.report.total_unresolved, 1);
        assert_eq!(run.edges[0].resolution(), EdgeResolution::Unresolved);
        assert!(run.edges[0].target.is_none());
        assert!(run.inv11_holds());
    }
}
