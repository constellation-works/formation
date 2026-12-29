//! `formation request list` argument mapping.

use clap::Args;
use formation_core::Env;
use formation_core::app::request::{self, Command, Filter};
use std::process::ExitCode;

use crate::output;

/// List requests, blocking first, then newest first.
#[derive(Args)]
pub(super) struct List {
    /// Open requests this seat or the general holds [default: any state].
    #[arg(long, value_name = "SEAT|general")]
    waiting: Option<String>,
    /// Show only decisions made by this seat.
    #[arg(long, value_name = "SEAT")]
    settled_by: Option<String>,
    /// Show only answers and reopens of the general that a seat recorded.
    #[arg(long, conflicts_with = "settled_by")]
    relayed: bool,
    /// RFC 3339 time: by ruling, or by reopen with --relayed, else activity.
    #[arg(long, value_name = "TIME")]
    since: Option<String>,
}

pub(super) fn run(env: &Env, args: List, mode: output::Mode) -> ExitCode {
    let cmd = Command::List(Filter {
        waiting: args.waiting,
        settled_by: args.settled_by,
        relayed: args.relayed,
        since: args.since,
    });
    request::exec(env, cmd, |result| output::request(result, mode))
}
