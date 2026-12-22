//! Run one host adapter request through the supervised subprocess boundary.

use formation_core::app::roster::{FencePort, HostOutput, HostPort, host_close_fence};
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
    fixed_directory: bool,
}

impl Host {
    pub(crate) fn new(env: &[(&'static str, OsString)]) -> Self {
        Self {
            env: env.to_vec(),
            fixed_directory: false,
        }
    }

    /// Run a host-provisioned fence provider with a fixed PATH and working directory.
    pub(crate) fn fence() -> Self {
        Self {
            env: vec![("PATH", OsString::from("/usr/bin:/bin:/usr/sbin:/sbin"))],
            fixed_directory: true,
        }
    }
}

impl HostPort for Host {
    fn run(&self, program: &Path, args: &[String], timeout: Duration) -> HostOutput {
        let mut process = Command::new(program);
        process
            .args(args)
            .env_clear()
            .envs(self.env.iter().map(|(name, value)| (*name, value)));
        if self.fixed_directory {
            process.current_dir("/");
        }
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

pub(crate) struct HostFence;

impl FencePort for HostFence {
    fn installed(&self) -> Result<bool, formation_core::Error> {
        host_close_fence().map(|found| found.is_some())
    }

    fn observe(
        &self,
        args: &[String],
        timeout: Duration,
    ) -> Result<(String, Vec<u8>), formation_core::Error> {
        let failed = |message: &str| {
            formation_core::Error::new(
                formation_core::Kind::Refused,
                "group_close_refused",
                std::io::Error::other(message.to_owned()),
            )
        };
        let (program, owner) =
            host_close_fence()?.ok_or_else(|| failed("external fence verifier was removed"))?;
        match Host::fence().run(&program, args, timeout) {
            HostOutput::Success(bytes) => Ok((owner, bytes)),
            HostOutput::Failed(_) => Err(failed("external fence verifier failed")),
        }
    }
}
