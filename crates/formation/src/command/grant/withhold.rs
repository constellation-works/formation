//! `formation grant withhold` argument mapping.

use clap::Args;
use formation_core::Env;
use formation_core::app::grant;
use std::process::ExitCode;

use crate::output;

/// Withhold an authority class from a rank or seat for the day.
#[derive(Args)]
#[command(after_help = "\
Withholding removes a catalog default or broader grant for the named scope.
Every joined seat whose effective authority changes receives one mail envelope.

Examples:
  formation grant withhold --to captain --class land --workspace site \\
    --for day --source \"advisor chat 12:30\"")]
pub(super) struct Withhold {
    /// Rank (e.g. chief, captain) or seat name in the applied roster.
    #[arg(long, required = true, value_name = "RANK|SEAT")]
    to: String,
    /// Authority class from the catalog.
    #[arg(long, required = true, value_name = "CLASS")]
    class: String,
    /// Workspace identifier, or `all` for every workspace in the room.
    #[arg(long, default_value = grant::ALL_WORKSPACES, value_name = "WORKSPACE|all")]
    workspace: String,
    /// Optional condition in words explaining the withhold.
    #[arg(long, value_name = "TEXT")]
    limit: Option<String>,
    /// Lifetime of the withhold (`day`; standing rules come from a grants file).
    #[arg(long = "for", default_value = "day", value_name = "LIFETIME")]
    lifetime: String,
    /// Where the admiral gave this direction (required from a seat; optional from a terminal).
    #[arg(long, value_name = "TEXT")]
    source: Option<String>,
    /// Print a JSON document, overriding $FORMATION_FORMAT (auto, human or json).
    #[arg(long)]
    pub(super) json: bool,
    /// Room name or directory path.
    #[arg(value_name = "ROOM", conflicts_with = "room")]
    pub(super) room_pos: Option<String>,
}

pub(super) fn run(env: &Env, args: Withhold, queue: &dyn Fn(&str) -> bool) -> ExitCode {
    let cmd = grant::Command::Set {
        effect: grant::GrantEffect::Withhold,
        to: args.to,
        class: args.class,
        workspace: args.workspace,
        limit: args.limit,
        lifetime: args.lifetime,
        source: args.source,
        queue,
    };
    let mode = output::resolve_mode(args.json);
    grant::exec(env, cmd, |result| match result {
        Ok(out) => output::grant_write(&out, mode),
        Err(error) => output::grant_refusal(&error, mode),
    })
}
