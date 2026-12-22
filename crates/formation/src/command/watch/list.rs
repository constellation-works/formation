//! `formation watch list` argument mapping.

use clap::Args;
use formation_core::Env;
use formation_core::app::watch::set;
use std::process::ExitCode;

use crate::output;

/// List every watch in the group and whether anything reads the set.
#[derive(Args)]
pub(super) struct List {
    /// Print a JSON document.
    #[arg(long)]
    pub(super) json: bool,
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
