//! `formation watch pause` argument mapping.

use clap::Args;
use formation_core::Env;
use formation_core::app::watch::set;
use std::process::ExitCode;

use crate::output;

/// Keep a watch but stop reading it.
#[derive(Args)]
pub(super) struct Pause {
    /// Watch name.
    name: String,
    /// Seat the watch mails [default: the calling seat].
    #[arg(long, value_name = "SEAT")]
    to: Option<String>,
}

pub(super) fn run(env: &Env, args: Pause, queue: &dyn Fn(&str) -> bool) -> ExitCode {
    let cmd = set::Command::Pause {
        name: args.name,
        to: args.to,
        queue,
    };
    set::exec(env, cmd, |result| {
        output::watch_set_result(result, output::WatchSetListFormat::Human)
    })
}
