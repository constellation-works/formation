//! Roster detail (v1) and individual seat detail (v2) arguments.

use clap::Args;
use formation_core::Env;
use formation_core::app::roster::{self, Command};
use std::process::ExitCode;

use crate::command::common::contract::{self, CliVersion, GlobalOptions, TargetInput};
use crate::output;

/// Show a room's roster and seat presence.
#[derive(Args)]
pub(super) struct Show {
    /// Room name or directory path; defaults to the joined session room.
    #[arg(value_name = "ROOM")]
    room: Option<String>,
    /// Room name or directory path.
    #[arg(long = "room", value_name = "NAME|PATH")]
    room_flag: Option<String>,
    /// Print the result as JSON.
    #[arg(long)]
    pub(super) json: bool,
}

pub(super) fn run(env: &Env, global: &GlobalOptions, args: Show) -> ExitCode {
    let mode = output::resolve_mode(args.json);
    if global.cli_version == CliVersion::V2 {
        let Some(seat) = args.room else {
            return output::contract_usage_error(
                "seat_required",
                "roster show requires an exact <SEAT> ID under --cli-version 2",
                mode,
            );
        };
        let target = match contract::resolve_target(
            env,
            global,
            TargetInput {
                room_flag: args.room_flag,
                room_pos: None,
                require_explicit: false,
                command_name: "roster show",
                legacy_mail_conflict: false,
                uses_env_default: true,
                mode,
            },
        ) {
            Ok(target) => target,
            Err(code) => return code,
        };
        let env = env.clone().with_mail_options(target, None);
        return roster::exec(&env, Command::ShowSeat(seat), |result| {
            output::roster_result(result, mode)
        });
    }

    let target = match contract::resolve_target(
        env,
        global,
        TargetInput {
            room_flag: args.room_flag,
            room_pos: args.room,
            require_explicit: false,
            command_name: "roster show",
            legacy_mail_conflict: false,
            uses_env_default: true,
            mode,
        },
    ) {
        Ok(target) => target,
        Err(code) => return code,
    };
    let env = env.clone().with_mail_options(target, None);
    roster::exec(&env, Command::Show, |result| {
        output::roster_result(result, mode)
    })
}
