//! Convert `formation rule` CLI arguments into rule application commands.

mod list;
mod show;

use clap::{Args, Subcommand};
use formation_core::Env;
use std::process::ExitCode;

use crate::command::common::contract::{self, GlobalOptions};
use crate::output;

#[derive(Args)]
pub(crate) struct Rule {
    /// Seat name for this command (default: seat recorded for this session, or the general at
    /// a terminal).
    #[arg(id = "as_seat", long = "as", global = true, value_name = "SEAT")]
    as_seat: Option<String>,
    #[command(subcommand)]
    action: Action,
}

#[derive(Subcommand)]
enum Action {
    List(list::List),
    Show(show::Show),
}

pub(crate) fn run(env: Env, global: &GlobalOptions, args: Rule) -> ExitCode {
    let json = match &args.action {
        Action::List(value) => value.json,
        Action::Show(value) => value.json,
    };
    let mode = output::resolve_mode(json);
    let target = match contract::resolve_target(&env, global, mode) {
        Ok(target) => target,
        Err(code) => return code,
    };
    let env = env.with_mail_options(target, args.as_seat);
    match args.action {
        Action::List(args) => list::run(&env, args),
        Action::Show(args) => show::run(&env, args),
    }
}
