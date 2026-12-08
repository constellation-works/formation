//! Convert `formation rule` CLI arguments into rule application commands.

mod list;
mod show;

use clap::{Args, Subcommand};
use formation_core::Env;
use std::process::ExitCode;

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

pub(crate) fn run(env: Env, args: Rule) -> ExitCode {
    let env = env.with_mail_options(args.room, args.as_seat);
    match args.action {
        Action::List(args) => list::run(&env, args),
        Action::Show(args) => show::run(&env, args),
    }
}
