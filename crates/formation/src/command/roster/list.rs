//! `formation roster list` arguments and dispatch.

use clap::Args;
use formation_core::Env;
use formation_core::app::roster::{self, Command, SeatListFilter};
use std::process::ExitCode;

use crate::command::common::contract::{self, GlobalOptions};
use crate::output;

/// List individual seats across groups or within one group.
#[derive(Args)]
#[command(after_help = "\
Lists active and retired seats. Offline seats remain active. From a terminal without an agent
session, the default is all groups unless a group is selected. Pass --group to choose one group.

Examples:
  formation roster list --rank lieutenant --active true --group g-23
  formation roster list --active false --json")]
pub(super) struct List {
    /// Filter seats by exact full rank name.
    #[arg(long, value_name = "RANK")]
    rank: Option<String>,
    /// Filter seats by deployed unit or workspace ID.
    #[arg(long, value_name = "UNIT")]
    unit: Option<String>,
    /// Active seats (true, also offline) or retired (false) [default: all].
    #[arg(long, value_name = "BOOL", hide_possible_values = true, action = clap::ArgAction::Set)]
    active: Option<bool>,
    /// List seats across every group from a terminal.
    #[arg(long)]
    all_groups: bool,
    /// Print the result as JSON.
    #[arg(long)]
    json: bool,
}

pub(super) fn run(env: &Env, global: &GlobalOptions, args: List) -> ExitCode {
    let mode = output::resolve_mode(args.json);
    if args.all_groups && global.group.is_some() {
        return output::contract_usage_error(
            "group_selector_conflict",
            "--all-groups cannot be used with --group; choose one selector",
            mode,
        );
    }
    let env = if args.all_groups {
        env.clone()
    } else {
        let target = match contract::resolve_target(env, global, mode) {
            Ok(target) => target,
            Err(code) => return code,
        };
        env.clone().with_mail_options(target, None)
    };
    let filter = SeatListFilter {
        rank: args.rank,
        unit: args.unit,
        active: args.active,
        all_groups: args.all_groups,
    };
    roster::exec(&env, Command::ListSeats(filter), |result| {
        output::roster_result(result, mode)
    })
}
