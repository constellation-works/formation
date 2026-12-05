//! `formation request advise` argument mapping.

use clap::Args;
use formation_core::Env;
use formation_core::app::request::{self, Action, Change, Command};
use std::process::ExitCode;

use super::format::Format;
use crate::output;

/// Add a recommendation without changing the request's state or holder.
#[derive(Args)]
pub(super) struct Advise {
    /// Request identifier.
    #[arg(value_name = "REQUEST")]
    id: String,
    /// Label of the option you recommend.
    #[arg(long = "recommend", value_name = "LABEL")]
    option: String,
    /// Explain the recommendation.
    #[arg(long, value_name = "TEXT")]
    note: String,
}

pub(super) fn run(
    env: &Env,
    args: Advise,
    queue: &dyn Fn(&str) -> bool,
    format: Format,
) -> ExitCode {
    let cmd = Command::Change {
        change: Change::Existing {
            id: args.id,
            action: Action::Advise {
                option: args.option,
                note: args.note,
            },
        },
        queue,
    };
    request::exec(env, cmd, |result| {
        output::request(result, matches!(format, Format::Json))
    })
}
