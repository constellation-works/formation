//! Owns the root command declaration and may import command, clap and cw-cli.

use clap::Parser;

use crate::command::Command;

/// Coordinate local agent inboxes and check proposed shift rosters.
#[derive(Parser)]
#[command(version)]
pub(crate) struct Cli {
    #[command(subcommand)]
    pub(crate) command: Command,
}
