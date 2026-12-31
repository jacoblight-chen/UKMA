//! Structured logging and tracing (P6-T3).
//!
//! Provides a dependency-free structured event logger with JSON output,
//! severity levels, and span-based correlation. No external logging crate
//! is required — events are written to a `Vec` or an `io::Write` sink.

use serde::{Deserialize, Serialize};
use std::io::Write;
use std::time::{SystemTime, UNIX_EPOCH};

/// Severity levels for log events.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Level {
    /// Error: something failed.
    Error,
    /// Warning: something may be wrong.
    Warn,
    /// Info: normal operation.
    Info,
    /// Debug: detailed diagnostic.
    Debug,
    /// Trace: finest-grained detail.
    Trace,
}

impl Level {
    /// Stable token.
    pub fn as_str(self) -> &'static str {
        match self {
            Level::Error => "ERROR",
            Level::Warn => "WARN",
            Level::Info => "INFO",
            Level::Debug => "DEBUG",
            Level::Trace => "TRACE",
        }
    }
}

/// A single structured log event.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogEvent {
    /// Timestamp in milliseconds since epoch.
    pub timestamp_ms: u64,
    /// Severity level.
    pub level: Level,
    /// The message.
    pub message: String,
    /// Optional span ID for correlation.
    pub span_id: Option<String>,
    /// Optional trace ID for distributed tracing.
    pub trace_id: Option<String>,
    /// Additional structured fields.
    pub fields: Vec<(String, String)>,
}

impl LogEvent {
    /// Create a new event with the current timestamp.
    pub fn new(level: Level, message: impl Into<String>) -> Self {
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        Self {
            timestamp_ms: ts,
            level,
            message: message.into(),
            span_id: None,
            trace_id: None,
            fields: Vec::new(),
        }
    }

    /// Set the span ID.
    pub fn with_span(mut self, span_id: impl Into<String>) -> Self {
        self.span_id = Some(span_id.into());
        self
    }

    /// Set the trace ID.
    pub fn with_trace(mut self, trace_id: impl Into<String>) -> Self {
        self.trace_id = Some(trace_id.into());
        self
    }

    /// Add a structured field.
    pub fn with_field(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.fields.push((key.into(), value.into()));
        self
    }

    /// Render as a single-line JSON string.
    pub fn to_json_line(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".into())
    }
}

/// A simple in-memory log buffer.
#[derive(Debug)]
pub struct LogBuffer {
    events: std::sync::Mutex<Vec<LogEvent>>,
    min_level: Level,
}

impl Default for LogBuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl LogBuffer {
    /// Create with minimum level `Info`.
    pub fn new() -> Self {
        Self {
            events: std::sync::Mutex::new(Vec::new()),
            min_level: Level::Info,
        }
    }

    /// Create with a custom minimum level.
    pub fn with_min_level(min_level: Level) -> Self {
        Self {
            events: std::sync::Mutex::new(Vec::new()),
            min_level,
        }
    }

    /// Record an event if it meets the minimum severity.
    /// Levels: Error(0) > Warn(1) > Info(2) > Debug(3) > Trace(4) in severity.
    /// An event passes if its ordinal is <= the minimum's ordinal (i.e., it's at least as severe).
    pub fn log(&self, event: LogEvent) {
        if event.level as u8 > self.min_level as u8 {
            return;
        }
        let mut buf = ukma_types::lock::lock_recover(&self.events);
        buf.push(event);
    }

    /// Get all recorded events.
    pub fn events(&self) -> Vec<LogEvent> {
        ukma_types::lock::lock_recover(&self.events).clone()
    }

    /// Clear all events.
    pub fn clear(&self) {
        ukma_types::lock::lock_recover(&self.events).clear();
    }

    /// Number of recorded events.
    pub fn len(&self) -> usize {
        ukma_types::lock::lock_recover(&self.events).len()
    }

    /// Whether the buffer is empty.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// OP-D3 (2026-12-31): no caller in this workspace (`scripts/audit/dead_public.py`).
    /// Kept as public surface — the JSON-lines rendering of the log buffer; removing it is an API-change
    /// decision, recorded in `docs/UKMA_L0-L5_Optimization_Plan.md`.
    /// Render all events as JSON lines.
    pub fn to_json_lines(&self) -> String {
        self.events()
            .iter()
            .map(|e| e.to_json_line())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// A write-sink logger that writes JSON lines to any `Write` target.
pub struct WriteLogger<W: Write + Send> {
    writer: std::sync::Mutex<W>,
    min_level: Level,
}

impl<W: Write + Send> WriteLogger<W> {
    /// Create a new write logger.
    pub fn new(writer: W, min_level: Level) -> Self {
        Self {
            writer: std::sync::Mutex::new(writer),
            min_level,
        }
    }

    /// Record an event if it meets the minimum severity.
    pub fn log(&self, event: &LogEvent) {
        if event.level as u8 > self.min_level as u8 {
            return;
        }
        let mut w = ukma_types::lock::lock_recover(&self.writer);
        let _ = writeln!(w, "{}", event.to_json_line());
        let _ = w.flush();
    }
}

/// A span handle for correlating log events.
#[derive(Debug, Clone)]
pub struct Span {
    id: String,
    trace_id: Option<String>,
}

impl Span {
    /// Create a new span with a generated ID.
    pub fn new() -> Self {
        Self {
            id: format!("span-{:08x}", rand_hex()),
            trace_id: None,
        }
    }

    /// Associate with a trace.
    pub fn with_trace(mut self, trace_id: impl Into<String>) -> Self {
        self.trace_id = Some(trace_id.into());
        self
    }

    /// The span ID.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The trace ID, if set.
    pub fn trace_id(&self) -> Option<&str> {
        self.trace_id.as_deref()
    }

    /// Create a log event within this span.
    pub fn log(&self, level: Level, message: impl Into<String>) -> LogEvent {
        let mut event = LogEvent::new(level, message).with_span(&self.id);
        if let Some(tid) = &self.trace_id {
            event = event.with_trace(tid);
        }
        event
    }
}

impl Default for Span {
    fn default() -> Self {
        Self::new()
    }
}

/// Generate a pseudo-random hex string (no external RNG dependency).
fn rand_hex() -> u32 {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    now.subsec_nanos() ^ (now.as_millis() as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_event_json_round_trip() {
        let event = LogEvent::new(Level::Info, "hello")
            .with_span("s1")
            .with_field("key", "value");
        let json = event.to_json_line();
        let parsed: LogEvent = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.message, "hello");
        assert_eq!(parsed.span_id.as_deref(), Some("s1"));
    }

    #[test]
    fn log_buffer_filters_by_level() {
        let buf = LogBuffer::with_min_level(Level::Warn);
        buf.log(LogEvent::new(Level::Info, "should be filtered"));
        assert_eq!(buf.len(), 0);
        buf.log(LogEvent::new(Level::Error, "should be kept"));
        assert_eq!(buf.len(), 1);
    }

    #[test]
    fn write_logger_writes_json_lines() {
        let shared: std::sync::Arc<std::sync::Mutex<Vec<u8>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let shared_clone = std::sync::Arc::clone(&shared);
        struct ArcWriter(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);
        impl std::io::Write for ArcWriter {
            fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(data);
                Ok(data.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let writer = ArcWriter(shared);
        let logger = WriteLogger::new(writer, Level::Debug);
        logger.log(&LogEvent::new(Level::Info, "test message"));
        let bytes = shared_clone.lock().unwrap().clone();
        let text = String::from_utf8(bytes).unwrap();
        assert!(text.contains("test message"));
        assert!(text.contains("\"level\":\"Info\""));
    }

    #[test]
    fn span_correlates_events() {
        let span = Span::new().with_trace("trace-123");
        let event = span.log(Level::Info, "in span");
        assert_eq!(event.span_id.as_deref(), Some(span.id()));
        assert_eq!(event.trace_id.as_deref(), Some("trace-123"));
    }
}
