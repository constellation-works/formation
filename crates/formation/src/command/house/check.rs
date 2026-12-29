//! `formation house check` argument mapping.

use clap::Args;
use formation_core::Env;
use formation_core::app::grant;
use std::process::ExitCode;

use crate::command::common::stdin;
use crate::output;

const MAX_BYTES: u64 = 256 * 1024;

/// Validate a version 1, 2 or 3 house catalog on stdin offline (maximum 256 KiB).
#[derive(Args)]
#[command(after_help = "\
Reads TOML or JSON. Validates catalog structure offline without opening a group or roster.
Loading also checks that named seats exist in the applied roster.

Example:
  formation house check < catalog.toml")]
pub(super) struct Check {
    /// Print the result as JSON.
    #[arg(long)]
    pub(super) json: bool,
}

pub(super) fn run(env: &Env, args: Check) -> ExitCode {
    let mode = output::resolve_mode(args.json);
    match stdin::read_bounded(MAX_BYTES) {
        Ok(bytes) => grant::exec(
            env,
            grant::Command::CheckHouse { bytes },
            |result| match result {
                Ok(grant::Outcome::CheckedHouse(checked)) => output::house_check(&checked, mode),
                Ok(out) => output::grant_write(&out, mode),
                Err(error) => output::refusal(&error, mode),
            },
        ),
        Err(error) => output::input_failure(
            "house_input",
            &error.into_io(MAX_BYTES, "house catalog"),
            mode,
        ),
    }
}
