//! Room close arguments.

use clap::Args;
use formation_core::Env;
use formation_core::app::roster::{self, Command};
use std::process::ExitCode;

use crate::output;

/// Record the room's close as its opening chief, from its session, or the admiral at a terminal.
#[derive(Args)]
#[command(after_help = "Examples:\n  formation roster close")]
pub(super) struct Close {
    /// Room name or directory path. Defaults to the joined session room.
    #[arg(long)]
    room: Option<String>,
    /// Print the result as JSON.
    #[arg(long)]
    json: bool,
    /// Room name or directory path.
    #[arg(value_name = "ROOM", conflicts_with = "room")]
    room_pos: Option<String>,
}

pub(super) fn run(env: &Env, args: Close) -> ExitCode {
    let mode = output::resolve_mode(args.json);
    let env = env
        .clone()
        .with_mail_options(args.room.or(args.room_pos), None);
    roster::exec(&env, Command::Close, |result| {
        output::roster_result(result, mode)
    })
}
