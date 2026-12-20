//! Convert `formation house` CLI arguments into house catalog commands.

mod check;
mod load;

use clap::{Args, Subcommand};
use formation_core::Env;
use std::process::ExitCode;

use crate::command::common::contract::{self, GlobalOptions};
use crate::output;

#[derive(Args)]
pub(crate) struct House {
    #[command(subcommand)]
    action: Action,
}

#[derive(Subcommand)]
enum Action {
    Load(load::Load),
    Check(check::Check),
}

pub(crate) fn run(
    env: Env,
    global: &GlobalOptions,
    args: House,
    queue: &dyn Fn(&str) -> bool,
) -> ExitCode {
    match args.action {
        Action::Load(args) => load::run(env, global, args, queue),
        Action::Check(args) => {
            if global.group.is_some() {
                return contract::reject_group_for_command(
                    "house check",
                    output::resolve_mode(args.json),
                );
            }
            check::run(&env, args)
        }
    }
}
