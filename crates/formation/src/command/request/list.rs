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
    /// From this RFC 3339 time, by activity, or by ruling with --settled-by.
    #[arg(long, value_name = "TIME")]
    since: Option<String>,
}

pub(super) fn run(env: &Env, args: List, format: output::RequestFormat) -> ExitCode {
    let cmd = Command::List(Filter {
        waiting: args.waiting,
        settled_by: args.settled_by,
        since: args.since,
    });
    request::exec(env, cmd, |result| output::request(result, format))
}
