//! Roster, rank and unit verbs and dispatch.

mod add;
mod apply;
mod check;
mod close;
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

use crate::command::common::contract::{self, GlobalOptions};
use crate::output;

pub(crate) use group::{Group, run as run_group};
pub(crate) use rank::{Rank, run as run_rank};
pub(crate) use unit::{Unit, run as run_unit};

#[derive(Args)]
pub(crate) struct Roster {
    #[command(subcommand)]
    action: Action,
}

impl Roster {
    pub(crate) fn verb_name(&self) -> &'static str {
        match self.action {
            Action::Add(_) => "roster add",
            Action::Update(_) => "roster update",
            Action::Retire(_) => "roster retire",
            Action::Check(_) => "roster check",
            Action::Show(_) => "roster show",
            Action::Apply(_) => "roster apply",
            Action::List(_) => "roster list",
            Action::Close(_) => "roster close",
        }
    }

    pub(crate) fn is_v1_only(&self) -> bool {
        matches!(
            self.action,
            Action::Check(_) | Action::Apply(_) | Action::Close(_)
        )
    }

    pub(crate) fn json(&self) -> bool {
        match &self.action {
            Action::Add(args) => args.json,
            Action::Update(args) => args.json,
            Action::Retire(args) => args.json,
            Action::Check(args) => args.json,
            Action::Show(args) => args.json,
            Action::Apply(args) => args.json,
            Action::List(args) => args.json,
            Action::Close(args) => args.json,
        }
    }
}

#[derive(Subcommand)]
enum Action {
    #[command(hide = true)]
    Add(add::Add),
    Check(check::Check),
    Show(show::Show),
    Apply(apply::Apply),
    List(list::List),
    #[command(hide = true)]
    Update(update::Update),
    #[command(hide = true)]
    Retire(retire::Retire),
    Close(close::Close),
}

pub(crate) fn run(env: &Env, global: &GlobalOptions, args: Roster) -> ExitCode {
    match args.action {
        Action::Add(args) => add::run(env, global, args),
        Action::Update(args) => update::run(env, global, args),
        Action::Retire(args) => retire::run(env, global, args),
        Action::Check(args) => {
            if global.group.is_some() {
                return contract::reject_group_for_command(
                    "roster check",
                    output::resolve_mode(args.json),
                );
            }
            check::run(env, args)
        }
        Action::Show(args) => show::run(env, global, args),
        Action::Apply(args) => apply::run(env, global, args),
        Action::List(args) => list::run(env, global, args),
        Action::Close(args) => close::run(env, global, args),
    }
}
