//! Install a published release and converge the skill and hooks.

use clap::Args;
use formation_core::Env;
use formation_core::app::update::{self, Command, HookProvider, Host, RELEASES};
use formation_core::app::watch::{ProbeLimits, ProbeOutput};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command as Process, ExitCode};
use std::time::Duration;

use super::common::probe::{run_process, stop_requested};
use crate::output;

/// The release asset for this platform, as the release workflow names it.
const ASSET: Option<&str> = if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
    Some("formation-aarch64-apple-darwin")
} else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
    Some("formation-x86_64-apple-darwin")
} else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
    Some("formation-aarch64-unknown-linux-gnu")
} else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
    Some("formation-x86_64-unknown-linux-gnu")
} else {
    None
};

/// How long one download may take in all.
const FETCH_TIMEOUT: Duration = Duration::from_secs(300);

/// How long `npm install -g` may take.
const NPM_TIMEOUT: Duration = Duration::from_secs(600);

/// How long the converging `formation init` may take.
const INIT_TIMEOUT: Duration = Duration::from_secs(120);

/// Variables a child may see; everything else, session credentials included, is cleared
/// (STD-05 R10-R12). Proxies and CA bundles reach curl and npm; the provider and Formation roots
/// reach the converging `init`.
pub(crate) const CHILD_ENV: &[&str] = &[
    "PATH",
    "HOME",
    "TMPDIR",
    "LANG",
    "LC_ALL",
    "HTTPS_PROXY",
    "https_proxy",
    "HTTP_PROXY",
    "http_proxy",
    "ALL_PROXY",
    "all_proxy",
    "NO_PROXY",
    "no_proxy",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "CURL_CA_BUNDLE",
    "NODE_EXTRA_CA_CERTS",
    "NPM_CONFIG_PREFIX",
    "npm_config_prefix",
    "NPM_CONFIG_REGISTRY",
    "npm_config_registry",
    "NPM_CONFIG_USERCONFIG",
    "npm_config_userconfig",
    "FORMATION_HOME",
    "CLAUDE_CONFIG_DIR",
    "CODEX_HOME",
];

/// Install the newest Formation release, or an exact one, then refresh the skill and hooks.
#[derive(Args)]
#[command(after_help = concat!(
    "Without --version it installs the newest published release; it never moves a newer ",
    "build back. An executable from the @orbit-tools/formation npm package is upgraded with ",
    "`npm install -g`, or the command is printed when npm is not on PATH. Any other ",
    "executable is replaced only when it matches its version's published SHA-256, and only ",
    "with a download that matches the target's; a local build is reported, not replaced. ",
    "Afterwards it runs `formation init` with the new binary for the providers an earlier ",
    "init installed. Rerunning finishes a partial run.\n\n",
    "Examples:\n  formation update --check\n  formation update\n  formation update --version 0.3.0"
))]
pub(crate) struct Update {
    /// Install this exact release (for example 0.3.0) instead of the newest.
    #[arg(long, value_name = "X.Y.Z")]
    version: Option<String>,
    /// Report what would change without downloading or replacing anything.
    #[arg(long)]
    check: bool,
    /// Print the result as JSON.
    #[arg(long)]
    json: bool,
}

/// The host port: curl, npm and the new binary, each a supervised child with a fixed argument
/// vector, no shell and only the allowlisted environment.
struct Children<'e> {
    env: &'e [(&'static str, OsString)],
}

impl Children<'_> {
    fn process(&self, program: &Path) -> Process {
        let mut process = Process::new(program);
        process
            .env_clear()
            .envs(self.env.iter().map(|(name, value)| (*name, value)));
        process
    }

    fn curl(&self, curl: &Path) -> Process {
        let mut process = self.process(curl);
        process.args([
            "--disable",
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--retry",
            "3",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--connect-timeout",
            "30",
            // Idle deadline: a transfer slower than 1 KiB/s for 60 s ends (STD-03 R22).
            "--speed-limit",
            "1024",
            "--speed-time",
            "60",
        ]);
        process
    }
}

impl Host for Children<'_> {
    fn latest_url(&self, curl: &Path) -> Result<String, String> {
        let mut process = self.curl(curl);
        process.args(["--output", "/dev/null", "--write-out", "%{url_effective}"]);
        process.arg(format!("{RELEASES}/latest"));
        let url = child(process, FETCH_TIMEOUT)?;
        Ok(String::from_utf8_lossy(&url).into_owned())
    }

    fn download(&self, curl: &Path, url: &str, dest: &Path) -> Result<(), String> {
        let mut process = self.curl(curl);
        process.arg("--output").arg(dest).arg(url);
        child(process, FETCH_TIMEOUT)
            .map(drop)
            .map_err(|why| format!("could not download {url}: {why}"))
    }

    fn npm_install(&self, npm: &Path, spec: &str) -> Result<(), String> {
        let mut process = self.process(npm);
        process.args(["install", "-g", spec]);
        child(process, NPM_TIMEOUT).map(drop)
    }

    fn init(&self, exe: &Path, providers: &[HookProvider]) -> Result<serde_json::Value, String> {
        // A test harness never re-executes itself as the product (STD-03 R19): only an
        // executable named `formation`, as a release or npm installs it, is run.
        if exe.file_name().is_none_or(|name| name != "formation") {
            return Err(format!(
                "refusing to run {}: not a formation executable",
                exe.display()
            ));
        }
        let mut process = self.process(exe);
        process.arg("init");
        for provider in providers {
            process.args([
                "--provider",
                match provider {
                    HookProvider::Claude => "claude",
                    HookProvider::Codex => "codex",
                    HookProvider::Antigravity => "antigravity",
                },
            ]);
        }
        process.arg("--json");
        let out = child(process, INIT_TIMEOUT)?;
        serde_json::from_slice(&out).map_err(|error| format!("unreadable init report: {error}"))
    }
}

pub(crate) fn run(
    env: &Env,
    args: Update,
    exe: Option<PathBuf>,
    child_env: &[(&'static str, OsString)],
) -> ExitCode {
    let mode = output::resolve_mode(args.json);
    let command = Command {
        version: args.version,
        check: args.check,
        exe,
        current: env!("CARGO_PKG_VERSION"),
        asset: ASSET,
        host: &Children { env: child_env },
    };
    update::exec(env, command, |result| output::update(result, mode))
}

fn child(process: Process, timeout: Duration) -> Result<Vec<u8>, String> {
    let limits = ProbeLimits {
        probe_timeout: timeout,
        command_remaining: None,
    };
    match run_process(process, limits, &stop_requested) {
        ProbeOutput::Success { stdout } => Ok(stdout),
        ProbeOutput::Failed(why) => Err(why),
        ProbeOutput::Cancelled => Err(String::from("cancelled")),
    }
}
