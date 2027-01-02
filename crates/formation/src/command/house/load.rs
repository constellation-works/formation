//! `formation house load` argument mapping.

use clap::Args;
use formation_core::Env;
use formation_core::app::grant;
use std::process::ExitCode;

use crate::command::common::contract::{self, GlobalOptions};
use crate::command::common::stdin;
use crate::output;

const MAX_BYTES: u64 = 256 * 1024;

/// Load the house catalog from standard input, replacing the group's house entries together.
#[derive(Args)]
#[command(after_help = "\
Reads a version 1 grants file or a version 2 or 3 house catalog (classes, subjects, withholds
and rules) in TOML or JSON from standard input. Loading replaces the group's earlier
house classes, subjects, withholds and rules together and leaves its day grants alone;
loading the same catalog again changes nothing.
A grant, a rank holder or a malformed record rejects the entire file without changing the group.

Warns when any seat's rule list passes 32 rules or 8 KB, and lists any workspace named by a rule
that no seat in the roster is staffed for. Every joined seat whose effective authority changes
receives one mail envelope. Prints a human summary on a terminal; pass --json (or pipe stdout)
for stable JSON output.

Example:
  formation house load --group g-12 < catalog.toml")]
pub(super) struct Load {
    /// Seat to act as [default: your session's; general in a terminal].
    #[arg(id = "as_seat", long = "as", value_name = "SEAT")]
    as_seat: Option<String>,
    /// Print the result as JSON.
    #[arg(long)]
    json: bool,
}

pub(super) fn run(
    env: Env,
    global: &GlobalOptions,
    args: Load,
    queue: &dyn Fn(&str) -> bool,
) -> ExitCode {
    let mode = output::resolve_mode(args.json);
    let env = match contract::scope_env(env, global, args.as_seat, mode) {
        Ok(env) => env,
        Err(code) => return code,
    };
    match stdin::read_bounded(MAX_BYTES) {
        Ok(bytes) => grant::exec(
            &env,
            grant::Command::Load { bytes, queue },
            |result| match result {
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
