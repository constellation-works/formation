//! `formation grant load` argument mapping.

use clap::Args;
use formation_core::Env;
use formation_core::app::grant;
use std::process::ExitCode;

use crate::command::common::stdin;
use crate::output;

const MAX_BYTES: u64 = 256 * 1024;

/// Load the house catalog from standard input (alias for `formation house load`).
#[derive(Args)]
#[command(after_help = "\
Alias for `formation house load`. Reads TOML or JSON from standard input: version 1 grants or
a version 2 or 3 house catalog with standing withholds, added classes, declared subjects,
standing rules and seat procedures. Loading replaces the room's earlier house entries, house
classes, subjects, rules and procedures together and leaves its day grants as they were; loading
the same file again changes nothing. A file cannot grant authority or change a
built-in catalog class. A nonempty `remove_classes` list is refused whole, even one that names a
house class.
House classes are not fixed: a class the file omits leaves the catalog, and one it lists again
takes its new definition. Omission does not end a day grant: a day grant that names the class
still covers it, and `grant check` still passes for that seat.

Every joined seat whose effective authority changes receives one mail envelope.

Example:
  formation grant load --room g-12 < grants.toml")]
pub(super) struct Load {
    /// Room name or directory path.
    #[arg(value_name = "ROOM", conflicts_with = "room")]
    pub(super) room_pos: Option<String>,
}

pub(super) fn run(env: &Env, queue: &dyn Fn(&str) -> bool) -> ExitCode {
    let mode = output::resolve_mode(false);
    match stdin::read_bounded(MAX_BYTES) {
        Ok(bytes) => grant::exec(
            env,
            grant::Command::Load {
                bytes,
                house: false,
                queue,
            },
            |result| match result {
                Ok(out) => output::grant_write(&out, mode),
                Err(error) => output::grant_refusal(&error, mode),
            },
        ),
        Err(error) => output::grant_input_failure(&error.into_io(MAX_BYTES, "grants file"), mode),
    }
}
