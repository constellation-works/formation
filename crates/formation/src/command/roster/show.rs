//! `formation roster show` arguments and dispatch.

use clap::Args;
use formation_core::Env;
use formation_core::app::roster::{self, Command};
use std::process::ExitCode;

use crate::command::common::contract::{self, GlobalOptions};
use crate::output;

/// Show one seat and its single live brief by exact seat ID.
#[derive(Args)]
#[command(after_help = "\
Reads one seat and its live brief from formation.sqlite3 without joining or writing events. Rank
names are repeatable and refused; pass an exact seat ID.

Example:
  formation roster show orbit-sgt-1 --group g-23 --json")]
pub(super) struct Show {
    /// Exact seat ID to inspect.
    #[arg(value_name = "SEAT")]
    seat: String,
    /// Print the result as JSON.
    #[arg(long)]
    json: bool,
}

pub(super) fn run(env: &Env, global: &GlobalOptions, args: Show) -> ExitCode {
    let mode = output::resolve_mode(args.json);
    let target = match contract::resolve_target(env, global, mode) {
        Ok(target) => target,
        Err(code) => return code,
    };
    let env = env.clone().with_mail_options(target, None);
    roster::exec(&env, Command::ShowSeat(args.seat), |result| {
        output::roster_result(result, mode)
    })
}
