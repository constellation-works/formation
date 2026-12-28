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

pub(super) fn run(env: &Env, mode: Mode, codex: &[(&str, std::ffi::OsString)]) -> ExitCode {
    mail::exec(env, Command::Who, |result| {
        if let Ok(mail::Outcome::Seats(seats)) = &result {
            crate::command::common::codex_hook::check(
                env,
                seats.iter().any(|seat| seat.codex),
                codex,
            );
        }
        output::mail_result(result, mode)
    })
}
