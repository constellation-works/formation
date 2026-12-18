//! `formation watch remove` argument mapping.

use clap::Args;
use formation_core::Env;
use formation_core::app::watch::set;
use std::process::ExitCode;

use crate::output;

/// Drop a watch and forget its remembered fingerprints.
#[derive(Args)]
pub(super) struct Remove {
    /// Watch name.
    name: String,
    /// Seat the watch mails (default: the calling seat).
    #[arg(long, value_name = "SEAT")]
    to: Option<String>,
    /// Room name or directory path.
    #[arg(value_name = "ROOM", conflicts_with = "room")]
    pub(super) room_pos: Option<String>,
}

pub(super) fn run(env: &Env, args: Remove) -> ExitCode {
    let cmd = set::Command::Remove {
        name: args.name,
        to: args.to,
    };
    set::exec(env, cmd, |result| {
        output::watch_set_result(result, output::WatchSetListFormat::Human)
    })
}
