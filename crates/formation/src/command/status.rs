//! Read the caller's room status.

use clap::Args;
use formation_core::Env;
use formation_core::app::status;
use std::process::ExitCode;

use super::common::contract::{self, GlobalOptions, TargetInput};

/// Show a read-only overview of the room.
#[derive(Args)]
pub(crate) struct Status {
    /// Room name or directory path.
    #[arg(long, value_name = "NAME|PATH")]
    room: Option<String>,
    /// Calling seat (defaults to the session seat or terminal admiral).
    #[arg(long = "as", value_name = "SEAT")]
    seat: Option<String>,
    /// Print full recent message bodies.
    #[arg(long)]
    full: bool,
    /// Number of recent messages to show.
    #[arg(long, default_value_t = 5)]
    recent: usize,
    /// For a v2 group, show changes after this revision.
    #[arg(long, value_name = "N")]
    after_revision: Option<u64>,
    /// Print JSON, overriding $FORMATION_FORMAT.
    #[arg(long)]
    json: bool,
    /// Room name or directory path.
    #[arg(value_name = "ROOM", conflicts_with = "room")]
    room_pos: Option<String>,
}

pub(crate) fn run(env: Env, global: &GlobalOptions, args: Status) -> ExitCode {
    let mode = crate::output::resolve_mode(args.json);
    let target = match contract::resolve_target(
        &env,
        global,
        TargetInput {
            room_flag: args.room,
            room_pos: args.room_pos,
            require_explicit: false,
            command_name: "status",
            legacy_mail_conflict: false,
            uses_env_default: true,
            mode,
        },
    ) {
        Ok(target) => target,
        Err(code) => return code,
    };
    let env = env.with_mail_options(target, args.seat);
    let options = status::Options {
        recent: args.recent,
        after_revision: args.after_revision,
    };
    status::exec(&env, options, |result| {
        crate::output::status(result, mode, args.full)
    })
}
