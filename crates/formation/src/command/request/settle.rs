//! `formation request settle` argument mapping.

use clap::Args;
use formation_core::Env;
use formation_core::app::request::{self, Action, Change, Command};
use std::process::ExitCode;

use crate::output;

/// Record a decision under your authority, or as the general from a terminal, and mail each
/// joined seat it reaches once. Unjoined askers and superiors are skipped.
#[derive(Args)]
pub(super) struct Settle {
    /// Request identifier.
    #[arg(value_name = "REQUEST")]
    id: String,
    /// Label of the option you choose.
    #[arg(long, value_name = "LABEL")]
    option: String,
    /// Explain the decision.
    #[arg(long, value_name = "TEXT")]
    note: Option<String>,
    /// Relay the general's answer (grant requests require the opening colonel).
    #[arg(long, requires = "source")]
    general: bool,
    /// Where the general gave the answer (required with --general).
    #[arg(long, requires = "general", value_name = "TEXT")]
    source: Option<String>,
}

pub(super) fn run(
    env: &Env,
    args: Settle,
    queue: &dyn Fn(&str) -> bool,
    mode: output::Mode,
) -> ExitCode {
    let cmd = Command::Change {
        change: Change::Existing {
            id: args.id,
            action: Action::Settle {
                option: args.option,
                note: args.note,
                source: args.source,
            },
        },
        queue,
    };
    request::exec(env, cmd, |result| output::request(result, mode))
}
