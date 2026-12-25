//! Interactive (menu-driven) setup surface — CodeGraph's `install` parity.
//!
//! `codegraph install` opens a menu on a bare run: pick the agents (the
//! ones detected on this machine come pre-selected), answer a couple of
//! confirms, and it applies. `ukma install` used to be flags only — a bare
//! run silently wired every detected agent. This module adds the same menu:
//!
//! 1. a banner with the running version;
//! 2. a multi-select of the agents to wire — every supported agent is
//!    listed, the detected ones pre-selected and marked `(detected)`, the
//!    rest `(not found)`; picking nothing is a named no-op, not an error;
//! 3. a confirm on the rules files, asked only when a chosen agent has
//!    one (CodeGraph asks a confirm only when it has an agent to apply to);
//! 4. a confirm on the apply — answering `n` previews with a dry run;
//! 5. the same report a flag-driven run prints, plus a closing line.
//!
//! The gate is one switch, not a detection: a bare run walks the menu
//! unless `--yes` was passed — CodeGraph parity, whose `--target` and
//! `--location` both default to prompt on a bare run regardless of the
//! terminal. A script that cannot answer (CI, a pipe, `npx ukma-cli`)
//! gets the cancelled prompt's named refusal instead of a silent default,
//! and `--yes` is the unattended path. Each explicit flag skips its own
//! prompt: `--target` the
//! multi-select, `--rules` / `--no-rules` the rules confirm, `--dry-run`
//! the apply confirm — the same rule CodeGraph's `--target` / `--yes`
//! follow. A cancelled prompt (Ctrl+C) is a named refusal, not a default.

use dialoguer::{theme::ColorfulTheme, Confirm, MultiSelect};

use super::agents::{self, Agent};
use super::install::{self, InstallRequest};
use super::{SetupContext, SetupError};

/// The pure gate: the menu runs unless `--yes` asked for every default at
/// once — no TTY test (CodeGraph's `--target` / `--location` default to
/// prompt on a bare run regardless of the terminal).
pub fn menu_gate(yes: bool) -> bool {
    !yes
}

/// The ids the menu pre-selects: the agents detected on this machine.
pub fn initial_selection(ctx: &SetupContext) -> Vec<String> {
    agents::detected(ctx)
        .iter()
        .map(|agent| agent.id.to_string())
        .collect()
}

/// One menu row: the display name plus the detection state.
pub fn target_label(agent: &Agent, detected: bool) -> String {
    format!(
        "{} ({})",
        agent.name,
        if detected { "detected" } else { "not found" }
    )
}

/// Whether the rules confirm applies: at least one chosen agent has a
/// rules file (CodeGraph asks a confirm only when it has an agent to
/// apply to; a run whose picks are all rules-less skips the question and
/// keeps the default).
pub fn rules_prompt_needed(selected: &[&Agent]) -> bool {
    selected.iter().any(|agent| agent.rules.is_some())
}

/// A prompt was cancelled, or the terminal went away: a named refusal,
/// never a default.
fn refused(cause: &str) -> SetupError {
    SetupError::Cancelled(format!(
        "installation cancelled ({cause}) — re-run `ukma install` to try \
         again, or pick without prompts via `--target <id>`"
    ))
}

/// Settle one `interact_opt()` call: `Ok(value)`, a cancelled prompt
/// (`Ok(None)`), or a terminal failure — each a named outcome.
fn settle<T>(prompt: dialoguer::Result<Option<T>>, what: &str) -> Result<T, SetupError> {
    match prompt {
        Ok(Some(value)) => Ok(value),
        Ok(None) => Err(refused(&format!("{what} was cancelled"))),
        Err(error) => Err(refused(&format!("{what} failed ({error})"))),
    }
}

/// The full `install` request from the menu. Each explicit flag skips its
/// own prompt; a multi-select with no choice is `Ok(None)` — a named
/// no-op, the same as CodeGraph's "No agent targets selected — nothing to
/// do.".
pub fn install_menu(
    ctx: &SetupContext,
    targets: &[String],
    explicit_rules: Option<bool>,
    dry_run: bool,
    index_root: String,
) -> Result<Option<InstallRequest>, super::SetupError> {
    let theme = ColorfulTheme::default();
    println!("\nukma v{} — install", env!("CARGO_PKG_VERSION"));

    // Step 1: which agents — an explicit `--target` wins (CodeGraph-style).
    let selected_ids: Vec<String> = if targets.is_empty() {
        let supported: Vec<&Agent> = agents::AGENTS
            .iter()
            .filter(|agent| agent.is_supported())
            .collect();
        let pairs: Vec<(String, bool)> = supported
            .iter()
            .map(|agent| {
                (
                    target_label(agent, agent.is_detected(ctx)),
                    agent.is_detected(ctx),
                )
            })
            .collect();
        let picked = settle(
            MultiSelect::with_theme(&theme)
                .items_checked(&pairs)
                .with_prompt("Which agents should UKMA configure?")
                .interact_opt(),
            "the agent selection",
        )?;
        if picked.is_empty() {
            println!("No agent targets selected — nothing to do.");
            return Ok(None);
        }
        picked
            .iter()
            .map(|index| supported[*index].id.to_string())
            .collect()
    } else {
        targets.to_vec()
    };

    // Step 2: the rules files — skipped when a flag decided, and asked
    // only when a chosen agent has a rules file to write.
    let rules = match explicit_rules {
        Some(rules) => rules,
        None => {
            let resolved = install::select(ctx, &selected_ids)?;
            if rules_prompt_needed(&resolved) {
                let rules = settle(
                    Confirm::with_theme(&theme)
                        .with_prompt("Also write the agent rules files? (recommended)")
                        .default(true)
                        .interact_opt(),
                    "the rules confirm",
                )?;
                println!("rules   {}", if rules { "on" } else { "off" });
                rules
            } else {
                println!("rules   skipped (the chosen agents have no rules file)");
                true
            }
        }
    };

    // Step 3: the apply — answering `n` previews with a dry run.
    let dry_run = if dry_run {
        true
    } else {
        let apply = settle(
            Confirm::with_theme(&theme)
                .with_prompt("Apply the changes now? (n = preview only)")
                .default(true)
                .interact_opt(),
            "the apply confirm",
        )?;
        if !apply {
            println!("apply   preview only (dry run)");
        }
        !apply
    };

    Ok(Some(InstallRequest {
        targets: selected_ids,
        dry_run,
        rules,
        index_root,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::setup::agents;
    use std::path::{Path, PathBuf};

    fn context(home: &Path) -> SetupContext {
        SetupContext {
            home: home.to_path_buf(),
            cwd: PathBuf::from("/work/project"),
            binary: PathBuf::from("/usr/local/bin/ukma"),
        }
    }

    #[test]
    fn the_gate_is_yes_only() {
        assert!(
            menu_gate(false),
            "a bare run opens the menu even without a tty"
        );
        assert!(!menu_gate(true), "--yes runs every default at once");
    }

    #[test]
    fn a_prompt_that_cannot_answer_is_a_named_refusal() {
        // The parity gate's failure path: a stdin that cannot answer
        // (EOF) makes `interact_opt()` yield `None`, which settles to a
        // named refusal — never a silent default.
        let cancelled: Result<String, SetupError> = settle(Ok(None), "the agent selection");
        assert!(
            matches!(cancelled, Err(SetupError::Cancelled(ref detail))
                if detail.starts_with("installation cancelled")),
            "EOF must be a named refusal, got {cancelled:?}"
        );
        let failed: Result<String, SetupError> = settle(
            Err(dialoguer::Error::IO(std::io::Error::other("stdin closed"))),
            "the agent selection",
        );
        assert!(
            matches!(failed, Err(SetupError::Cancelled(_))),
            "an IO failure must be a named refusal, got {failed:?}"
        );
        let answered: Result<String, SetupError> =
            settle(Ok(Some("ok".to_string())), "the agent selection");
        assert!(
            matches!(answered, Ok(ref value) if value == "ok"),
            "an answered prompt must settle to its value, got {answered:?}"
        );
    }

    #[test]
    fn the_labels_name_the_detection_state() {
        let claude = agents::find("claude-code").expect("claude is in the table");
        let cursor = agents::find("cursor").expect("cursor is in the table");
        assert_eq!(target_label(claude, true), "Claude Code (detected)");
        assert_eq!(target_label(cursor, false), "Cursor (not found)");
    }

    #[test]
    fn the_menu_preselects_the_detected_agents() {
        // A scratch home holding one probe (`.claude`) detects claude-code
        // only; the pre-select must be exactly that, not "everything".
        let mut home = std::env::temp_dir();
        home.push(format!("ukma-cli-interactive-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join(".claude")).expect("scratch home");
        let selection = initial_selection(&context(&home));
        let _ = std::fs::remove_dir_all(&home);
        assert_eq!(selection, vec!["claude-code".to_string()]);
    }

    #[test]
    fn an_empty_machine_preselects_nothing() {
        let selection = initial_selection(&context(Path::new("/home/empty")));
        assert!(
            selection.is_empty(),
            "nothing detected, nothing pre-selected"
        );
    }

    #[test]
    fn the_rules_confirm_applies_only_to_agents_with_a_rules_file() {
        let claude = agents::find("claude-code").expect("claude");
        let hermes = agents::find("hermes").expect("hermes");
        assert!(
            rules_prompt_needed(&[claude]),
            "claude-code has a rules file"
        );
        assert!(!rules_prompt_needed(&[hermes]), "hermes has none");
        assert!(
            rules_prompt_needed(&[claude, hermes]),
            "one with is enough to ask"
        );
    }
}
