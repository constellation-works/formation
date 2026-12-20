//! Convert `formation mail` CLI arguments into application commands.

mod ack;
mod inbox;
mod join;
mod log;
mod send;
mod sent;
mod show;
mod who;

use clap::{Args, Subcommand};
use formation_core::Env;
use std::process::ExitCode;

use crate::command::common::contract::{self, GlobalOptions, TargetInput};
use crate::output;

#[derive(Args)]
pub(crate) struct Mail {
    /// Room name or directory path (default: $FORMATION_ROOM or session file).
    #[arg(long, global = true, value_name = "NAME|PATH")]
    room: Option<String>,
    /// Seat name for this command (default: seat recorded for this session, or admiral at a
    /// terminal).
    #[arg(long = "as", global = true, value_name = "SEAT")]
    seat: Option<String>,
    /// Print JSON, overriding $FORMATION_FORMAT (auto, human or json).
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    action: Action,
}

#[derive(Subcommand)]
enum Action {
    Join(join::Join),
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
    let positional_room = match &args.action {
        Action::Join(value) => value.room_pos.clone(),
        Action::Who(value) => value.room_pos.clone(),
        Action::Send(value) => value.room_pos.clone(),
        Action::Inbox(value) => value.room_pos.clone(),
        Action::Sent(value) => value.room_pos.clone(),
        Action::Log(value) => value.room_pos.clone(),
        Action::Show(value) => value.room_pos.clone(),
        Action::Ack(value) => value.room_pos.clone(),
    };
    let uses_env_default = !matches!(&args.action, Action::Join(join) if join.name.is_none());
    let target = match contract::resolve_target(
        &env,
        global,
        TargetInput {
            room_flag: args.room,
            room_pos: positional_room,
            require_explicit: false,
            command_name: "mail",
            legacy_mail_conflict: true,
            uses_env_default,
            mode,
        },
    ) {
        Ok(target) => target,
        Err(code) => return code,
    };
    let explicit_room = target.is_some();
    let env = env.with_mail_options(target, args.seat);
    match args.action {
        Action::Join(args) => join::run(env, explicit_room, args, mode),
        Action::Who(_) => who::run(&env, mode),
        Action::Send(args) => send::run(&env, args, queue, mode),
        Action::Inbox(args) => inbox::run(&env, args, mode),
        Action::Sent(args) => sent::run(&env, args, mode),
        Action::Log(args) => log::run(&env, args, mode),
        Action::Show(args) => show::run(&env, args, mode),
        Action::Ack(args) => ack::run(&env, args, mode),
    }
}
