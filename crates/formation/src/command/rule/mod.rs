//! Convert `formation rule` CLI arguments into rule application commands.

mod list;
mod show;

use clap::{Args, Subcommand};
use formation_core::Env;
use std::process::ExitCode;

use crate::command::common::contract::{self, GlobalOptions, TargetInput};
use crate::output;

#[derive(Args)]
pub(crate) struct Rule {
    /// Room name or directory path (default: $FORMATION_ROOM or session file).
    #[arg(long, global = true, value_name = "NAME|PATH")]
    room: Option<String>,
    /// Seat name for this command (default: seat recorded for this session, or admiral at a
    /// terminal).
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
    let (positional_room, json) = match &args.action {
        Action::List(value) => (value.room_pos.clone(), value.json),
        Action::Show(value) => (value.room_pos.clone(), value.json),
    };
    let mode = output::resolve_mode(json);
    let target = match contract::resolve_target(
        &env,
        global,
        TargetInput {
            room_flag: args.room,
            room_pos: positional_room,
            require_explicit: false,
            command_name: "rule",
            legacy_mail_conflict: false,
            uses_env_default: true,
            mode,
        },
    ) {
        Ok(target) => target,
        Err(code) => return code,
    };
    let env = env.with_mail_options(target, args.as_seat);
    match args.action {
        Action::List(args) => list::run(&env, args),
        Action::Show(args) => show::run(&env, args),
    }
}
