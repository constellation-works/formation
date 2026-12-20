//! `formation rule show` argument mapping.

use clap::Args;
use formation_core::Env;
use formation_core::app::grant;
use std::process::ExitCode;

use crate::output;

/// Print one rule's full record by identifier.
#[derive(Args)]
#[command(after_help = "\
Prints the full record for one active or retired rule in the room.

Example:
  formation rule show admiral-starts-drains")]
pub(super) struct Show {
    /// Rule slug identifier.
    #[arg(value_name = "ID")]
    id: String,
    /// Print a JSON document.
    #[arg(long)]
    pub(super) json: bool,
    /// Room name or directory path.
    #[arg(value_name = "ROOM", conflicts_with = "room")]
    pub(super) room_pos: Option<String>,
}

pub(super) fn run(env: &Env, args: Show) -> ExitCode {
    let mode = output::resolve_mode(args.json);
    grant::exec(
        env,
        grant::Command::ShowRule { id: args.id },
        |result| match result {
            Ok(grant::Outcome::RuleShown(rule)) => output::rule_show(&rule, mode),
            Ok(out) => output::grant_write(&out, mode),
            Err(error) => output::grant_refusal(&error, mode),
        },
    )
}
