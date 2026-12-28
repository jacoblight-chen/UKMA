//! The hook wire protocol, end to end over the real binary.
//!
//! The plugin contract (M9-S13, ADR-067) is a wire format, not a library call:
//!
//! ```text
//! ukma hook --event turn_end   < event.json   # one JSON object in, one out
//! ```
//!
//! The in-process tests exercise the runner; these exercise the *process*:
//! the binary on PATH-equivalent, stdin feeding one event, stdout carrying
//! exactly one JSON outcome, and the exit code reserved for usage errors so a
//! degraded hook never looks like a crash to the calling plugin.

use std::io::Write;
use std::process::{Command, Output, Stdio};

const BINARY: &str = env!("CARGO_BIN_EXE_ukma");

/// Run `ukma <args>` with `event_json` on stdin, in a throwaway working
/// directory, with no profile environment: the factory default (`sqlite` at
/// `<cwd>/.ukma/ukma.sqlite`) applies inside the unique temp dir, so each
/// call gets a fresh database and nothing leaks between calls.
fn hook(args: &[&str], event_json: &str) -> Output {
    // Unique per call: tests in this binary run in parallel, and two cases may
    // pass the same args (a shared directory would be raced away mid-spawn).
    static CALL: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let work = std::env::temp_dir().join(format!(
        "ukma-hook-wire-{}-{}-{}",
        std::process::id(),
        CALL.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        args.join("_")
    ));
    std::fs::create_dir_all(&work).expect("temp work dir");
    let mut child = Command::new(BINARY)
        .args(args)
        .current_dir(&work)
        .env_remove("UKMA_PROFILE")
        .env_remove("UKMA_DB_PATH")
        .env("UKMA_SESSION_ID", "wire-session")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the ukma binary spawns");
    child
        .stdin
        .as_mut()
        .expect("stdin is piped")
        .write_all(event_json.as_bytes())
        .expect("the event is written");
    let output = child.wait_with_output().expect("the hook exits");
    let _ = std::fs::remove_dir_all(&work);
    output
}

fn stdout_json(output: &Output) -> serde_json::Value {
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(stdout.trim()).unwrap_or_else(|error| {
        panic!(
            "stdout must be exactly one JSON outcome, got {stdout:?}: {error} \
             (stderr: {})",
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

/// Every lifecycle point answers the protocol: exit 0, one JSON outcome whose
/// `event` echoes the token. A hook that cannot complete its work still
/// answers `ok: false` with a reason — never a crash, never a block.
#[test]
fn every_lifecycle_point_answers_the_json_protocol() {
    let cases: &[(&[&str], &str, bool)] = &[
        (
            &["hook", "--event", "session_start"],
            r#"{"event":"session_start","session_id":"wire-session","user_message":"what is the deploy key rotation"}"#,
            true,
        ),
        (
            &["hook", "--event", "prompt"],
            r#"{"event":"prompt","session_id":"wire-session","user_message":"a question about staging"}"#,
            true,
        ),
        (
            &["hook", "--event", "turn_end"],
            r#"{"event":"turn_end","session_id":"wire-session","user_message":"hello","assistant_message":"hi"}"#,
            true,
        ),
        (
            // One-shot process: the session was never opened in this process,
            // so the commit is refused — by name, with exit 0.
            &["hook", "--event", "session_end"],
            r#"{"event":"session_end","session_id":"wire-session"}"#,
            false,
        ),
        (
            &["hook", "--event", "error"],
            r#"{"event":"error","session_id":"wire-session","error":"the model returned 500"}"#,
            true,
        ),
    ];
    for (args, event, expect_ok) in cases {
        let token = args[2];
        let output = hook(args, event);
        assert_eq!(
            output.status.code(),
            Some(0),
            "{token}: a hook never exits non-zero for its memory work: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let outcome = stdout_json(&output);
        assert_eq!(
            outcome["event"], *token,
            "{token}: the outcome names the event"
        );
        assert_eq!(
            outcome["ok"].as_bool(),
            Some(*expect_ok),
            "{token}: unexpected outcome {outcome}"
        );
        if !expect_ok {
            assert!(
                outcome["reason"].is_string() && outcome["code"].is_string(),
                "{token}: a degraded outcome carries a code and a reason: {outcome}"
            );
        }
    }

    // The turn actually recorded its pair: `appended` is the wire proof.
    let output = hook(
        &["hook", "--event", "turn_end"],
        r#"{"event":"turn_end","session_id":"wire-session","user_message":"hello","assistant_message":"hi"}"#,
    );
    let outcome = stdout_json(&output);
    assert_eq!(outcome["appended"], 2, "the pair is recorded: {outcome}");
    assert_eq!(
        outcome["extraction_requested"], false,
        "a hook process carries no model and no proposals: it records the pair \
         and asks for no extraction over the wire: {outcome}"
    );
}

/// A malformed event is the protocol's own degraded outcome, on stdout, with
/// exit 0 — the agent survives a bad payload from any runtime.
#[test]
fn a_malformed_event_degrades_with_exit_zero() {
    let output = hook(&["hook", "--event", "turn_end"], "{not json");
    assert_eq!(
        output.status.code(),
        Some(0),
        "a bad payload must not look like a crash"
    );
    let outcome = stdout_json(&output);
    assert_eq!(outcome["ok"], false);
    assert_eq!(outcome["code"], "INVALID_ARGUMENT");
    assert!(outcome["reason"].is_string());
}

/// A kind outside the five is a *usage* error: the plugin passed a token this
/// build does not know, and that is the one case a non-zero exit exists for.
#[test]
fn an_unknown_event_token_is_a_usage_error() {
    let output = hook(&["hook", "--event", "teleport"], "{}");
    assert_ne!(output.status.code(), Some(0), "usage errors exit non-zero");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("unknown hook event"),
        "the refusal names the token: {stderr}"
    );
}

/// The documented empty-stdin path: the kind rides the command line, the
/// session comes from the environment, and a start hook with no query still
/// answers the protocol.
#[test]
fn an_empty_stdin_carries_the_kind_and_the_pinned_session() {
    let output = hook(&["hook", "--event", "session_start"], "");
    assert_eq!(output.status.code(), Some(0));
    let outcome = stdout_json(&output);
    assert_eq!(outcome["event"], "session_start");
    assert_eq!(outcome["ok"], true, "{outcome}");
}

/// `ukma hook install` over the wire writes the runtime config, and a re-run
/// is an honest no-op — the install is idempotent at the process boundary.
#[test]
fn hook_install_over_the_wire_is_idempotent() {
    let work = std::env::temp_dir().join(format!("ukma-hook-install-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).expect("temp work dir");

    let run_install = || {
        let output = Command::new(BINARY)
            .args(["hook", "install", "--hook-target", "claude-code"])
            .current_dir(&work)
            .env_remove("UKMA_PROFILE")
            .env_remove("UKMA_DB_PATH")
            .output()
            .expect("the install runs");
        assert_eq!(
            output.status.code(),
            Some(0),
            "install exits 0: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        stdout_json(&output)
    };

    let first = run_install();
    assert_eq!(first["target"], "claude-code");
    assert_eq!(first["ok"], true, "the first install writes: {first}");
    assert_eq!(first["noop"], false, "the first install is not a no-op");
    assert!(
        work.join(".claude").join("settings.json").exists(),
        "the runtime config landed on disk"
    );

    let second = run_install();
    assert_eq!(second["ok"], true);
    assert_eq!(second["noop"], true, "a re-run changes nothing: {second}");

    let _ = std::fs::remove_dir_all(&work);
}
