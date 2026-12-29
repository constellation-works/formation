//! `formation mail leave` argument mapping.

use clap::Args;
use formation_core::Env;
use formation_core::app::mail;
use formation_core::app::mail::Command;
use std::process::ExitCode;

use crate::output::{self, Mode};

/// Give up this session's own seat when it is not on the roster.
#[derive(Args)]
#[command(
    after_help = "The seat keeps its history. The session can then join a seat in another group."
)]
pub(super) struct Leave {}

pub(super) fn run(env: &Env, mode: Mode) -> ExitCode {
    mail::exec(env, Command::Leave, |result| {
        output::mail_result(result, mode)
    })
}
