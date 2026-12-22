//! Roster, rank and unit verbs and dispatch.

mod add;
mod group;
mod input;
mod list;
mod rank;
mod retire;
mod show;
mod unit;
mod update;

use clap::{Args, Subcommand};
use formation_core::Env;
use std::process::ExitCode;

use crate::command::common::contract::GlobalOptions;

pub(crate) use group::{Group, run as run_group};
pub(crate) use rank::{Rank, run as run_rank};
pub(crate) use unit::{Unit, run as run_unit};

#[derive(Args)]
pub(crate) struct Roster {
    #[command(subcommand)]
    action: Action,
}

#[derive(Subcommand)]
enum Action {
    Add(add::Add),
    List(list::List),
    Show(show::Show),
    Update(update::Update),
    Retire(retire::Retire),
}

pub(crate) fn run(env: &Env, global: &GlobalOptions, args: Roster) -> ExitCode {
    match args.action {
        Action::Add(args) => add::run(env, global, args),
        Action::List(args) => list::run(env, global, args),
        Action::Show(args) => show::run(env, global, args),
        Action::Update(args) => update::run(env, global, args),
        Action::Retire(args) => retire::run(env, global, args),
    }
}
