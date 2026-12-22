//! `formation roster retire` arguments and dispatch.

use clap::Args;
use formation_core::Env;
use formation_core::app::roster::{self, Command, RetireSeatRequest};
use std::process::ExitCode;

use crate::command::common::contract::{self, GlobalOptions};
use crate::output;

/// Permanently retire one active seat in a group.
#[derive(Args)]
#[command(after_help = "\
Permanently retires one active seat in formation.sqlite3, releasing any bound host session route
while keeping seat history, filed brief, messages and artifact attribution intact. Requires
--confirm and refuses while active direct reports, open requests, watches or watch reader leases
remain on the seat. A retired seat ID cannot be reused within the same group.

Example:
  formation roster retire orbit-sgt-1 --confirm --group g-23 --json")]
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
    /// Print the result as JSON.
    #[arg(long)]
    json: bool,
}

pub(super) fn run(env: &Env, global: &GlobalOptions, args: Retire) -> ExitCode {
    let mode = output::resolve_mode(args.json);
    let target = match contract::resolve_target(env, global, mode) {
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
