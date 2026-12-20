//! Roster application arguments.

use clap::Args;
use formation_core::Env;
use formation_core::app::roster::Command;
use std::process::ExitCode;

use super::input;
use crate::command::common::contract::{self, GlobalOptions, TargetInput};
use crate::output;

/// Apply a version 2 or 3 JSON roster to an existing room.
#[derive(Args)]
#[command(after_help = concat!(
    "Exactly one --group NAME|PATH, --room NAME|PATH or ROOM is required, ",
    "even in a joined session.",
))]
pub(super) struct Apply {
    /// Room name or directory path.
    #[arg(value_name = "ROOM", conflicts_with = "room_flag")]
    room: Option<String>,
    /// Room name or directory path.
    #[arg(long = "room", value_name = "NAME|PATH")]
    room_flag: Option<String>,
    /// Print the result as JSON.
    #[arg(long)]
    pub(super) json: bool,
}

pub(super) fn run(env: &Env, global: &GlobalOptions, args: Apply) -> ExitCode {
    let mode = output::resolve_mode(args.json);
    let target = match contract::resolve_target(
        env,
        global,
        TargetInput {
            room_flag: args.room_flag,
            room_pos: args.room,
            require_explicit: true,
            command_name: "roster apply",
            legacy_mail_conflict: false,
            uses_env_default: false,
            mode,
        },
    ) {
        Ok(target) => target,
        Err(code) => return code,
    };
    let env = env.clone().with_mail_options(target, None);
    input::run(&env, Command::Apply, mode)
}
