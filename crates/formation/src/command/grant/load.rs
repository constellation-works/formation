//! `formation grant load` argument mapping.

use clap::Args;
use formation_core::Env;
use formation_core::app::grant;
use std::process::ExitCode;

use crate::command::common::stdin;
use crate::output;

const MAX_BYTES: u64 = 256 * 1024;

/// Load the house grants file from standard input as the room's standing entries.
#[derive(Args)]
#[command(after_help = "\
Reads a version 1 JSON grants file from standard input: standing grants and withholds in the
grant's own fields, and the classes a house adds to the catalog. Loading replaces the room's
earlier house entries and house classes and leaves its day grants as they were; loading the
same file again changes nothing. A file cannot grant `grant` or `credentials`, or change a
built-in catalog class. A nonempty `remove_classes` list is refused whole, even one that names
a house class. House classes are not fixed: a class the file omits leaves the catalog, and one
it lists again takes its new definition. Omission does not end a day grant: a day grant that
names the class still covers it, and `grant check` still passes for that seat.

Every joined seat whose effective authority changes receives one mail envelope.

Example:
  formation grant load --room g-12 < grants.json")]
pub(super) struct Load;

pub(super) fn run(env: &Env, queue: &dyn Fn(&str) -> bool) -> ExitCode {
    let mode = output::resolve_mode(false);
    match stdin::read_bounded(MAX_BYTES) {
        Ok(bytes) => grant::exec(
            env,
            grant::Command::Load { bytes, queue },
            |result| match result {
                Ok(out) => output::grant_write(&out),
                Err(error) => output::grant_refusal(&error, mode),
            },
        ),
        Err(error) => output::grant_input_failure(&error.into_io(MAX_BYTES, "grants file"), mode),
    }
}
