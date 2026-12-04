//! Phase 10 S10-S02: synthesis time-budget + min-interval guard (T8).
//!
//! - A 10k-file fixture runs the full synthesizer set within a wall-clock
//!   budget (a latency bound: the run must not blow the budget).
//! - The min-interval guard (`SynthesisGate`, CodeGraph
//!   `SYNTH_MIN_INTERVAL_MS` parity) defers a too-soon re-run.
//! - A run that hits its budget defers: `timed_out` is set and the deferred
//!   synthesizers are counted (the staleness/deferral marker).

use std::collections::BTreeMap;
use std::time::Duration;

use code_intelligence::synthesis::{default_synthesizers, run, SynthesisContext, SynthesisGate};
use code_intelligence::{CodeLocation, Resolution, Symbol, SymbolKind};

/// Build a symbol map that resolves the names the fixtures reference.
fn symbol_map(names: &[&str]) -> BTreeMap<String, Symbol> {
    let mut map: BTreeMap<String, Symbol> = BTreeMap::new();
    for name in names {
        map.insert(
            format!("sym::{name}"),
            Symbol {
                id: format!("sym::{name}"),
                name: name.to_string(),
                qualified_name: format!("sym::{name}"),
                kind: SymbolKind::Function,
                definition: CodeLocation {
                    file_id: "file:fixture".to_string(),
                    revision: "rev".to_string(),
                    line_start: 1,
                    line_end: 2,
                    qualified_name: Some(format!("sym::{name}")),
                },
                language: "typescript".to_string(),
                resolution: Resolution::Resolved,
                signature: None,
                visibility: None,
                evidence_ids: Vec::new(),
            },
        );
    }
    map
}

/// A single file that triggers several synthesizers.
const MARKER_FILE: &str = "el.addEventListener('click', handleClick);\nemitter.emit('evt');\nemitter.on('evt', onEvt);\nrequireNativeComponent('NativeView');\ninvoke('doThing');\ncommands.doOther();\nsetCount(1);\nimpl Widget for View;\n";

const NAMES: &[&str] = &[
    "handleClick",
    "onEvt",
    "NativeView",
    "doThing",
    "doOther",
    "build",
    "Widget",
];

#[test]
fn ten_k_file_fixture_runs_within_the_budget() {
    let symbols = symbol_map(NAMES);
    let count: usize = 10_000;
    let files: Vec<(String, String, String)> = (0..count)
        .map(|i| {
            (
                format!("file-{i}.js"),
                "typescript".to_string(),
                MARKER_FILE.to_string(),
            )
        })
        .collect();
    let ctx = SynthesisContext {
        symbols: &symbols,
        files: &files,
    };
    let budget = Duration::from_secs(30);
    let result = run(&default_synthesizers(), &ctx, budget);

    // The run must be bounded by the budget: it completes without deferring.
    assert!(
        !result.timed_out,
        "a 10k-file fixture must finish within the {budget:?} budget"
    );
    assert_eq!(result.deferred, 0, "no synthesizer may be deferred");
    assert!(
        result.elapsed_ms <= budget.as_millis() as u64,
        "elapsed {} ms must not exceed the budget {} ms",
        result.elapsed_ms,
        budget.as_millis()
    );
    // Every file produces edges, so the total is a multiple of the per-file
    // yield and strictly positive.
    assert!(
        !result.edges.is_empty(),
        "the marker fixture must produce synthesized edges"
    );
}

#[test]
fn min_interval_guard_defers_a_too_soon_rerun() {
    // A guard with a large min-interval: the first run proceeds, a re-run
    // immediately after is deferred (within the interval).
    let mut gate = SynthesisGate::new(Duration::from_secs(600));
    assert!(gate.should_run(), "the first run may proceed");
    gate.record_run();
    assert!(
        !gate.should_run(),
        "a re-run immediately after must be deferred (within the min-interval)"
    );
}

#[test]
fn min_interval_guard_allows_a_rerun_after_the_interval() {
    // A guard with a zero min-interval never defers.
    let mut gate = SynthesisGate::new(Duration::from_millis(0));
    assert!(gate.should_run());
    gate.record_run();
    assert!(gate.should_run(), "a zero interval never defers");
}

#[test]
fn a_budget_exhausting_run_defers_and_marks_staleness() {
    let symbols = symbol_map(NAMES);
    let files: Vec<(String, String, String)> = vec![(
        "file-0.js".to_string(),
        "typescript".to_string(),
        MARKER_FILE.to_string(),
    )];
    let ctx = SynthesisContext {
        symbols: &symbols,
        files: &files,
    };
    // A zero budget: the very first synthesizer sees the budget already
    // exceeded and the run defers the remaining synthesizers.
    let result = run(&default_synthesizers(), &ctx, Duration::from_nanos(0));
    assert!(
        result.timed_out,
        "a zero budget must defer (mark staleness)"
    );
    assert!(
        result.deferred > 0,
        "a deferred run must count the skipped synthesizers"
    );
}
