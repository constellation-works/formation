//! Roster application arguments.

use clap::Args;
use formation_core::Env;
use formation_core::app::roster::Command;
use std::process::ExitCode;

use super::input;
use crate::output;

/// Apply a version 2 or 3 JSON roster to an existing room.
#[derive(Args)]
#[command(
    after_help = "Exactly one ROOM or --room NAME|PATH is required, even in a joined session."
)]
pub(super) struct Apply {
    /// Room name or directory path.
    #[arg(
        value_name = "ROOM",
        required_unless_present = "room_flag",
        conflicts_with = "room_flag"
    )]
    room: Option<String>,
    /// Room name or directory path.
    #[arg(
        long = "room",
        value_name = "NAME|PATH",
        required_unless_present = "room"
    )]
    room_flag: Option<String>,
    /// Print the result as JSON.
    #[arg(long)]
    json: bool,
}

pub(super) fn run(env: &Env, args: Apply) -> ExitCode {
    let env = env
        .clone()
        .with_mail_options(args.room.or(args.room_flag), None);
    input::run(&env, Command::Apply, output::resolve_mode(args.json))
}
