//! `formation watch stop` argument mapping.

use clap::Args;
use formation_core::Env;
use formation_core::app::watch::set;
use std::process::ExitCode;

use crate::output;

/// Stop the group's reader and all its standbys.
#[derive(Args)]
pub(super) struct Stop {}

pub(super) fn run(env: &Env) -> ExitCode {
    set::exec(env, set::Command::Stop, |result| {
        output::watch_set_result(result, output::WatchSetListFormat::Human)
    })
}
