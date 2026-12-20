//! V2 `formation --cli-version 2 roster retire` arguments and dispatch.

use clap::Args;
use formation_core::Env;
use formation_core::app::roster::{self, Command, RetireSeatRequest};
use std::process::ExitCode;

use crate::command::common::contract::{self, CliVersion, GlobalOptions, TargetInput};
use crate::output;

/// Permanently retire one active seat in a versioned group (requires --cli-version 2).
#[derive(Args)]
#[command(after_help = "\
Permanently retires one active seat in formation.sqlite3, releasing any bound host session route
while keeping seat history, filed brief, messages and artifact attribution intact. Requires
--confirm and refuses while active direct reports, open requests, watches or watch reader leases
remain on the seat. A retired seat ID cannot be reused within the same group.

Example:
  formation --cli-version 2 roster retire orbit-sgt-1 --confirm --group g-23 --json")]
pub(super) struct Retire {
    /// Exact seat ID to retire.
    #[arg(value_name = "SEAT")]
    seat: String,
    /// Confirm permanent retirement of this seat ID.
    #[arg(long)]
    confirm: bool,
    /// Optional reason recorded in group history.
    #[arg(long, value_name = "TEXT")]
    reason: Option<String>,
    /// Legacy alias for --group.
    #[arg(long = "room", value_name = "NAME|PATH", hide = true)]
    room_flag: Option<String>,
    /// Print the result as JSON.
    #[arg(long)]
    pub(super) json: bool,
}

pub(super) fn run(env: &Env, global: &GlobalOptions, args: Retire) -> ExitCode {
    let mode = output::resolve_mode(args.json);
    if global.cli_version != CliVersion::V2 {
        return output::contract_usage_error(
            "unsupported_cli_version_action",
            "roster retire requires --cli-version 2",
            mode,
        );
    }
    let target = match contract::resolve_target(
        env,
        global,
        TargetInput {
            room_flag: args.room_flag,
            room_pos: None,
            require_explicit: false,
            command_name: "roster retire",
            legacy_mail_conflict: false,
            uses_env_default: true,
            mode,
        },
    ) {
        Ok(target) => target,
        Err(code) => return code,
    };
    let env = env.clone().with_mail_options(target, None);
    let request = RetireSeatRequest {
        seat: args.seat,
        confirm: args.confirm,
        reason: args.reason,
    };
    roster::exec(&env, Command::RetireSeat(request), |result| {
        output::roster_result(result, mode)
    })
}
