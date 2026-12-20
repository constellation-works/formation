//! `formation duty` subcommands (`check`, `list`, `show`) over the home's `duty.toml`.

use clap::{Args, Subcommand};
use formation_core::Env;
use formation_core::app::duty::{self, Command};
use std::process::ExitCode;

use crate::command::common::contract::{self, GlobalOptions};
use crate::output;

#[derive(Args)]
pub(crate) struct Duty {
    #[command(subcommand)]
    action: Action,
}

#[derive(Subcommand)]
enum Action {
    /// Validate duty.toml in the Formation home offline.
    Check(Check),
    /// List every duty instruction by source scope and phase.
    List(List),
    /// Show the duty text one scope receives in each phase.
    Show(Show),
}

#[derive(Args)]
#[command(after_help = "\
Reads duty.toml from the Formation home ($FORMATION_HOME or ~/.formation) and needs no group or \
database. [duty.global] is required; other tables use full rank names. Each table may set \
starting, during and closing text. Prints the exact text and its SHA-256 digest with --json. \
Instructions are inert text and grant no authority. Edit the file directly; `formation init` \
creates an example only when none exists.

Example:
  formation duty check --json")]
struct Check {
    /// Print a JSON document.
    #[arg(long)]
    json: bool,
}

#[derive(Args)]
#[command(after_help = "\
Shows each non-blank instruction with the table it came from. Needs no group or database.

Example:
  formation duty list --json")]
struct List {
    /// Print a JSON document.
    #[arg(long)]
    json: bool,
}

#[derive(Args)]
#[command(after_help = "\
Use global for shared text only, or a full rank name (general, colonel, major, captain, \
lieutenant, sergeant, private) for the global text followed by that rank's addition. A blank \
rank field never cancels a global instruction.

Example:
  formation duty show lieutenant --json")]
struct Show {
    /// global or a full rank name.
    #[arg(value_name = "SCOPE")]
    scope: String,
    /// Print a JSON document.
    #[arg(long)]
    json: bool,
}

pub(crate) fn run(env: &Env, global: &GlobalOptions, args: Duty) -> ExitCode {
    let (verb, json, command) = match args.action {
        Action::Check(args) => ("duty check", args.json, Command::Check),
        Action::List(args) => ("duty list", args.json, Command::List),
        Action::Show(args) => ("duty show", args.json, Command::Show(args.scope)),
    };
    let mode = output::resolve_mode(json);
    if global.group.is_some() {
        return contract::reject_group_for_command(verb, mode);
    }
    duty::exec(env, command, |result| output::duty_result(result, mode))
}
