//! `formation rank` definitions subcommands (`list`, `show`).

use clap::{Args, Subcommand};
use formation_core::Env;
use formation_core::app::roster::{self, Command};
use std::process::ExitCode;

use crate::command::common::contract::{self, GlobalOptions};
use crate::output;

#[derive(Args)]
pub(crate) struct Rank {
    #[command(subcommand)]
    action: Action,
}

#[derive(Subcommand)]
enum Action {
    /// List platoon-command rank definitions.
    List(List),
    /// Show duties, limits and eligible commands for one rank.
    Show(Show),
}

#[derive(Args)]
#[command(after_help = "\
Uses full rank names. Model policy stays external and rank definitions grant no routes.

Example:
  formation rank list --json")]
struct List {
    /// Print a JSON document.
    #[arg(long)]
    json: bool,
}

#[derive(Args)]
#[command(after_help = "\
Use full rank names in commands (general, colonel, major, captain, lieutenant, sergeant, private).

Example:
  formation rank show sergeant --json")]
struct Show {
    /// Full rank name.
    #[arg(value_name = "RANK")]
    rank: String,
    /// Print a JSON document.
    #[arg(long)]
    json: bool,
}

pub(crate) fn run(env: &Env, global: &GlobalOptions, args: Rank) -> ExitCode {
    match args.action {
        Action::List(args) => {
            let mode = output::resolve_mode(args.json);
            if global.group.is_some() {
                return contract::reject_group_for_command("rank list", mode);
            }
            roster::exec(env, Command::ListRanks, |result| {
                output::roster_result(result, mode)
            })
        }
        Action::Show(args) => {
            let mode = output::resolve_mode(args.json);
            if global.group.is_some() {
                return contract::reject_group_for_command("rank show", mode);
            }
            roster::exec(env, Command::ShowRank(args.rank), |result| {
                output::roster_result(result, mode)
            })
        }
    }
}
