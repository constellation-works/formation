//! `formation mail join` argument mapping and Scribe seat discovery.

use clap::Args;
use formation_core::Env;
use formation_core::app::mail;
use formation_core::app::mail::Command;
use formation_core::app::watch::{ProbeLimits, ProbeOutput};
use std::process::{Command as ProcessCommand, ExitCode};
use std::time::Duration;

use crate::command::common::probe::run_scribe_process;
use crate::output::{self, Mode};

/// Register this seat, or rebind it to this session.
///
/// A single positional is always the seat; use --room when omitting the seat.
#[derive(Args)]
pub(super) struct Join {
    /// Seat name to register or rebind.
    pub(super) name: Option<String>,
    /// Room name or directory path.
    #[arg(value_name = "ROOM", conflicts_with = "room")]
    pub(super) room_pos: Option<String>,
}

pub(super) fn run(mut env: Env, explicit_room: bool, args: Join, mode: Mode) -> ExitCode {
    let name = match args.name {
        Some(name) => name,
        None => match env.scribe_join(explicit_room, run_scribe) {
            Ok((resolved, name)) => {
                env = resolved;
                name
            }
            Err(error) => return output::mail_failure(&error, mode),
        },
    };
    mail::exec(&env, Command::Join(name), |result| {
        output::mail_result(result, mode)
    })
}

fn run_scribe() -> Result<Vec<u8>, String> {
    let mut process = ProcessCommand::new("scribe");
    process.args(["group", "list", "--json"]);
    let limits = ProbeLimits {
        probe_timeout: Duration::from_secs(10),
        command_remaining: None,
    };
    match run_scribe_process(process, limits) {
        ProbeOutput::Success { stdout } => Ok(stdout),
        ProbeOutput::Failed(message) => Err(message),
        ProbeOutput::Cancelled => Err("scribe lookup cancelled".to_owned()),
    }
}
