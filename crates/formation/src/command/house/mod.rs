//! Convert `formation house` CLI arguments into house catalog commands.

mod check;
mod load;

use clap::{Args, Subcommand};
use formation_core::Env;
use std::process::ExitCode;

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

pub(crate) fn run(env: Env, args: House, queue: &dyn Fn(&str) -> bool) -> ExitCode {
    match args.action {
        Action::Load(args) => load::run(env, args, queue),
        Action::Check(args) => check::run(&env, args),
    }
}
