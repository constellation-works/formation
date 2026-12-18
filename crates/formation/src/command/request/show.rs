//! `formation request show` argument mapping.

use clap::Args;
use formation_core::Env;
use formation_core::app::request::{self, Command};
use std::process::ExitCode;

use crate::output;

/// Show a request, its options, advice and any settlement.
#[derive(Args)]
pub(super) struct Show {
    /// Request identifier.
    #[arg(value_name = "REQUEST")]
    id: String,
    /// Room name or directory path.
    #[arg(value_name = "ROOM", conflicts_with = "room")]
    pub(super) room_pos: Option<String>,
}

pub(super) fn run(env: &Env, args: Show, format: output::RequestFormat) -> ExitCode {
    request::exec(env, Command::Show(args.id), |result| {
        output::request(result, format)
    })
}
