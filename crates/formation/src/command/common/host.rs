//! Run one host adapter request through the supervised subprocess boundary.

use formation_core::app::roster::{HostOutput, HostPort};
use formation_core::app::watch::{ProbeLimits, ProbeOutput};
use std::ffi::OsString;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use super::probe::{run_process, stop_requested};

/// Variables a host adapter receives; everything else is cleared. The adapter starts sessions
/// in the provider's account and the same Formation home.
pub(crate) const CHILD_ENV: &[&str] = &[
    "PATH",
    "HOME",
    "TMPDIR",
    "XDG_RUNTIME_DIR",
    "FORMATION_HOME",
    "CODEX_HOME",
    "CLAUDE_CONFIG_DIR",
];

/// Host adapter port backed by supervised child processes.
pub(crate) struct Host {
    env: Vec<(&'static str, OsString)>,
}

impl Host {
    pub(crate) fn new(env: &[(&'static str, OsString)]) -> Self {
        Self { env: env.to_vec() }
    }
}

impl HostPort for Host {
    fn run(&self, program: &Path, args: &[String], timeout: Duration) -> HostOutput {
        let mut process = Command::new(program);
        process
            .args(args)
            .env_clear()
            .envs(self.env.iter().map(|(name, value)| (*name, value)));
        let limits = ProbeLimits {
            probe_timeout: timeout,
            command_remaining: None,
        };
        match run_process(process, limits, &stop_requested) {
            ProbeOutput::Success { stdout } => HostOutput::Success(stdout),
            ProbeOutput::Failed(message) => HostOutput::Failed(message),
            ProbeOutput::Cancelled => HostOutput::Failed("host request cancelled".to_owned()),
        }
    }
}
