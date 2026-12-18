//! `formation request open` argument mapping.

use clap::Args;
use formation_core::Env;
use formation_core::app::request::{self, Change, Command};
use std::process::ExitCode;

use crate::output;

/// Open a request and send it to your parent.
#[derive(Args)]
pub(super) struct Open {
    /// Authority class from the catalog.
    #[arg(long, value_name = "CLASS")]
    class: String,
    /// Pointer to the task, pull request or other record.
    #[arg(long, value_name = "POINTER")]
    record: String,
    /// One-sentence ask.
    #[arg(long, value_name = "TEXT")]
    ask: String,
    /// Choice as "label: text". Supply this flag two to four times.
    #[arg(long = "option", required = true, value_name = "LABEL: TEXT")]
    options: Vec<String>,
    /// Label of the option you recommend.
    #[arg(long = "recommend", value_name = "LABEL")]
    recommendation: String,
    /// Mark the request as blocking the asker's work.
    #[arg(long)]
    blocking: bool,
    /// Workspace the request concerns: `all` or one in the roster (default: your own).
    #[arg(long, value_name = "WORKSPACE")]
    workspace: Option<String>,
    /// Workspace this decision binds. Repeat for each bound workspace (default: target workspace).
    #[arg(long = "binds", value_name = "WORKSPACE")]
    binds: Vec<String>,
    /// Open and settle with this option under your own authority.
    #[arg(long, value_name = "LABEL")]
    settle: Option<String>,
    /// Open anyway, as a follow-up, when the record already has a ruling: name the request the
    /// refusal prints.
    #[arg(long, value_name = "REQUEST")]
    after: Option<String>,
    /// Room name or directory path.
    #[arg(value_name = "ROOM", conflicts_with = "room")]
    pub(super) room_pos: Option<String>,
}

pub(super) fn run(
    env: &Env,
    args: Open,
    queue: &dyn Fn(&str) -> bool,
    format: output::RequestFormat,
) -> ExitCode {
    let cmd = Command::Change {
        change: Change::Open(request::Open {
            class: args.class,
            record: args.record,
            ask: args.ask,
            options: args.options,
            recommendation: args.recommendation,
            blocking: args.blocking,
            workspace: args.workspace,
            binds: args.binds,
            settle: args.settle,
            after: args.after,
        }),
        queue,
    };
    request::exec(env, cmd, |result| output::request(result, format))
}
