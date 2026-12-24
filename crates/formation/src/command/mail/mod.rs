//! Convert `formation mail` CLI arguments into application commands.

mod ack;
mod inbox;
mod join;
mod leave;
mod log;
mod send;
mod sent;
mod show;
mod who;

use clap::{Args, Subcommand};
use formation_core::Env;
use std::process::ExitCode;

use crate::command::common::contract::{self, GlobalOptions};
use crate::output;

#[derive(Args)]
pub(crate) struct Mail {
    /// Seat to act as [default: your session's; general in a terminal].
    #[arg(long = "as", global = true, value_name = "SEAT")]
    seat: Option<String>,
    /// Print JSON, whatever $FORMATION_FORMAT says.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    action: Action,
}

#[derive(Subcommand)]
enum Action {
    Join(join::Join),
    Leave(leave::Leave),
    Who(who::Who),
    Send(send::Send),
    Inbox(inbox::Inbox),
    Sent(sent::Sent),
    Log(log::Log),
    Show(show::Show),
    Ack(ack::Ack),
}

pub(crate) fn run(
    env: Env,
    global: &GlobalOptions,
    args: Mail,
    queue: &dyn Fn(&str) -> bool,
) -> ExitCode {
    let mode = output::resolve_mode(args.json);
    let target = match contract::resolve_target(&env, global, mode) {
        Ok(target) => target,
        Err(code) => return code,
    };
    let explicit_group = target.is_some();
    let env = env.with_mail_options(target, args.seat);
    match args.action {
        Action::Join(args) => join::run(env, explicit_group, args, mode),
        Action::Leave(_) => leave::run(&env, mode),
        Action::Who(_) => who::run(&env, mode),
        Action::Send(args) => send::run(&env, args, queue, mode),
        Action::Inbox(args) => inbox::run(&env, args, mode),
        Action::Sent(args) => sent::run(&env, args, mode),
        Action::Log(args) => log::run(&env, args, mode),
        Action::Show(args) => show::run(&env, args, mode),
        Action::Ack(args) => ack::run(&env, args, mode),
    }
}
