//! W-3.9 (ADR-INT-013, U5): the dynamic-boundary report.
//!
//! Complements INV-11: the level labels answer "this is synthetic", the
//! report answers "what is intentionally not done" — a per-synthesizer
//! honest enumeration of the dispatch mechanisms that do not converge
//! statically, plus the per-run statistics (produced edges, unresolved
//! edges). The report is deterministic (byte-equal re-runs), and a
//! reported edge never masquerades as `static_exact`.
//!
//! No registered operation carries this report: the frozen 291-op
//! registry (SCHEMA_CLOSED) has no synthesis / boundary-report operation,
//! so the report lives at the synthesis layer (service-level API), not
//! as an operation. These goldens prove the shape of the report.

use std::collections::BTreeMap;

use code_intelligence::synthesis::{
    default_synthesizers, dynamic_boundary_run, CallbackSynthesizer, EventEmitterSynthesizer,
    LanguageSynthesizer, SynthesisContext, SynthesisLevel, SynthesizedEdge, UnconvergedDispatch,
};
use code_intelligence::{
    CodeEdgeKind, CodeLocation, EdgeResolution, Resolution, Symbol, SymbolKind,
};

/// A resolvable handler symbol.
fn symbol(path: &str, name: &str) -> Symbol {
    Symbol {
        id: format!("{path}::{name}"),
        name: name.to_string(),
        qualified_name: format!("{path}::{name}"),
        kind: SymbolKind::Function,
        definition: CodeLocation {
            file_id: format!("file:{path}"),
            revision: "rev".to_string(),
            line_start: 1,
            line_end: 2,
            qualified_name: Some(format!("{path}::{name}")),
        },
        language: "javascript".to_string(),
        resolution: Resolution::Resolved,
        signature: None,
        visibility: None,
        evidence_ids: Vec::new(),
    }
}

/// The corpus: literal markers that converge, computed markers that must
/// not (never guessed), and a Go func-field whose target does not
/// resolve (counted, never silently dropped).
const JS: &str = "\
el.addEventListener('click', handleClick);
emitter.emit('evt');
emitter.on('evt', onEvt);
emitter.emit(mkKey());
el.addEventListener(computedEvent, mystery);
invoke('ghost');
";
const GO: &str = "x.handler = func() { return; }\n";
const PLAIN: &str = "function hello() {\n    return 1;\n}\n";

/// A corpus: the symbol map plus the per-file raw source
/// `(path, language, content)`.
type Corpus = (BTreeMap<String, Symbol>, Vec<(String, String, String)>);

fn corpus(symbols: &[&str]) -> Corpus {
    let map: BTreeMap<String, Symbol> = symbols
        .iter()
        .map(|name| {
            let symbol = symbol("src.js", name);
            (symbol.id.clone(), symbol)
        })
        .collect();
    let files = vec![
        (
            "src/events.js".to_string(),
            "javascript".to_string(),
            JS.to_string(),
        ),
        (
            "src/handler.go".to_string(),
            "go".to_string(),
            GO.to_string(),
        ),
    ];
    (map, files)
}

fn plain_corpus() -> Corpus {
    (
        BTreeMap::new(),
        vec![(
            "src/plain.js".to_string(),
            "javascript".to_string(),
            PLAIN.to_string(),
        )],
    )
}

// ---------------------------------------------------------------------------
// 1. Report shape golden (the full default synthesizer set).
// ---------------------------------------------------------------------------

#[test]
fn boundary_report_shape_golden() {
    let (map, files) = corpus(&["handleClick", "onEvt"]);
    let ctx = SynthesisContext {
        symbols: &map,
        files: &files,
    };
    let set = default_synthesizers();
    let run = dynamic_boundary_run(&set, &ctx);

    // One entry per synthesizer, deterministic order.
    assert_eq!(run.report.synthesizers.len(), set.len());
    for entry in &run.report.synthesizers {
        assert!(!entry.id.is_empty(), "synthesizer id must be set");
        assert!(!entry.territory.is_empty(), "territory must be annotated");
        assert!(
            !entry.unconverged.is_empty(),
            "every synthesizer lists its unconverged mechanisms"
        );
        for mechanism in &entry.unconverged {
            assert!(!mechanism.mechanism.is_empty());
            assert!(!mechanism.reason.is_empty());
        }
    }
    // Per-synthesizer stats reconcile with the totals.
    assert_eq!(run.report.total_edges, run.edges.len());
    let per_synthesizer_edges: usize = run
        .report
        .synthesizers
        .iter()
        .map(|entry| entry.edges)
        .sum();
    assert_eq!(per_synthesizer_edges, run.report.total_edges);
    let per_synthesizer_unresolved: usize = run
        .report
        .synthesizers
        .iter()
        .map(|entry| entry.unresolved)
        .sum();
    assert_eq!(per_synthesizer_unresolved, run.report.total_unresolved);
    // The corpus converges at least: the callback, the emit/on pair,
    // and the Go func field.
    assert!(
        run.report.total_edges >= 3,
        "the three literal markers must converge, got {}",
        run.report.total_edges
    );
    assert!(
        run.report.total_unresolved >= 1,
        "the Go func field is unresolved"
    );
    // The event-emitter entry carries its refined mechanism.
    let emitter = run
        .report
        .synthesizers
        .iter()
        .find(|entry| entry.id == "event-emitter")
        .expect("the event-emitter entry is present");
    assert!(
        emitter
            .unconverged
            .iter()
            .any(|m| m.mechanism == "computed_event_key"),
        "the event-emitter must list computed_event_key"
    );
    // Computed destinations are never guessed (no edge names them).
    for edge in &run.edges {
        assert!(
            !edge.source.contains("mkKey"),
            "computed key is never guessed"
        );
        assert!(
            !edge.source.contains("computedEvent"),
            "computed key is never guessed"
        );
    }
    assert!(run.inv11_holds());
}

// ---------------------------------------------------------------------------
// 2. INV-11: the report never masquerades as static_exact.
// ---------------------------------------------------------------------------

#[test]
fn boundary_report_does_not_masquerade_static_exact() {
    let (map, files) = corpus(&["handleClick", "onEvt"]);
    let ctx = SynthesisContext {
        symbols: &map,
        files: &files,
    };
    let set = default_synthesizers();
    let run = dynamic_boundary_run(&set, &ctx);
    assert!(!run.edges.is_empty(), "the corpus must produce edges");
    for edge in &run.edges {
        assert_ne!(
            edge.resolution(),
            EdgeResolution::StaticExact,
            "INV-11: a synthesized edge is never static_exact"
        );
        assert!(
            edge.resolution() == EdgeResolution::StaticPossible
                || edge.resolution() == EdgeResolution::Unresolved,
            "a synthesized edge is static_possible or unresolved"
        );
    }
    assert!(run.inv11_holds());
}

// ---------------------------------------------------------------------------
// 3. Unconverged dispatch is honest (literal-only, computed never guessed).
// ---------------------------------------------------------------------------

#[test]
fn unconverged_dispatch_is_honest() {
    let mut map: BTreeMap<String, Symbol> = BTreeMap::new();
    for name in ["handleClick", "onEvt"] {
        let symbol = symbol("src.js", name);
        map.insert(symbol.id.clone(), symbol);
    }
    let files = vec![(
        "src/events.js".to_string(),
        "javascript".to_string(),
        JS.to_string(),
    )];
    let ctx = SynthesisContext {
        symbols: &map,
        files: &files,
    };
    let set: Vec<Box<dyn LanguageSynthesizer>> = vec![
        Box::new(CallbackSynthesizer),
        Box::new(EventEmitterSynthesizer),
    ];
    let run = dynamic_boundary_run(&set, &ctx);

    // Exactly the literal markers converge: addEventListener + the .on(
    // pair (the callback synthesizer matches it too) + the emit/on pair.
    assert_eq!(run.report.total_edges, 3);
    assert_eq!(run.report.total_unresolved, 0);
    let callback = run
        .report
        .synthesizers
        .iter()
        .find(|entry| entry.id == "callback")
        .expect("the callback entry is present");
    assert_eq!(callback.edges, 2);
    let emitter = run
        .report
        .synthesizers
        .iter()
        .find(|entry| entry.id == "event-emitter")
        .expect("the event-emitter entry is present");
    assert_eq!(emitter.edges, 1);
    assert_eq!(emitter.unresolved, 0);
    // The unconverged list names the mechanism that was not done.
    assert!(emitter
        .unconverged
        .iter()
        .any(|m| m.mechanism == "computed_event_key"));
    for edge in &run.edges {
        assert!(edge.resolved, "only literal markers converge here");
        assert!(!edge.source.contains("mkKey"));
        assert!(!edge.source.contains("computedEvent"));
    }
}

// ---------------------------------------------------------------------------
// 4. Unresolved edges are counted, never silently dropped.
// ---------------------------------------------------------------------------

#[test]
fn unresolved_edges_are_counted_not_hidden() {
    let map: BTreeMap<String, Symbol> = BTreeMap::new();
    let files = vec![(
        "src/handler.go".to_string(),
        "go".to_string(),
        GO.to_string(),
    )];
    let ctx = SynthesisContext {
        symbols: &map,
        files: &files,
    };
    let set: Vec<Box<dyn LanguageSynthesizer>> = vec![Box::new(CallbackSynthesizer)];
    let run = dynamic_boundary_run(&set, &ctx);
    assert_eq!(run.report.total_edges, 1);
    assert_eq!(run.report.total_unresolved, 1);
    assert_eq!(run.edges[0].resolution(), EdgeResolution::Unresolved);
    assert!(run.edges[0].target.is_none());
    assert_eq!(
        run.report
            .synthesizers
            .iter()
            .find(|entry| entry.id == "callback")
            .expect("the callback entry is present")
            .unresolved,
        1
    );
    assert!(run.inv11_holds());
}

// ---------------------------------------------------------------------------
// 5. Idempotency: the report is byte-equal on re-runs.
// ---------------------------------------------------------------------------

#[test]
fn boundary_report_is_idempotent() {
    let (map, files) = corpus(&["handleClick", "onEvt"]);
    let ctx = SynthesisContext {
        symbols: &map,
        files: &files,
    };
    let set = default_synthesizers();
    let first = dynamic_boundary_run(&set, &ctx);
    let second = dynamic_boundary_run(&set, &ctx);
    assert_eq!(first.report, second.report);
    assert_eq!(first.edges, second.edges);
}

// ---------------------------------------------------------------------------
// 6. Per-synthesizer territory annotation is overridable.
// ---------------------------------------------------------------------------

/// A test synthesizer with a refined territory + unconverged annotation.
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
            level: SynthesisLevel::CallbackSynthesized,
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
fn territory_annotation_is_overridable() {
    let map: BTreeMap<String, Symbol> = BTreeMap::new();
    let files = vec![(
        "custom.js".to_string(),
        "javascript".to_string(),
        "x.on('k', h)".to_string(),
    )];
    let ctx = SynthesisContext {
        symbols: &map,
        files: &files,
    };
    let set: Vec<Box<dyn LanguageSynthesizer>> = vec![Box::new(CustomSynthesizer)];
    let run = dynamic_boundary_run(&set, &ctx);
    assert_eq!(run.report.synthesizers.len(), 1);
    assert_eq!(run.report.synthesizers[0].id, "custom");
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

// ---------------------------------------------------------------------------
// 7. A plain corpus: zero edges, but the annotation is still complete.
// ---------------------------------------------------------------------------

#[test]
fn plain_corpus_report_shape_holds() {
    let (map, files) = plain_corpus();
    let ctx = SynthesisContext {
        symbols: &map,
        files: &files,
    };
    let set = default_synthesizers();
    let run = dynamic_boundary_run(&set, &ctx);
    assert_eq!(run.report.total_edges, 0);
    assert_eq!(run.report.total_unresolved, 0);
    assert_eq!(run.report.synthesizers.len(), set.len());
    for entry in &run.report.synthesizers {
        assert!(!entry.territory.is_empty());
        assert!(!entry.unconverged.is_empty());
        assert_eq!(entry.edges, 0);
        assert_eq!(entry.unresolved, 0);
    }
    assert!(run.inv11_holds());
}
