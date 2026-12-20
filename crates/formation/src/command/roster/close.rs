//! Room close arguments.

use clap::Args;
use formation_core::Env;
use formation_core::app::roster::{self, Command};
use std::process::ExitCode;

use crate::command::common::contract::{self, GlobalOptions, TargetInput};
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
    pub(super) json: bool,
    /// Room name or directory path.
    #[arg(value_name = "ROOM", conflicts_with = "room")]
    room_pos: Option<String>,
}

pub(super) fn run(env: &Env, global: &GlobalOptions, args: Close) -> ExitCode {
    let mode = output::resolve_mode(args.json);
    let target = match contract::resolve_target(
        env,
        global,
        TargetInput {
            room_flag: args.room,
            room_pos: args.room_pos,
            require_explicit: false,
            command_name: "roster close",
            legacy_mail_conflict: false,
            uses_env_default: true,
            mode,
        },
    ) {
        Ok(target) => target,
        Err(code) => return code,
    };
    let env = env.clone().with_mail_options(target, None);
    roster::exec(&env, Command::Close, |result| {
        output::roster_result(result, mode)
    })
}
