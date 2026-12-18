//! `formation mail inbox` argument mapping.

use clap::Args;
use formation_core::Env;
use formation_core::app::mail;
use formation_core::app::mail::Command;
use std::process::ExitCode;
use std::time::Duration;

use crate::output::{self, Mode};

/// Read unacknowledged messages or wait for up to 900 seconds.
#[derive(Args)]
pub(super) struct Inbox {
    /// Seconds to wait for the first unacknowledged message.
    #[arg(long, default_value_t=0, value_parser=clap::value_parser!(u64).range(0..=900))]
    wait: u64,
    /// Room name or directory path.
    #[arg(value_name = "ROOM", conflicts_with = "room")]
    pub(super) room_pos: Option<String>,
}

pub(super) fn run(env: &Env, args: Inbox, mode: Mode) -> ExitCode {
    mail::exec(
        env,
        Command::Inbox(Duration::from_secs(args.wait)),
        |result| output::mail_result(result, mode),
    )
}
