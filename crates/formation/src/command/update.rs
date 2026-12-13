//! Install a published release and converge the skill and hooks.

use clap::Args;
use formation_core::Env;
use formation_core::app::update::{self, Command, HookProvider, Host, RELEASES};
use formation_core::app::watch::{ProbeLimits, ProbeOutput};
use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command as Process, ExitCode};
use std::time::{Duration, Instant};

use super::common::probe::{SignalGuard, run_process, stop_requested};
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
    "executable is replaced only when it matches its version's signed SHA-256. A version ",
    "change verifies the target release checksum signature with openssl before installing. ",
    "Afterwards it runs `formation init` with the new binary for the providers an earlier ",
    "init installed. Rerunning finishes a partial run.\n\n",
    "Examples:\n  formation update --check\n  formation update\n  formation update --version X.Y.Z"
))]
pub(crate) struct Update {
    /// Install this exact release (for example X.Y.Z) instead of the newest.
    #[arg(long, value_name = "X.Y.Z")]
    version: Option<String>,
    /// Report what would change and leave the installation unchanged.
    #[arg(long)]
    check: bool,
    /// Print the result as JSON.
    #[arg(long)]
    json: bool,
}

/// Run curl, openssl, npm and the new binary as supervised children with fixed arguments
/// and an allowlisted environment.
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

    /// `curl` with the shared limits; `--fail` unless the caller reads the HTTP status itself.
    fn curl(&self, curl: &Path, fail: bool) -> Process {
        let mut process = self.process(curl);
        process.arg("--disable");
        if fail {
            process.arg("--fail");
        }
        process.args([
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
            // No release asset exceeds the core's 256 MiB read cap.
            "--max-filesize",
            "268435456",
        ]);
        process
    }
}

impl Host for Children<'_> {
    fn latest_url(&self, curl: &Path) -> Result<String, String> {
        let mut process = self.curl(curl, true);
        process.args(["--output", "/dev/null", "--write-out", "%{url_effective}"]);
        process.arg(format!("{RELEASES}/latest"));
        let url = child(process, FETCH_TIMEOUT)?;
        Ok(String::from_utf8_lossy(&url).into_owned())
    }

    fn fetch(&self, curl: &Path, url: &str) -> Result<Option<Vec<u8>>, String> {
        // A pipe cannot be rewound by curl between retries. Run each attempt separately so
        // a transient error body cannot be mistaken for the final checksum. The retry rules
        // are curl's own: its transient HTTP statuses, `Retry-After` in seconds when the
        // server sends one and otherwise a backoff of 1, 2 then 4 seconds.
        let deadline = Instant::now() + FETCH_TIMEOUT;
        for attempt in 0..=3 {
            let mut process = self.curl(curl, false);
            process
                .args([
                    "--retry",
                    "0",
                    "--max-filesize",
                    "16384",
                    "--write-out",
                    "\n%{http_code} %header{retry-after}",
                ])
                .arg(url);
            let remaining = deadline.saturating_duration_since(Instant::now());
            let mut delay = Duration::from_secs(1 << attempt);
            match child(process, remaining) {
                Ok(out) => {
                    let split = out
                        .iter()
                        .rposition(|byte| *byte == b'\n')
                        .ok_or_else(|| format!("could not fetch {url}: no HTTP status"))?;
                    let (body, trailer) = (&out[..split], &out[split + 1..]);
                    let trailer = String::from_utf8_lossy(trailer);
                    let mut fields = trailer.split_whitespace();
                    let status = fields.next().unwrap_or_default();
                    match status {
                        "200" => return Ok(Some(body.to_vec())),
                        "404" => return Ok(None),
                        "408" | "429" | "500" | "502" | "503" | "504" | "522" | "524"
                            if attempt < 3 =>
                        {
                            // A header curl cannot print, or one that is not a whole number of
                            // seconds, leaves the backoff in place.
                            if let Some(seconds) =
                                fields.next().and_then(|value| value.parse::<u64>().ok())
                            {
                                delay = Duration::from_secs(seconds);
                            }
                        }
                        other => {
                            return Err(format!("could not fetch {url}: HTTP {other}"));
                        }
                    }
                }
                Err(why) if attempt == 3 || stop_requested() => {
                    return Err(format!("could not fetch {url}: {why}"));
                }
                Err(_) => {}
            }
            if deadline.saturating_duration_since(Instant::now()) <= delay {
                return Err(format!("could not fetch {url}: timed out"));
            }
            let until = Instant::now() + delay;
            while Instant::now() < until {
                if stop_requested() {
                    return Err(format!("could not fetch {url}: cancelled"));
                }
                std::thread::sleep(
                    Duration::from_millis(50).min(until.saturating_duration_since(Instant::now())),
                );
            }
        }
        unreachable!("the final attempt always returns")
    }

    fn verify(
        &self,
        openssl: &Path,
        public_key: &str,
        manifest: &[u8],
        signature: &[u8],
    ) -> Result<(), String> {
        // OpenSSL expects paths. Use private temporary files away from the install directory,
        // also during --check. Their handles remove them on return, including on failure.
        let dir = existing_cache();
        let temp = |bytes: &[u8]| -> Result<tempfile::NamedTempFile, String> {
            let mut file =
                tempfile::NamedTempFile::new_in(&dir).map_err(|error| error.to_string())?;
            file.write_all(bytes).map_err(|error| error.to_string())?;
            Ok(file)
        };
        let key = temp(public_key.as_bytes())?;
        let manifest = temp(manifest)?;
        let signature = temp(signature)?;
        let mut process = self.process(openssl);
        process
            .args(["dgst", "-sha256", "-verify"])
            .arg(key.path())
            .arg("-signature")
            .arg(signature.path())
            .arg(manifest.path());
        child(process, Duration::from_secs(10)).map(drop)
    }

    fn download(&self, curl: &Path, url: &str, dest: &Path) -> Result<(), String> {
        let mut process = self.curl(curl, true);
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

    fn npm_root(&self, npm: &Path) -> Result<PathBuf, String> {
        let mut process = self.process(npm);
        process.args(["root", "-g"]);
        // `npm root -g` only reads, so none of npm's per-run writes are wanted: the debug and
        // timing logs, update-notifier file beside the cache, cache directory under HOME and Node's
        // compile cache under TMPDIR. npm creates a missing cache directory before it runs, so the
        // cache must name one that already exists (`existing_cache`). None of these settings
        // changes the prefix npm reports.
        process
            .env("npm_config_logs_max", "0")
            .env("npm_config_timing", "false")
            .env("npm_config_update_notifier", "false")
            .env("npm_config_cache", existing_cache())
            .env("NODE_DISABLE_COMPILE_CACHE", "1");
        let out = child(process, NPM_TIMEOUT)?;
        let root = String::from_utf8_lossy(&out).trim().to_owned();
        if root.is_empty() {
            return Err(String::from("`npm root -g` printed nothing"));
        }
        Ok(PathBuf::from(root))
    }

    fn npm_version(&self, wrapper: &Path) -> Result<String, String> {
        let mut process = self.process(wrapper);
        process.arg("--version");
        let out = child(process, NPM_TIMEOUT)?;
        String::from_utf8(out).map_err(|error| format!("unreadable version output: {error}"))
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

/// The npm cache for a read-only query: the temp directory, or its nearest existing ancestor when
/// `TMPDIR` names a removed directory, so npm's mkdir never creates the temp path. A relative
/// `TMPDIR` that names nothing falls back to `.`.
fn existing_cache() -> PathBuf {
    std::env::temp_dir()
        .ancestors()
        .find(|dir| dir.is_dir())
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}

pub(crate) fn run(
    env: &Env,
    args: Update,
    exe: Option<PathBuf>,
    child_env: &[(&'static str, OsString)],
) -> ExitCode {
    let _signals = SignalGuard::install();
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
