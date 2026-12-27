//! Convert `formation grant` CLI arguments into grant application commands.

mod add;
mod check;
mod list;
mod revoke;
mod withhold;

use clap::{Args, Subcommand};
use formation_core::Env;
use formation_core::app::grant;
use std::process::ExitCode;

use crate::command::common::contract::{self, GlobalOptions};
use crate::output;

#[derive(Args)]
pub(crate) struct Grant {
    /// Seat to act as [default: your session's; general in a terminal].
    #[arg(id = "as_seat", long = "as", global = true, value_name = "SEAT")]
    as_seat: Option<String>,
    #[command(subcommand)]
    action: Action,
}

#[derive(Subcommand)]
enum Action {
    Add(add::Add),
    Withhold(withhold::Withhold),
    Revoke(revoke::Revoke),
    List(list::List),
    Check(check::Check),
}

pub(crate) fn run(
    env: Env,
    global: &GlobalOptions,
    args: Grant,
    queue: &dyn Fn(&str) -> bool,
) -> ExitCode {
    let json = match &args.action {
        Action::Add(value) => value.json,
        Action::Withhold(value) => value.json,
        Action::Revoke(value) => value.json,
        Action::List(value) => value.json,
        Action::Check(value) => value.json,
    };
    let mode = output::resolve_mode(json);
    let target = match contract::resolve_target(&env, global, mode) {
        Ok(target) => target,
        Err(code) => return code,
    };
    let env = env.with_mail_options(target, args.as_seat);
    match args.action {
        Action::Add(args) => add::run(&env, args, queue, mode),
        Action::Withhold(args) => withhold::run(&env, args, queue, mode),
        Action::Revoke(args) => revoke::run(&env, args, queue, mode),
        Action::List(args) => list::run(&env, args, mode),
        Action::Check(args) => check::run(&env, args, mode),
    }
}

/// Run `cmd` and print its write result or refusal.
fn exec_write(env: &Env, cmd: grant::Command<'_>, mode: output::Mode) -> ExitCode {
    grant::exec(env, cmd, |result| match result {
        Ok(out) => output::grant_write(&out, mode),
        Err(error) => output::grant_refusal(&error, mode),
    })
}
