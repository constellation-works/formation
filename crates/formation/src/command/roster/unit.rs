//! `formation unit` definitions subcommands (`list`, `show`).

use clap::{Args, Subcommand};
use formation_core::Env;
use formation_core::app::roster::{self, Command};
use std::process::ExitCode;

use crate::command::common::contract::{self, GlobalOptions};
use crate::output;

#[derive(Args)]
pub(crate) struct Unit {
    #[command(subcommand)]
    action: Action,
}

#[derive(Subcommand)]
enum Action {
    /// List platoon-command unit kind definitions.
    List(List),
    /// Explain one unit kind's echelon, commander, parent rules and limits.
    Show(Show),
}

#[derive(Args)]
#[command(after_help = "\
Unit kind names (army-group, battalion, company, platoon, squad) are reserved for definitions.

Example:
  formation unit list --json")]
struct List {
    /// Print a JSON document.
    #[arg(long)]
    json: bool,
}

#[derive(Args)]
#[command(after_help = "\
Use a reserved unit kind name (army-group, battalion, company, platoon, squad).

Example:
  formation unit show platoon --json")]
struct Show {
    /// Reserved unit kind name.
    #[arg(value_name = "UNIT")]
    unit: String,
    /// Print a JSON document.
    #[arg(long)]
    json: bool,
}

pub(crate) fn run(env: &Env, global: &GlobalOptions, args: Unit) -> ExitCode {
    match args.action {
        Action::List(args) => {
            let mode = output::resolve_mode(args.json);
            if global.group.is_some() {
                return contract::reject_group_for_command("unit list", mode);
            }
            roster::exec(env, Command::ListUnits, |result| {
                output::roster_result(result, mode)
            })
        }
        Action::Show(args) => {
            let mode = output::resolve_mode(args.json);
            if global.group.is_some() {
                return contract::reject_group_for_command("unit show", mode);
            }
            roster::exec(env, Command::ShowUnit(args.unit), |result| {
                output::roster_result(result, mode)
            })
        }
    }
}
