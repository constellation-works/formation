//! `formation request pass` argument mapping.

use clap::Args;
use formation_core::Env;
use formation_core::app::request::{self, Action, Change, Command};
use std::process::ExitCode;

use crate::output;

/// Pass a request you hold to your parent, or to the admiral if you have no parent.
#[derive(Args)]
pub(super) struct Pass {
    /// Request identifier.
    #[arg(value_name = "REQUEST")]
    id: String,
    /// Label of the option you recommend.
    #[arg(long = "recommend", value_name = "LABEL")]
    option: Option<String>,
    /// Explain the recommendation supplied with --recommend.
    #[arg(long, value_name = "TEXT")]
    note: Option<String>,
    /// Room name or directory path.
    #[arg(value_name = "ROOM", conflicts_with = "room")]
    pub(super) room_pos: Option<String>,
}

pub(super) fn run(
    env: &Env,
    args: Pass,
    queue: &dyn Fn(&str) -> bool,
    format: output::RequestFormat,
) -> ExitCode {
    let cmd = Command::Change {
        change: Change::Existing {
            id: args.id,
            action: Action::Pass {
                option: args.option,
                note: args.note,
            },
        },
        queue,
    };
    request::exec(env, cmd, |result| output::request(result, format))
}
