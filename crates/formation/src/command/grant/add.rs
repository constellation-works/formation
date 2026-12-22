//! `formation grant add` argument mapping.

use clap::Args;
use formation_core::Env;
use formation_core::app::grant;
use std::process::ExitCode;

use crate::output;

/// Grant an authority class to a rank or seat for the day.
#[derive(Args)]
#[command(after_help = "\
Classes `grant` and `credentials` stay with the general and are never granted.
Every joined seat whose effective authority changes receives one mail envelope.

Examples:
  formation grant add --to colonel --class direction --workspace all \\
    --limit \"reversible workspace settings\" --for day --source \"general chat 12:00\"
  formation grant add --to orbit-lt --class operator --workspace orbit \\
    --for day --source \"colonel chat 13:15\"")]
pub(super) struct Add {
    /// Rank (e.g. colonel, captain) or seat name in the applied roster.
    #[arg(long, required = true, value_name = "RANK|SEAT")]
    to: String,
    /// Authority class from the catalog.
    #[arg(long, required = true, value_name = "CLASS")]
    class: String,
    /// Workspace identifier, or `all` for every workspace in the group.
    #[arg(long, default_value = grant::ALL_WORKSPACES, value_name = "WORKSPACE|all")]
    workspace: String,
    /// Optional condition in words narrowing this grant.
    #[arg(long, value_name = "TEXT")]
    limit: Option<String>,
    /// Lifetime of the grant (`day` only).
    #[arg(long = "for", default_value = "day", value_name = "LIFETIME")]
    lifetime: String,
    /// Where the general gave this direction (required from a seat; optional from a terminal).
    #[arg(long, value_name = "TEXT")]
    source: Option<String>,
    /// Print a JSON document, overriding $FORMATION_FORMAT (auto, human or json).
    #[arg(long)]
    pub(super) json: bool,
}

pub(super) fn run(env: &Env, args: Add, queue: &dyn Fn(&str) -> bool) -> ExitCode {
    let cmd = grant::Command::Set {
        effect: grant::GrantEffect::Grant,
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
