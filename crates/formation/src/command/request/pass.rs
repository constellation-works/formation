//! `formation request pass` argument mapping.

use clap::Args;
use formation_core::Env;
use formation_core::app::request::{self, Action, Change, Command};
use std::process::ExitCode;

use crate::output;

/// Pass a request you hold to your parent; a colonel with no parent passes it to the general,
/// and other holders must have a parent.
#[derive(Args)]
pub(super) struct Pass {
    /// Request identifier.
    #[arg(value_name = "REQUEST")]
    id: String,
    /// Label of the option you recommend.
    #[arg(long = "recommend", value_name = "LABEL")]
    option: Option<String>,
    /// Explain the recommendation supplied with --recommend.
    #[arg(long, value_name = "TEXT")]
    note: Option<String>,
}

pub(super) fn run(
    env: &Env,
    args: Pass,
    queue: &dyn Fn(&str) -> bool,
    format: output::RequestFormat,
) -> ExitCode {
    let cmd = Command::Change {
        change: Change::Existing {
            id: args.id,
            action: Action::Pass {
                option: args.option,
                note: args.note,
            },
        },
        queue,
    };
    request::exec(env, cmd, |result| output::request(result, format))
}
