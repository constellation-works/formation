//! `formation request settle` argument mapping.

use clap::Args;
use formation_core::Env;
use formation_core::app::request::{self, Action, Change, Command};
use std::process::ExitCode;

use crate::output;

/// Record a decision under your authority, or as the admiral from a terminal, and mail each
/// joined seat it reaches once. Unjoined askers, captains and chiefs are skipped.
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
    /// Record the admiral's chat answer from a joined seat.
    #[arg(long, alias = "general", requires = "source")]
    admiral: bool,
    /// Where the admiral gave the answer (required with --admiral).
    #[arg(long, requires = "admiral", value_name = "TEXT")]
    source: Option<String>,
    /// Room name or directory path.
    #[arg(value_name = "ROOM", conflicts_with = "room")]
    pub(super) room_pos: Option<String>,
}

pub(super) fn run(
    env: &Env,
    args: Settle,
    queue: &dyn Fn(&str) -> bool,
    format: output::RequestFormat,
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
    request::exec(env, cmd, |result| output::request(result, format))
}
