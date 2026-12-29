//! `formation mail join` argument mapping and the supervised Scribe port.

use clap::Args;
use formation_core::Env;
use formation_core::app::mail;
use formation_core::app::mail::Command;
use formation_core::app::watch::{ProbeLimits, ProbeOutput};
use std::ffi::OsString;
use std::process::{Command as ProcessCommand, ExitCode};
use std::time::Duration;

use crate::command::common::probe::run_scribe_process;
use crate::output::{self, Mode};

/// Paths used to locate Scribe, its store and the selected provider's transcripts.
/// The membership request separately supplies just the bound session variable.
pub(crate) const SCRIBE_ENV: &[&str] = &[
    "PATH",
    "HOME",
    "TMPDIR",
    "SCRIBE_ROOT",
    "CODEX_HOME",
    "CLAUDE_CONFIG_DIR",
    "ANTIGRAVITY_APP_DATA_DIR",
];

/// Register this seat, or rebind it to this session.
#[derive(Args)]
#[command(
    after_help = "With --scribe-id at opening, a join also requests Scribe membership.\n\
Scribe can then save typed messages. A failed request leaves the Formation seat joined.\n\
Omitting the seat is deprecated. Use formation mail join <seat> --group <group>.\n\
Legacy lookup still works for linked Scribe groups with named seats."
)]
pub(super) struct Join {
    /// Seat name to register or rebind.
    pub(super) name: Option<String>,
}

struct ScribeProcess<'a>(&'a [(&'a str, OsString)]);

impl ScribeProcess<'_> {
    fn command(&self) -> ProcessCommand {
        let mut child = ProcessCommand::new("scribe");
        child
            .env_clear()
            .envs(self.0.iter().map(|(key, value)| (*key, value)));
        child
    }

    fn list(&self) -> Result<Vec<u8>, String> {
        let mut child = self.command();
        child.args(["group", "list", "--json"]);
        capture(child)
    }
}

impl mail::Scribe for ScribeProcess<'_> {
    fn show(&self, group: &str) -> Option<Vec<u8>> {
        let mut child = self.command();
        child.args(["group", "show", "--json", "--", group]);
        capture(child).ok()
    }

    fn join(&self, request: mail::ScribeJoin<'_>) -> bool {
        let mut child = self.command();
        child.env(request.session.0, request.session.1).args([
            "--provider",
            request.provider,
            "group",
            "join",
        ]);
        if !request.seatless {
            child.arg(format!("--as={}", request.seat));
        }
        child.arg(format!("--author={}", request.author));
        if !request.seatless
            && let Some(role) = request.role
        {
            child.arg(format!("--role={role}"));
        }
        child.args(["--", request.group]);
        capture(child).is_ok()
    }
}

pub(super) fn run(env: Env, args: Join, mode: Mode, paths: &[(&str, OsString)]) -> ExitCode {
    let port = ScribeProcess(paths);
    let unnamed = args.name.is_none();
    let (env, name, scribe) = match args.name {
        Some(name) => (env, name, Some(&port as &dyn mail::Scribe)),
        None => match env.scribe_join(|| port.list()) {
            Ok((env, name)) => (env, name, None),
            Err(error) => return output::unnamed_join(Err(error), mode),
        },
    };
    mail::exec(&env, Command::Join { name, scribe }, |result| {
        if unnamed {
            output::unnamed_join(result, mode)
        } else {
            output::mail_result(result, mode)
        }
    })
}

fn capture(process: ProcessCommand) -> Result<Vec<u8>, String> {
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
