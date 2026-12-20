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

use crate::command::common::contract::{self, GlobalOptions, TargetInput};
use crate::output::{self, RequestFormat};

#[derive(Args)]
pub(crate) struct Request {
    /// Room name or directory path (default: $FORMATION_ROOM or session file).
    #[arg(long, global = true, value_name = "NAME|PATH")]
    room: Option<String>,
    /// Joined seat to act as (default: session seat; terminal settle and reopen use admiral).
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
    let positional_room = match &args.verb {
        Verb::Open(value) => value.room_pos.clone(),
        Verb::Advise(value) => value.room_pos.clone(),
        Verb::Settle(value) => value.room_pos.clone(),
        Verb::Reopen(value) => value.room_pos.clone(),
        Verb::Carry(value) => value.room_pos.clone(),
        Verb::Pass(value) => value.room_pos.clone(),
        Verb::List(value) => value.room_pos.clone(),
        Verb::Show(value) => value.room_pos.clone(),
    };
    let target = match contract::resolve_target(
        &env,
        global,
        TargetInput {
            room_flag: args.room,
            room_pos: positional_room,
            require_explicit: false,
            command_name: "request",
            legacy_mail_conflict: false,
            uses_env_default: true,
            mode,
        },
    ) {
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
