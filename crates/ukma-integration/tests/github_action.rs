//! GitHub Action surface tests (`github-action/action.yaml` + `run.sh`).
//!
//! The Action is the CI face of the code-intelligence stack: it indexes the
//! PR checkout as the `@cwd` revision and runs one tool by name. Two layers
//! are pinned here:
//!
//! 1. **Contract** (always runs): the manifest's inputs/outputs and the
//!    script's environment/read wiring stay in sync — an input renamed on one
//!    side and not the other is caught before a workflow run pays for it.
//! 2. **Functional** (runs when a `bash` and a built `ukma` binary are
//!    available): the real script runs against a scratch repository through
//!    the real binary — a positive tool run, and a failing tool that must
//!    surface as an `::error::` annotation with the stderr folded into the
//!    output.
//!
//! WSL note: on Windows the available `bash` may be WSL2, where Windows paths
//! are invisible to the shell but Windows binaries are executable through
//! interop. The harness splits the two audiences: paths the *shell* touches
//! (`UKMA_BINARY`, `GITHUB_OUTPUT`) are converted with `wslpath`, while paths
//! only forwarded as tool arguments (`GITHUB_WORKSPACE` → `--index-cwd`) stay
//! Windows-shaped so the binary can stat them.

use std::path::{Path, PathBuf};
use std::process::Command;

const REPO_ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

fn read(relative: &str) -> String {
    std::fs::read_to_string(Path::new(REPO_ROOT).join(relative))
        .unwrap_or_else(|e| panic!("read {relative}: {e}"))
}

fn action_yaml() -> String {
    read("github-action/action.yaml")
}

fn run_sh() -> String {
    read("github-action/run.sh")
}

// ---------------------------------------------------------------------------
// 1. Contract
// ---------------------------------------------------------------------------

#[test]
fn the_action_manifest_declares_every_input_the_script_reads() {
    let manifest = action_yaml();
    // The required input.
    assert!(manifest.contains("tool:"), "the `tool` input is declared");
    assert!(manifest.contains("required: true"));
    // The optional inputs, with their documented defaults.
    assert!(manifest.contains("tool-args:"));
    assert!(manifest.contains("default: '{}'"));
    assert!(manifest.contains("post-comment:"));
    assert!(manifest.contains("binary:"));
    // The single output is the script's `output` step value.
    assert!(manifest.contains("outputs:"));
    assert!(manifest.contains("${{ steps.run.outputs.output }}"));
    // The build step honours a prebuilt binary and builds otherwise.
    assert!(manifest.contains("inputs.binary == ''"));
    assert!(manifest.contains("cargo build -p ukma-cli --release"));
}

#[test]
fn the_script_wires_the_manifest_environment_into_the_cli() {
    let script = run_sh();
    // The environment the manifest feeds it.
    for variable in [
        "UKMA_BINARY",
        "UKMA_TOOL",
        "UKMA_TOOL_ARGS",
        "UKMA_POST",
        "GITHUB_WORKSPACE",
        "GITHUB_OUTPUT",
        "GITHUB_TOKEN",
        "GITHUB_EVENT_PATH",
    ] {
        assert!(script.contains(variable), "run.sh never reads {variable}");
    }
    // The CLI invocation is the Tier 2 + Tier 0 shape: index @cwd, run one tool.
    assert!(script.contains("--index-cwd \"$GITHUB_WORKSPACE\""));
    assert!(script.contains("--run-tool \"$UKMA_TOOL\""));
    assert!(script.contains("--tool-args \"$UKMA_TOOL_ARGS\""));
    // A failing tool is an annotation, and its stderr is folded into the output.
    assert!(script.contains("::error::"));
    assert!(script.contains("2>\"${err}\""));
    // The output is published to the action output with a heredoc.
    assert!(script.contains("output<<UKMA_EOF"));
    assert!(script.contains("UKMA_EOF"));
    // The PR comment path refuses by name when a helper is missing.
    assert!(script.contains("jq"));
    assert!(script.contains("curl"));
    assert!(script.contains("skipping the PR comment"));
}

// ---------------------------------------------------------------------------
// 2. Functional (bash + binary required; skipped honestly otherwise)
// ---------------------------------------------------------------------------

/// `Some(bash)` when a usable bash is on PATH.
fn bash() -> Option<PathBuf> {
    let ok = Command::new("bash")
        .args(["-c", "true"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .ok()?;
    ok.success().then_some(PathBuf::from("bash"))
}

/// Whether the shell is WSL2 (Windows paths invisible, `wslpath` present).
fn shell_is_wsl() -> bool {
    match Command::new("bash")
        .args(["-c", "command -v wslpath"])
        .output()
    {
        Ok(output) => {
            output.status.success() && !String::from_utf8_lossy(&output.stdout).trim().is_empty()
        }
        Err(_) => false,
    }
}

/// Convert a Windows path to the shell's view (identity outside WSL).
fn shell_path(path: &Path) -> String {
    if !shell_is_wsl() {
        return path.to_string_lossy().replace('\\', "/");
    }
    let quoted = path.to_string_lossy().replace('\'', "");
    let output = Command::new("bash")
        .arg("-c")
        .arg(format!("wslpath -u '{quoted}'"))
        .output()
        .expect("wslpath runs");
    assert!(output.status.success(), "wslpath failed for {quoted}");
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

/// The workspace path as the *binary* sees it (Windows-shaped even under WSL:
/// only the shell's own file access needs conversion).
fn binary_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn ukma_binary() -> Option<PathBuf> {
    let name = if cfg!(windows) { "ukma.exe" } else { "ukma" };
    let path = Path::new(REPO_ROOT).join("target").join("debug").join(name);
    path.exists().then_some(path)
}

struct Harness {
    workspace: PathBuf,
    output_file: PathBuf,
    _keep: PathBuf,
}

impl Harness {
    fn new(label: &str) -> Self {
        let keep = std::env::temp_dir().join(format!("ukma-action-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&keep);
        let workspace = keep.join("repo");
        std::fs::create_dir_all(workspace.join("src")).expect("scratch created");
        std::fs::write(
            workspace.join("src").join("lib.rs"),
            "pub fn scratch() -> i32 { 0 }\n",
        )
        .expect("fixture written");
        let output_file = keep.join("github_output.txt");
        std::fs::write(&output_file, "").expect("output file");
        Self {
            workspace,
            output_file,
            _keep: keep,
        }
    }

    /// Run `run.sh` with the given tool and arguments; returns stdout and the
    /// GITHUB_OUTPUT file contents (read through the shell under WSL).
    fn run(&self, tool: &str, tool_args: &str) -> (String, String) {
        let bin = ukma_binary().expect("a built ukma binary (cargo build -p ukma-cli)");
        let wsl = shell_is_wsl();

        // The shell-visible output file; under WSL the script writes to the
        // WSL view, and the contents are read back through the shell.
        let (output_for_shell, output_reader_path) = if wsl {
            (shell_path(&self.output_file), shell_path(&self.output_file))
        } else {
            (
                self.output_file.to_string_lossy().replace('\\', "/"),
                self.output_file.to_string_lossy().replace('\\', "/"),
            )
        };

        // The working tree may carry CRLF line endings (autocrlf); git stores
        // the script as LF, so normalise before handing it to bash.
        let raw =
            std::fs::read_to_string(Path::new(REPO_ROOT).join("github-action").join("run.sh"))
                .expect("run.sh readable");
        let script_file = self._keep.join("run-normalised.sh");
        std::fs::write(&script_file, raw.replace("\r\n", "\n")).expect("script copy");
        let script = shell_path(&script_file);
        let output = Command::new("bash")
            .arg(&script)
            .current_dir(&self.workspace)
            .env("UKMA_BINARY", shell_path(&bin))
            // Forwarded verbatim to the binary as `--index-cwd`: keep it in the
            // binary's own path language (Windows-shaped under WSL).
            .env("GITHUB_WORKSPACE", binary_path(&self.workspace))
            .env("UKMA_TOOL", tool)
            .env("UKMA_TOOL_ARGS", tool_args)
            .env("GITHUB_OUTPUT", &output_for_shell)
            .env("UKMA_POST", "false")
            // WSL interop only forwards variables the session names in WSLENV;
            // none need /u because every path is already in the right dialect.
            .env(
                "WSLENV",
                "UKMA_BINARY:UKMA_TOOL:UKMA_TOOL_ARGS:UKMA_POST:GITHUB_WORKSPACE:GITHUB_OUTPUT",
            )
            .env_remove("GITHUB_TOKEN")
            .env_remove("GITHUB_EVENT_PATH")
            .env_remove("GITHUB_EVENT_NAME")
            .output()
            .expect("bash runs the script");
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        assert!(
            stderr.is_empty() || output.status.code() != Some(0),
            "the script wrote to stderr on a clean run: {stderr}"
        );
        let read = Command::new("bash")
            .args(["-c", &format!("cat '{output_reader_path}'")])
            .output()
            .expect("read the output file");
        let captured = String::from_utf8_lossy(&read.stdout).to_string();
        let _ = wsl;
        (stdout, captured)
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self._keep);
    }
}

#[test]
fn the_action_indexes_the_checkout_and_publishes_the_tool_result() {
    let Some(_bash) = bash() else {
        eprintln!("skipped: no bash on PATH");
        return;
    };
    let Some(_bin) = ukma_binary() else {
        eprintln!("skipped: no built ukma binary");
        return;
    };

    let harness = Harness::new("positive");
    let (stdout, captured) = harness.run("system.capabilities", "{}");

    assert!(
        stdout.contains("## UKMA tool result (system.capabilities, exit 0)"),
        "the run banner names the tool and the exit code: {stdout}"
    );
    assert!(stdout.contains("```"), "the result is fenced for the log");
    // The envelope itself: the registry-describing operation answered.
    assert!(
        stdout.contains("\"domain_operations\""),
        "the envelope is in the log"
    );
    // The heredoc published the same output to the action output.
    assert!(
        captured.contains("output<<UKMA_EOF"),
        "the output step is published: {captured}"
    );
    assert!(
        captured.contains("\"domain_operations\""),
        "the published output carries the envelope: {captured}"
    );
    assert!(
        !stdout.contains("::error::"),
        "a clean run has no annotation"
    );
}

#[test]
fn the_action_reports_a_failing_tool_as_an_error_annotation() {
    let Some(_bash) = bash() else {
        eprintln!("skipped: no bash on PATH");
        return;
    };
    let Some(_bin) = ukma_binary() else {
        eprintln!("skipped: no built ukma binary");
        return;
    };

    let harness = Harness::new("negative");
    let (stdout, captured) = harness.run("code.definitely_not_an_operation", "{}");

    assert!(
        stdout.contains("::error::ukma tool code.definitely_not_an_operation"),
        "a failing tool is an annotation, never a silent skip: {stdout}"
    );
    // The CLI reports tool errors on stderr; the script folds them into the
    // output so the annotation and the action output carry the reason.
    assert!(
        stdout.contains("## UKMA tool result (code.definitely_not_an_operation"),
        "the banner still names the tool: {stdout}"
    );
    assert!(
        captured.contains("output<<UKMA_EOF"),
        "the failure output is still published: {captured}"
    );
}
