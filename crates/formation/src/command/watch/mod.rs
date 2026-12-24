//! Convert `formation watch` CLI arguments into watch application commands.

mod add;
mod check;
mod list;
mod pause;
mod probe;
mod remove;
mod resume;
mod run;
mod stop;
mod wait;

use clap::{Args, Subcommand};
use formation_core::Env;
use std::process::ExitCode;

use crate::command::common::contract::{self, GlobalOptions};
use crate::output;

#[derive(Args)]
pub(crate) struct Watch {
    /// Seat to act as [default: your session's].
    #[arg(long = "as", global = true, value_name = "SEAT")]
    seat: Option<String>,
    #[command(subcommand)]
    action: Action,
}

#[derive(Subcommand)]
enum Action {
    Add(add::Add),
    Remove(remove::Remove),
    Pause(pause::Pause),
    Resume(resume::Resume),
    List(list::List),
    Run(run::Run),
    Stop(stop::Stop),
    Check(check::Check),
    Wait(wait::Wait),
}

pub(crate) fn run(
    env: Env,
    global: &GlobalOptions,
    args: Watch,
    queue: &dyn Fn(&str) -> bool,
) -> ExitCode {
    let json = matches!(&args.action, Action::List(value) if value.json);
    let mode = output::resolve_mode(json);
    let target = match contract::resolve_target(&env, global, mode) {
        Ok(target) => target,
        Err(code) => return code,
    };
    let env = env.with_mail_options(target, args.seat);
    match args.action {
        Action::Add(args) => add::run(&env, args, queue),
        Action::Remove(args) => remove::run(&env, args, queue),
        Action::Pause(args) => pause::run(&env, args, queue),
        Action::Resume(args) => resume::run(&env, args, queue),
        Action::List(args) => list::run(&env, args),
        Action::Run(_) => run::run(&env, queue),
        Action::Stop(_) => stop::run(&env),
        Action::Check(args) => check::run(&env, args),
        Action::Wait(args) => wait::run(&env, args),
    }
}
