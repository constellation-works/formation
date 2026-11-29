//! Root command declaration.

use clap::Parser;

use crate::command::Command;

/// Coordinate local agent inboxes and check proposed shift rosters.
#[derive(Parser)]
#[command(version)]
pub(crate) struct Cli {
    #[command(subcommand)]
    pub(crate) command: Command,
}
