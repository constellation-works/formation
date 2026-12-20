//! `formation watch list` argument mapping.

use clap::Args;
use formation_core::Env;
use formation_core::app::watch::set;
use std::process::ExitCode;

use crate::output;

/// List every watch in the room and whether anything reads the set.
#[derive(Args)]
pub(super) struct List {
    /// Print a JSON document.
    #[arg(long)]
    pub(super) json: bool,
    /// Room name or directory path.
    #[arg(value_name = "ROOM", conflicts_with = "room")]
    pub(super) room_pos: Option<String>,
}

pub(super) fn run(env: &Env, args: List) -> ExitCode {
    set::exec(env, set::Command::List, |result| {
        let format = if args.json {
            output::WatchSetListFormat::Json
        } else {
            output::WatchSetListFormat::Human
        };
        output::watch_set_result(result, format)
    })
}
