//! Read the caller's group status.

use clap::Args;
use formation_core::Env;
use formation_core::app::status;
use std::process::ExitCode;

use super::common::contract::{self, GlobalOptions};

/// Show a read-only overview of the group.
#[derive(Args)]
pub(crate) struct Status {
    /// Calling seat (defaults to the session seat or the general at a terminal).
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

pub(crate) fn run(env: Env, global: &GlobalOptions, args: Status) -> ExitCode {
    let mode = crate::output::resolve_mode(args.json);
    let target = match contract::resolve_target(&env, global, mode) {
        Ok(target) => target,
        Err(code) => return code,
    };
    let env = env.with_mail_options(target, args.seat);
    let options = status::Options {
        recent: args.recent,
        after_revision: args.after_revision,
    };
    status::exec(&env, options, |result| {
        crate::output::status(result, mode, args.full)
    })
}
