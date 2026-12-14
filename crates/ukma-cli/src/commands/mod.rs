//! Command handler groups, split out of `lib.rs` (P4b).
//!
//! `lib.rs` keeps the CLI core (CliError, Options, Parsed, run, dispatch)
//! and re-exports `parse` (public API used by `main.rs`).
pub(crate) mod diagnostics;
pub(crate) mod hook_commands;
pub(crate) mod llm_setup;
pub(crate) mod parse;
pub(crate) mod setup_commands;
pub(crate) mod worker_commands;
