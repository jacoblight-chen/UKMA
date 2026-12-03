//! NDJSON job-progress streaming (M9-S17).
//!
//! `GET /api/v1/jobs/{id}/stream` emits one JSON object per line: a `progress`
//! line per snapshot, then a `done` line. The properties:
//!
//! - **every line is a complete object.** A client reads line by line, so a
//!   partial object is a protocol error rather than a truncation;
//! - **bounded.** `max_lines` stops a stream from following a job that never
//!   finishes, and a client that cannot keep up loses no correctness because each
//!   line is a full snapshot rather than a delta;
//! - **terminal-aware.** A job in a terminal stage ends the stream instead of
//!   leaving the connection open.

use serde_json::{json, Value};

/// Largest number of progress lines one stream will emit.
pub const MAX_STREAM_LINES: usize = 64;

/// Stages that end a job, so the stream can end with them.
const TERMINAL: [&str; 4] = ["ready", "failed", "cancelled", "stale"];

/// Whether a stage is terminal.
pub fn is_terminal(stage: &str) -> bool {
    TERMINAL.contains(&stage)
}

/// Render one progress line.
pub fn progress_line(job_id: &str, stage: &str, sequence: usize) -> String {
    serde_json::json!({
        "type": "progress",
        "job_id": job_id,
        "stage": stage,
        "sequence": sequence,
        "terminal": is_terminal(stage),
    })
    .to_string()
}

/// Render the closing line.
pub fn done_line(job_id: &str, reason: &str, lines: usize) -> String {
    serde_json::json!({
        "type": "done",
        "job_id": job_id,
        "reason": reason,
        "lines": lines,
    })
    .to_string()
}

/// Render a stream from a sequence of `(stage, payload)` snapshots.
///
/// `payload` is carried through so a client sees the job view itself, not just its
/// stage name.
pub fn render_stream(job_id: &str, snapshots: &[(String, Value)], max_lines: usize) -> String {
    let limit = max_lines.clamp(1, MAX_STREAM_LINES);
    let mut out = String::new();
    let mut emitted = 0usize;
    for (stage, payload) in snapshots.iter().take(limit) {
        let mut line: Value = serde_json::from_str(&progress_line(job_id, stage, emitted + 1))
            .unwrap_or_else(|_| json!({}));
        if let Some(object) = line.as_object_mut() {
            object.insert("job".into(), payload.clone());
        }
        out.push_str(&line.to_string());
        out.push('\n');
        emitted += 1;
        if is_terminal(stage) {
            out.push_str(&done_line(job_id, "terminal", emitted));
            out.push('\n');
            return out;
        }
    }
    let reason = if snapshots.len() > emitted {
        "line_budget"
    } else {
        "exhausted"
    };
    out.push_str(&done_line(job_id, reason, emitted));
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_line_is_a_complete_json_object() {
        let snapshots = vec![
            ("queued".to_string(), json!({"a": 1})),
            ("parsing".to_string(), json!({"a": 2})),
            ("ready".to_string(), json!({"a": 3})),
        ];
        let stream = render_stream("job-1", &snapshots, 10);
        let lines: Vec<&str> = stream.lines().collect();
        for line in &lines {
            serde_json::from_str::<Value>(line).expect("each line is a complete object");
        }
        assert_eq!(lines.len(), 4, "three progress lines and one done line");
        assert_eq!(
            serde_json::from_str::<Value>(lines[3]).unwrap()["type"],
            json!("done")
        );
    }

    #[test]
    fn a_terminal_stage_ends_the_stream_early() {
        let snapshots = vec![
            ("queued".to_string(), json!({})),
            ("ready".to_string(), json!({})),
            ("queued".to_string(), json!({})),
        ];
        let stream = render_stream("job-1", &snapshots, 10);
        assert_eq!(
            stream.lines().count(),
            3,
            "the stream kept going past `ready`"
        );
        let done: Value = serde_json::from_str(stream.lines().last().unwrap()).unwrap();
        assert_eq!(done["reason"], json!("terminal"));
    }

    #[test]
    fn the_line_budget_bounds_a_job_that_never_finishes() {
        let snapshots: Vec<(String, Value)> = (0..100)
            .map(|index| ("queued".to_string(), json!({"index": index})))
            .collect();
        let stream = render_stream("job-1", &snapshots, 5);
        assert_eq!(stream.lines().count(), 6);
        let done: Value = serde_json::from_str(stream.lines().last().unwrap()).unwrap();
        assert_eq!(done["reason"], json!("line_budget"));
        assert_eq!(done["lines"], json!(5));
    }

    #[test]
    fn the_line_budget_cannot_be_raised_past_its_ceiling() {
        let snapshots: Vec<(String, Value)> = (0..200)
            .map(|index| ("queued".to_string(), json!({"index": index})))
            .collect();
        let stream = render_stream("job-1", &snapshots, 10_000);
        assert_eq!(stream.lines().count(), MAX_STREAM_LINES + 1);
    }
}
