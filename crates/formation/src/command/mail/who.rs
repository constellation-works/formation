//! `formation mail who` argument mapping.

use clap::Args;
use formation_core::Env;
use formation_core::app::mail;
use formation_core::app::mail::Command;
use std::process::ExitCode;

use crate::output::{self, Mode};

/// List every joined seat, not only those seen lately: undelivered, unacknowledged, held, seen.
#[derive(Args)]
pub(super) struct Who {
    /// Room name or directory path.
    #[arg(value_name = "ROOM", conflicts_with = "room")]
    pub(super) room_pos: Option<String>,
}

pub(super) fn run(env: &Env, mode: Mode) -> ExitCode {
    mail::exec(env, Command::Who, |result| {
        output::mail_result(result, mode)
    })
}
