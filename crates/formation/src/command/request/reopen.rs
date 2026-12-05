//! `formation request reopen` argument mapping.

use clap::Args;
use formation_core::Env;
use formation_core::app::request::{self, Action, Change, Command};
use std::process::ExitCode;

use super::format::Format;
use crate::output;

/// Overturn a settlement and return it to the admiral.
#[derive(Args)]
pub(super) struct Reopen {
    /// Request identifier.
    #[arg(value_name = "REQUEST")]
    id: String,
    /// Record the admiral's action from a joined seat (not needed at a terminal).
    #[arg(long)]
    admiral: bool,
}

pub(super) fn run(
    env: &Env,
    args: Reopen,
    queue: &dyn Fn(&str) -> bool,
    format: Format,
) -> ExitCode {
    let cmd = Command::Change {
        change: Change::Existing {
            id: args.id,
            action: Action::Reopen {
                admiral: args.admiral,
            },
        },
        queue,
    };
    request::exec(env, cmd, |result| {
        output::request(result, matches!(format, Format::Json))
    })
}
