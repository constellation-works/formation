//! `formation watch stop` argument mapping.

use clap::Args;
use formation_core::Env;
use formation_core::app::watch::set;
use std::process::ExitCode;

use crate::output;

/// Stop the room's reader and all its standbys.
#[derive(Args)]
pub(super) struct Stop {
    /// Room name or directory path.
    #[arg(value_name = "ROOM", conflicts_with = "room")]
    pub(super) room_pos: Option<String>,
}

pub(super) fn run(env: &Env) -> ExitCode {
    set::exec(env, set::Command::Stop, |result| {
        output::watch_set_result(result, output::WatchSetListFormat::Human)
    })
}
