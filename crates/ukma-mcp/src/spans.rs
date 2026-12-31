//! OTLP-compatible span structure (M9-S11-T3).
//!
//! Provides parent/child span tracking across the gateway, domain and adapters
//! without requiring a full `tracing` or `opentelemetry` dependency. Spans are
//! collected in-process and can be exported via the [`SpanExporter`] trait,
//! which an OTLP exporter implements when the deployment needs it.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// A single span event.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpanEvent {
    /// Span id (unique within the trace).
    pub span_id: String,
    /// Parent span id, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_span_id: Option<String>,
    /// Trace id this span belongs to.
    pub trace_id: String,
    /// Operation name (e.g. `memory.search`).
    pub operation: String,
    /// Start instant (Unix millis).
    pub start_ms: u64,
    /// End instant (Unix millis); 0 while open.
    pub end_ms: u64,
    /// Whether the operation succeeded.
    pub success: bool,
    /// Error code, when the operation failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
}

impl SpanEvent {
    /// Duration in milliseconds.
    pub fn duration_ms(&self) -> u64 {
        self.end_ms.saturating_sub(self.start_ms)
    }
}

/// The outcome of exporting a batch of spans.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum ExportOutcome {
    /// All spans were accepted by the collector.
    Exported(usize),
    /// The export failed; the spans should be retried.
    Failed(String),
}

/// A sink that receives completed spans. An OTLP exporter implements this.
pub trait SpanExporter: Send + Sync {
    /// Export a batch of completed spans.
    fn export(&self, spans: &[SpanEvent]) -> ExportOutcome;
}

/// A no-op exporter for deployments without an OTLP collector.
pub struct NullExporter;

impl SpanExporter for NullExporter {
    fn export(&self, _spans: &[SpanEvent]) -> ExportOutcome {
        ExportOutcome::Exported(_spans.len())
    }
}

/// A span handle that records timing and produces a [`SpanEvent`] on drop.
///
/// The handle holds an `Arc` of the registry's state, so a handle that outlives
/// its registry never touches freed memory (it keeps the state alive until the
/// drop). No `unsafe` and no hand-written `Send` impl are needed: `Arc` provides
/// both once the state is `Send + Sync`.
pub struct SpanHandle {
    event: SpanEvent,
    state: Arc<SpanState>,
}

impl Drop for SpanHandle {
    fn drop(&mut self) {
        self.event.end_ms = now_ms();
        self.state.record(self.event.clone());
    }
}

impl SpanHandle {
    /// Mark the span as failed with an error code.
    pub fn fail(&mut self, code: impl Into<String>) {
        self.event.success = false;
        self.event.error_code = Some(code.into());
    }
}

/// The span state shared by a registry and every handle it opened.
struct SpanState {
    next_id: AtomicU64,
    spans: Mutex<Vec<SpanEvent>>,
    open_spans: Mutex<BTreeMap<String, String>>, // span_id -> trace_id
    exporter: Mutex<Option<Arc<dyn SpanExporter>>>,
}

impl SpanState {
    fn new() -> Self {
        Self {
            next_id: AtomicU64::new(1),
            spans: Mutex::new(Vec::new()),
            open_spans: Mutex::new(BTreeMap::new()),
            exporter: Mutex::new(None),
        }
    }

    /// Record a completed span and optionally export it.
    fn record(&self, event: SpanEvent) {
        ukma_types::lock::lock_recover(&self.spans).push(event.clone());
        // The exporter is cloned out of the lock: an exporter is caller code and
        // must never run while the span store is held.
        let exporter = ukma_types::lock::lock_recover(&self.exporter).clone();
        if let Some(exporter) = exporter {
            let _ = exporter.export(std::slice::from_ref(&event));
        }
    }
}

/// In-process span registry with parent/child tracking.
pub struct SpanRegistry {
    state: Arc<SpanState>,
}

impl SpanRegistry {
    /// Create a new registry with no exporter.
    pub fn new() -> Self {
        Self {
            state: Arc::new(SpanState::new()),
        }
    }

    /// Attach an exporter.
    pub fn with_exporter(self, exporter: Arc<dyn SpanExporter>) -> Self {
        *ukma_types::lock::lock_recover(&self.state.exporter) = Some(exporter);
        self
    }

    /// Open a root span (no parent).
    pub fn open_root(&self, trace_id: &str, operation: &str) -> SpanHandle {
        let span_id = format!(
            "span-{}",
            self.state.next_id.fetch_add(1, Ordering::Relaxed)
        );
        let event = SpanEvent {
            span_id: span_id.clone(),
            parent_span_id: None,
            trace_id: trace_id.to_string(),
            operation: operation.to_string(),
            start_ms: now_ms(),
            end_ms: 0,
            success: true,
            error_code: None,
        };
        ukma_types::lock::lock_recover(&self.state.open_spans)
            .insert(span_id, trace_id.to_string());
        SpanHandle {
            event,
            state: Arc::clone(&self.state),
        }
    }

    /// Open a child span under a parent.
    pub fn open_child(&self, parent_span_id: &str, operation: &str) -> SpanHandle {
        let trace_id = ukma_types::lock::lock_recover(&self.state.open_spans)
            .get(parent_span_id)
            .cloned()
            .unwrap_or_else(|| "unknown-trace".to_string());
        let span_id = format!(
            "span-{}",
            self.state.next_id.fetch_add(1, Ordering::Relaxed)
        );
        let event = SpanEvent {
            span_id: span_id.clone(),
            parent_span_id: Some(parent_span_id.to_string()),
            trace_id: trace_id.clone(),
            operation: operation.to_string(),
            start_ms: now_ms(),
            end_ms: 0,
            success: true,
            error_code: None,
        };
        ukma_types::lock::lock_recover(&self.state.open_spans).insert(span_id, trace_id);
        SpanHandle {
            event,
            state: Arc::clone(&self.state),
        }
    }

    /// All completed spans so far.
    pub fn completed(&self) -> Vec<SpanEvent> {
        ukma_types::lock::lock_recover(&self.state.spans).clone()
    }

    /// Clear recorded spans.
    pub fn clear(&self) {
        ukma_types::lock::lock_recover(&self.state.spans).clear();
    }

    /// Number of completed spans.
    pub fn len(&self) -> usize {
        ukma_types::lock::lock_recover(&self.state.spans).len()
    }

    /// Whether no spans have been recorded.
    pub fn is_empty(&self) -> bool {
        ukma_types::lock::lock_recover(&self.state.spans).is_empty()
    }
}

impl Default for SpanRegistry {
    fn default() -> Self {
        Self::new()
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_span_records_on_drop() {
        let registry = SpanRegistry::new();
        {
            let mut span = registry.open_root("trace-1", "memory.search");
            span.fail("NOT_FOUND");
        }
        assert_eq!(registry.len(), 1);
        let event = &registry.completed()[0];
        assert!(!event.success);
        assert_eq!(event.error_code.as_deref(), Some("NOT_FOUND"));
        // An end time is always at or after its start; the subtraction saturates.
        assert!(event.end_ms >= event.start_ms);
    }

    #[test]
    fn child_span_tracks_parent() {
        let registry = SpanRegistry::new();
        let parent = registry.open_root("trace-1", "gateway.dispatch");
        let child = registry.open_child(&parent.event.span_id, "memory.search");
        drop(child);
        drop(parent);
        assert_eq!(registry.len(), 2);
        let events = registry.completed();
        // First recorded is the child (dropped first).
        assert_eq!(
            events[0].parent_span_id.as_deref(),
            Some(events[1].span_id.as_str())
        );
        assert_eq!(events[0].trace_id, events[1].trace_id);
    }

    #[test]
    fn exporter_receives_completed_spans() {
        let count = Arc::new(Mutex::new(0usize));
        struct TestExporter(std::sync::Arc<Mutex<usize>>);
        impl SpanExporter for TestExporter {
            fn export(&self, spans: &[SpanEvent]) -> ExportOutcome {
                *self.0.lock().unwrap() += spans.len();
                ExportOutcome::Exported(spans.len())
            }
        }
        let registry =
            SpanRegistry::new().with_exporter(Arc::new(TestExporter(Arc::clone(&count))));
        drop(registry.open_root("t", "op"));
        assert_eq!(*count.lock().unwrap(), 1);
    }

    #[test]
    fn null_exporter_is_noop() {
        let registry = SpanRegistry::new().with_exporter(Arc::new(NullExporter));
        drop(registry.open_root("t", "op"));
        assert_eq!(registry.len(), 1);
    }

    /// Failure: a handle that outlives its registry drops safely.
    ///
    /// The old handle held `*const SpanRegistry` (plus a hand-written
    /// `unsafe impl Send`), so this order was a use-after-free. Now the handle
    /// owns an `Arc` of the state: the registry value goes away, the state does
    /// not, and the drop records into live memory.
    #[test]
    fn a_handle_that_outlives_its_registry_still_drops_safely() {
        let registry = SpanRegistry::new();
        let span = registry.open_root("trace-1", "memory.search");
        drop(registry);
        drop(span); // would have dereferenced freed memory before RM-A3
    }

    /// Positive: a span handle is `Send` without any `unsafe` impl.
    #[test]
    fn a_span_handle_can_be_finished_on_another_thread() {
        let registry = SpanRegistry::new();
        let span = registry.open_root("trace-1", "memory.search");
        std::thread::spawn(move || {
            drop(span);
        })
        .join()
        .expect("the worker thread finished the span");
        let events = registry.completed();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].operation, "memory.search");
    }

    /// Boundary: a child span opened for an unknown parent falls back to a
    /// trace id instead of panicking (unchanged behaviour, now on shared state).
    #[test]
    fn a_child_of_an_unknown_parent_gets_a_placeholder_trace() {
        let registry = SpanRegistry::new();
        let child = registry.open_child("span-missing", "memory.search");
        drop(child);
        assert_eq!(registry.completed()[0].trace_id, "unknown-trace");
    }
}
