//! `formation request reopen` argument mapping.

use clap::Args;
use formation_core::Env;
use formation_core::app::request::{self, Action, Change, Command};
use std::process::ExitCode;

use crate::output;

/// Overturn a settlement and return it to the admiral.
#[derive(Args)]
pub(super) struct Reopen {
    /// Request identifier.
    #[arg(value_name = "REQUEST")]
    id: String,
    /// Record the admiral's action from a joined seat (not needed at a terminal).
    #[arg(long, alias = "general")]
    admiral: bool,
    /// Room name or directory path.
    #[arg(value_name = "ROOM", conflicts_with = "room")]
    pub(super) room_pos: Option<String>,
}

pub(super) fn run(
    env: &Env,
    args: Reopen,
    queue: &dyn Fn(&str) -> bool,
    format: output::RequestFormat,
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
    request::exec(env, cmd, |result| output::request(result, format))
}
