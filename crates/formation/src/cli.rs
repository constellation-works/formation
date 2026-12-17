//! Owns the root command declaration and may import command, clap and cw-cli.

use clap::{CommandFactory, Parser};

use crate::command::Command;

/// Coordinate local agent inboxes and check proposed shift rosters.
#[derive(Parser)]
#[command(version)]
pub(crate) struct Cli {
    #[command(subcommand)]
    pub(crate) command: Command,
}

/// The root command: the derived commands plus the kit's `completions <shell>`.
pub(crate) fn root() -> clap::Command {
    Cli::command().subcommand(cw_cli::completion::command())
}

/// The root command a completion script is generated from: [`root`] without `--version`. The kit
/// copies the visible arguments onto a bare command, and clap's debug assertions reject a copied
/// version action there, so the script leaves `-V` out.
pub(crate) fn completion_root() -> clap::Command {
    root().disable_version_flag(true)
}
