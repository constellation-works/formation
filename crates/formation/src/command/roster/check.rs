//! Roster validation arguments.

use clap::Args;
use formation_core::Env;
use formation_core::app::roster::Command;
use std::process::ExitCode;

use super::input;
use crate::output;

/// Validate one version 1, 2 or 3 JSON roster on stdin (maximum 256 KiB).
#[derive(Args)]
#[command(after_help = "Example: formation roster check --json < examples/roster.json")]
pub(super) struct Check {
    /// Print the result as JSON.
    #[arg(long)]
    pub(super) json: bool,
}

pub(super) fn run(env: &Env, args: Check) -> ExitCode {
    input::run(env, Command::Check, output::resolve_mode(args.json))
}
