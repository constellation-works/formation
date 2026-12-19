//! Roster detail arguments.

use clap::Args;
use formation_core::Env;
use formation_core::app::roster::{self, Command};
use std::process::ExitCode;

use crate::output;

/// Show a room's roster and seat presence.
#[derive(Args)]
pub(super) struct Show {
    /// Room name or directory path; defaults to the joined session room.
    #[arg(value_name = "ROOM", conflicts_with = "room_flag")]
    room: Option<String>,
    /// Room name or directory path.
    #[arg(long = "room", value_name = "NAME|PATH")]
    room_flag: Option<String>,
    /// Print the result as JSON.
    #[arg(long)]
    json: bool,
}

pub(super) fn run(env: &Env, args: Show) -> ExitCode {
    let env = env
        .clone()
        .with_mail_options(args.room.or(args.room_flag), None);
    roster::exec(&env, Command::Show, |result| {
        output::roster_result(result, output::resolve_mode(args.json))
    })
}
