//! `formation request carry` argument mapping.

use clap::Args;
use formation_core::Env;
use formation_core::app::request;
use formation_core::app::request::Command;
use std::process::ExitCode;

use crate::output;

/// Copy open requests from an earlier group.
#[derive(Args)]
pub(super) struct Carry {
    /// Source group ID, or the name or path of a closed legacy group.
    #[arg(long, value_name = "GROUP")]
    from: String,
}

pub(super) fn run(env: &Env, args: Carry, format: output::RequestFormat) -> ExitCode {
    request::exec(env, Command::Carry(args.from), |result| {
        output::request(result, format)
    })
}
