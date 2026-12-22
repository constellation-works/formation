//! Map request subcommands and their flags to application operations.

mod advise;
mod carry;
mod list;
mod open;
mod pass;
mod reopen;
mod settle;
mod show;

use clap::{Args, Subcommand};
use formation_core::Env;
use std::process::ExitCode;

use crate::command::common::contract::{self, GlobalOptions};
use crate::output::{self, RequestFormat};

#[derive(Args)]
pub(crate) struct Request {
    /// Joined seat to act as (default: session seat; a terminal acts as the general).
    #[arg(id = "as_seat", long = "as", global = true, value_name = "SEAT")]
    as_seat: Option<String>,
    /// Print machine-readable JSON.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    verb: Verb,
}

#[derive(Subcommand)]
enum Verb {
    Open(open::Open),
    Advise(advise::Advise),
    Settle(settle::Settle),
    Reopen(reopen::Reopen),
    Carry(carry::Carry),
    Pass(pass::Pass),
    List(list::List),
    Show(show::Show),
}

pub(crate) fn run(
    env: Env,
    global: &GlobalOptions,
    args: Request,
    queue: &dyn Fn(&str) -> bool,
) -> ExitCode {
    let mode = output::resolve_mode(args.json);
    let format = match mode {
        output::Mode::Json => RequestFormat::Json,
        output::Mode::Human | output::Mode::Piped => RequestFormat::Human,
    };
    let target = match contract::resolve_target(&env, global, mode) {
        Ok(target) => target,
        Err(code) => return code,
    };
    let env = env.with_mail_options(target, args.as_seat);
    match args.verb {
        Verb::Open(args) => open::run(&env, args, queue, format),
        Verb::Advise(args) => advise::run(&env, args, queue, format),
        Verb::Settle(args) => settle::run(&env, args, queue, format),
        Verb::Reopen(args) => reopen::run(&env, args, queue, format),
        Verb::Carry(args) => carry::run(&env, args, format),
        Verb::Pass(args) => pass::run(&env, args, queue, format),
        Verb::List(args) => list::run(&env, args, format),
        Verb::Show(args) => show::run(&env, args, format),
    }
}
