//! `formation request list` argument mapping.

use clap::Args;
use formation_core::Env;
use formation_core::app::request::{self, Command, Filter};
use std::process::ExitCode;

use crate::output;

/// List requests, blocking first, then newest first.
#[derive(Args)]
pub(super) struct List {
    /// Show open requests held by a seat or by the admiral (default: any state).
    #[arg(long, value_name = "SEAT|admiral")]
    waiting: Option<String>,
    /// Show only decisions made by this seat.
    #[arg(long, value_name = "SEAT")]
    settled_by: Option<String>,
    /// Show activity at or after an RFC 3339 time, or settlements when using --settled-by.
    #[arg(long, value_name = "TIME")]
    since: Option<String>,
    /// Show only requests whose asker's chief is this seat.
    #[arg(long, value_name = "SEAT")]
    chief: Option<String>,
    /// Room name or directory path.
    #[arg(value_name = "ROOM", conflicts_with = "room")]
    pub(super) room_pos: Option<String>,
}

pub(super) fn run(env: &Env, args: List, format: output::RequestFormat) -> ExitCode {
    let cmd = Command::List(Filter {
        waiting: args.waiting,
        settled_by: args.settled_by,
        since: args.since,
        chief: args.chief,
    });
    request::exec(env, cmd, |result| output::request(result, format))
}
