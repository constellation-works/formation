//! Read one envelope.

use clap::Args;
use formation_core::Env;
use formation_core::app::mail::{self, Command};
use std::process::ExitCode;

use crate::output::{self, Mode};

/// Show an envelope and its thread in full.
#[derive(Args)]
pub(super) struct Show {
    /// Durable receipt number.
    receipt: i64,
    /// Room name or directory path.
    #[arg(value_name = "ROOM", conflicts_with = "room")]
    pub(super) room_pos: Option<String>,
}

pub(super) fn run(env: &Env, args: Show, mode: Mode) -> ExitCode {
    mail::exec(env, Command::Show(args.receipt), |result| {
        output::mail_result(result, mode)
    })
}
