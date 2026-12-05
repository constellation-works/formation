//! Install a published release and converge the skill and hooks.

use clap::Args;
use formation_core::Env;
use formation_core::app::update::{self, Command, HookProvider, Host, RELEASES};
use formation_core::app::watch::{ProbeLimits, ProbeOutput};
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

/// How long one download or checksum may take.
const FETCH_TIMEOUT: Duration = Duration::from_secs(300);

/// How long `npm install -g` may take.
const NPM_TIMEOUT: Duration = Duration::from_secs(600);

/// How long the converging `formation init` may take.
const INIT_TIMEOUT: Duration = Duration::from_secs(120);

/// Install the newest Formation release, or an exact one, then refresh the skill and hooks.
#[derive(Args)]
#[command(after_help = concat!(
    "Without --version it installs the newest published release; it never moves a newer ",
    "build back. The download is checked against the release's SHA-256 file before the ",
    "executable is replaced. An executable from the @orbit-tools/formation npm package is ",
    "upgraded with `npm install -g` instead, or the command is printed when npm is not on ",
    "PATH. Afterwards it runs `formation init` with the new binary for the providers an ",
    "earlier init installed. Rerunning finishes a partial run.\n\n",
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

/// The host port: curl, the system checksum tool, npm and the new binary, each a supervised
/// child.
struct Children;

impl Host for Children {
    fn latest_tag(&self) -> Result<String, String> {
        let mut process = curl();
        process.args(["--output", "/dev/null", "--write-out", "%{url_effective}"]);
        process.arg(format!("{RELEASES}/latest"));
        let url = child(process, FETCH_TIMEOUT)?;
        let url = String::from_utf8_lossy(&url);
        url.trim()
            .rsplit_once("/tag/")
            .map(|(_, tag)| tag.to_owned())
            .ok_or_else(|| format!("no published release found at {RELEASES}"))
    }

    fn download(&self, url: &str, dest: &Path) -> Result<(), String> {
        let mut process = curl();
        process.arg("--output").arg(dest).arg(url);
        child(process, FETCH_TIMEOUT)
            .map(drop)
            .map_err(|why| format!("could not download {url}: {why}"))
    }

    fn sha256(&self, path: &Path) -> Result<String, String> {
        let mut process = Process::new("sh");
        process
            .args([
                "-c",
                "if command -v sha256sum >/dev/null 2>&1; then sha256sum \"$1\"; \
                 elif command -v shasum >/dev/null 2>&1; then shasum -a 256 \"$1\"; \
                 else echo 'sha256sum or shasum is required' >&2; exit 1; fi",
                "sh",
            ])
            .arg(path);
        let out = child(process, FETCH_TIMEOUT)?;
        Ok(String::from_utf8_lossy(&out)
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase())
    }

    fn npm_install(&self, spec: &str) -> Result<bool, String> {
        let mut probe = Process::new("sh");
        probe.args(["-c", "command -v npm"]);
        if child(probe, FETCH_TIMEOUT).is_err() {
            return Ok(false);
        }
        let mut process = Process::new("npm");
        process.args(["install", "-g", spec]);
        child(process, NPM_TIMEOUT).map(|_| true)
    }

    fn init(&self, exe: &Path, providers: &[HookProvider]) -> Result<serde_json::Value, String> {
        let mut process = Process::new(exe);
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

pub(crate) fn run(env: &Env, args: Update, exe: Option<PathBuf>) -> ExitCode {
    let mode = output::resolve_mode(args.json);
    let command = Command {
        version: args.version,
        check: args.check,
        exe,
        current: env!("CARGO_PKG_VERSION"),
        asset: ASSET,
        host: &Children,
    };
    update::exec(env, command, |result| output::update(result, mode))
}

fn curl() -> Process {
    let mut process = Process::new("curl");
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
    ]);
    process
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
