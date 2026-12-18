//! `formation request carry` argument mapping.

use clap::Args;
use formation_core::Env;
use formation_core::app::request;
use formation_core::app::request::Command;
use std::process::ExitCode;

use crate::output;

/// Copy open requests from an earlier room.
#[derive(Args)]
pub(super) struct Carry {
    /// Source room name or path.
    #[arg(long, value_name = "ROOM")]
    from: String,
    /// Room name or directory path.
    #[arg(value_name = "ROOM", conflicts_with = "room")]
    pub(super) room_pos: Option<String>,
}

pub(super) fn run(env: &Env, args: Carry, format: output::RequestFormat) -> ExitCode {
    request::exec(env, Command::Carry(args.from), |result| {
        output::request(result, format)
    })
}
