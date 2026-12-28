//! Read the caller's group status.

use clap::Args;
use formation_core::Env;
use formation_core::app::status;
use std::process::ExitCode;

use super::common::contract::{self, GlobalOptions};

/// Show a read-only overview of the group.
#[derive(Args)]
pub(crate) struct Status {
    /// Seat to act as [default: your session's; general in a terminal].
    #[arg(long = "as", value_name = "SEAT")]
    seat: Option<String>,
    /// Print full recent message bodies.
    #[arg(long)]
    full: bool,
    /// Number of recent messages to show.
    #[arg(long, default_value_t = 5)]
    recent: usize,
    /// Show changes after this group revision.
    #[arg(long, value_name = "N")]
    after_revision: Option<u64>,
    /// Print JSON, overriding $FORMATION_FORMAT.
    #[arg(long)]
    json: bool,
}

pub(crate) fn run(
    env: Env,
    global: &GlobalOptions,
    args: Status,
    codex: &[(&str, std::ffi::OsString)],
) -> ExitCode {
    let mode = crate::output::resolve_mode(args.json);
    let env = match contract::scope_env(env, global, args.seat, mode) {
        Ok(env) => env,
        Err(code) => return code,
    };
    let options = status::Options {
        recent: args.recent,
        after_revision: args.after_revision,
    };
    status::exec(&env, options, |result| {
        if let Ok(status::Outcome::Group(view)) = &result {
            super::common::codex_hook::check(&env, view.codex, codex);
        }
        crate::output::status(result, mode, args.full)
    })
}
