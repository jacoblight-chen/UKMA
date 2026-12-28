//! Command handler groups, split out of `lib.rs` (P4b).
//!
//! `lib.rs` keeps the CLI core (CliError, Options, Parsed, run, dispatch)
//! and re-exports `parse` (public API used by `main.rs`) and `chat`
//! (public API used by `ukma chat` consumers and its tests).
pub mod chat;
pub(crate) mod config_commands;
pub(crate) mod db_setup;
pub(crate) mod diagnostics;
pub(crate) mod hook_commands;
pub(crate) mod llm_setup;
pub(crate) mod parse;
pub(crate) mod setup_commands;
pub(crate) mod worker_commands;
