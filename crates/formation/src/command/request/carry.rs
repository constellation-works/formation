//! `formation request carry` argument mapping.

use clap::Args;
use formation_core::Env;
use formation_core::app::request;
use formation_core::app::request::Command;
use std::process::ExitCode;

use super::format::Format;
use crate::output;

/// Copy open requests from an earlier room.
#[derive(Args)]
pub(super) struct Carry {
    /// Source room name or path.
    #[arg(long, value_name = "ROOM")]
    from: String,
}

pub(super) fn run(env: &Env, args: Carry, format: Format) -> ExitCode {
    request::exec(env, Command::Carry(args.from), |result| {
        output::request(result, matches!(format, Format::Json))
    })
}
