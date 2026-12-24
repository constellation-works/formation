//! `formation mail who` argument mapping.

use clap::Args;
use formation_core::Env;
use formation_core::app::mail;
use formation_core::app::mail::Command;
use std::process::ExitCode;

use crate::output::{self, Mode};

/// List every joined seat: whether it will read mail now, when it was last active, unread counts.
#[derive(Args)]
pub(super) struct Who {}

pub(super) fn run(env: &Env, mode: Mode) -> ExitCode {
    mail::exec(env, Command::Who, |result| {
        output::mail_result(result, mode)
    })
}
