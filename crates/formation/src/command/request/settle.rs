//! `formation request settle` argument mapping.

use clap::Args;
use formation_core::Env;
use formation_core::app::request::{self, Action, Change, Command};
use std::process::ExitCode;

use super::format::Format;
use crate::output;

/// Record a decision under your authority, or as the admiral from a terminal, and mail the
/// asker.
#[derive(Args)]
pub(super) struct Settle {
    /// Request identifier.
    #[arg(value_name = "REQUEST")]
    id: String,
    /// Label of the option you choose.
    #[arg(long, value_name = "LABEL")]
    option: String,
    /// Explain the decision.
    #[arg(long, value_name = "TEXT")]
    note: Option<String>,
    /// Record the admiral's chat answer from a joined seat.
    #[arg(long, requires = "source")]
    admiral: bool,
    /// Where the admiral gave the answer (required with --admiral).
    #[arg(long, requires = "admiral", value_name = "TEXT")]
    source: Option<String>,
}

pub(super) fn run(
    env: &Env,
    args: Settle,
    queue: &dyn Fn(&str) -> bool,
    format: Format,
) -> ExitCode {
    let cmd = Command::Change {
        change: Change::Existing {
            id: args.id,
            action: Action::Settle {
                option: args.option,
                note: args.note,
                source: args.source,
            },
        },
        queue,
    };
    request::exec(env, cmd, |result| {
        output::request(result, matches!(format, Format::Json))
    })
}
