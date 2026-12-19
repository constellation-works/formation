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

pub(crate) fn run(env: Env, args: Mail, queue: &dyn Fn(&str) -> bool) -> ExitCode {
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
    if args.room.is_some() && positional_room.is_some() {
        if mode == output::Mode::Human {
            super::duplicate_room(&args.room, &positional_room);
            return ExitCode::from(2);
        }
        return output::mail_room_conflict();
    }
    let explicit_room = args.room.is_some() || positional_room.is_some();
    let env = env.with_mail_options(args.room.or(positional_room), args.seat);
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
