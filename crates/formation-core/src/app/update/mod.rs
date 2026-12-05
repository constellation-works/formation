//! The `update` app: `formation update`, which installs a published release of the executable
//! and then converges the installed skill and hooks through `formation init`.
//!
//! The app decides; the CLI's host port performs each network, checksum and child-process step.
//! An executable inside the `@orbit-tools/formation` npm package is upgraded through npm, never
//! overwritten. Any other executable is replaced in place by the release asset for this platform,
//! after its SHA-256 matches the release's checksum file. Rerunning finishes a partial run: the
//! binary step is skipped once the version matches, and init is idempotent.

mod version;

use cw_base::{Error, Kind};
use formation_store::scaffold;
use std::path::{Path, PathBuf};

use crate::Env;
use crate::composition;
use crate::runtime::{self, App, AuditAction, Ctx, RoomAccess};
use version::Version;

pub use super::init::HookProvider;

/// The repository that publishes Formation releases.
pub const RELEASES: &str = "https://github.com/constellation-works/formation/releases";

/// The npm package that owns an npm install.
pub const NPM_PACKAGE: &str = "@orbit-tools/formation";

/// Side effects `update` asks of its host.
pub trait Host {
    /// The tag of the newest published release, such as `v0.3.0`.
    ///
    /// # Errors
    /// Why the release could not be resolved.
    fn latest_tag(&self) -> Result<String, String>;

    /// Download `url` to `dest`.
    ///
    /// # Errors
    /// Why the download failed.
    fn download(&self, url: &str, dest: &Path) -> Result<(), String>;

    /// The lowercase hex SHA-256 of the file at `path`.
    ///
    /// # Errors
    /// Why it could not be computed.
    fn sha256(&self, path: &Path) -> Result<String, String>;

    /// Run `npm install -g <spec>`; `Ok(false)` when npm is not on `PATH`.
    ///
    /// # Errors
    /// Why npm failed.
    fn npm_install(&self, spec: &str) -> Result<bool, String>;

    /// Run `<exe> init --json` for `providers`, returning its JSON report.
    ///
    /// # Errors
    /// Why init failed.
    fn init(&self, exe: &Path, providers: &[HookProvider]) -> Result<serde_json::Value, String>;
}

/// An `update` command.
pub struct Command<'a> {
    /// The exact release to install, `X.Y.Z` or `vX.Y.Z`; `None` installs the newest.
    pub version: Option<String>,
    /// Report without changing anything.
    pub check: bool,
    /// The running executable, when the host could locate it.
    pub exe: Option<PathBuf>,
    /// The running executable's version.
    pub current: &'a str,
    /// The release asset name for this platform, or `None` on an unsupported one.
    pub asset: Option<&'a str>,
    /// The host port.
    pub host: &'a dyn Host,
}

/// Who owns the executable.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Owner {
    /// The `@orbit-tools/formation` npm package.
    Npm,
    /// Nothing `update` knows: a release install or a local build, replaced in place.
    Standalone,
}

/// What happened to the executable.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// Already at the target version.
    Current,
    /// `--check`: the executable would be replaced.
    WouldReplace,
    /// `--check`: npm would install the target.
    WouldNpmInstall,
    /// Replaced by the verified release asset.
    Replaced,
    /// Upgraded through npm.
    NpmInstalled,
    /// npm is not on `PATH`: `command` is left to the operator.
    NpmCommand,
}

/// What `formation update` did.
#[derive(Debug, serde::Serialize)]
pub struct Report {
    /// The running executable.
    pub binary: PathBuf,
    /// Who owns it.
    pub owner: Owner,
    /// The running version.
    pub current: String,
    /// The version installed or checked.
    pub target: String,
    /// What happened to the executable.
    pub action: Action,
    /// The npm command, for an npm-owned executable that is not current.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// The `formation init` report from the converge step, when it ran.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub init: Option<serde_json::Value>,
    /// Whether anything changed.
    pub changed: bool,
    /// Steps left to the operator.
    pub next: Vec<String>,
}

struct Update<'a>(std::marker::PhantomData<&'a ()>);

impl<'a> App for Update<'a> {
    type Command = Command<'a>;

    type Outcome = Report;

    fn room_access<'c>(_: &'c Command<'a>) -> RoomAccess<'c> {
        RoomAccess::None
    }

    fn audit(_: &Command<'a>) -> Option<AuditAction> {
        None
    }

    fn run(ctx: &Ctx<'_>, cmd: Command<'a>) -> Result<Report, Error> {
        let roots = composition::init_roots(ctx.env)?;
        update(&roots.formation, &cmd)
    }
}

/// Install a release and converge the skill and hooks.
pub fn exec<R>(env: &Env, cmd: Command<'_>, finish: impl FnOnce(Result<Report, Error>) -> R) -> R {
    runtime::exec::<Update<'_>, R>(env, cmd, finish)
}

fn update(formation_home: &Path, cmd: &Command<'_>) -> Result<Report, Error> {
    let current = Version::parse(cmd.current).ok_or_else(|| {
        refused(
            "update_version",
            format!("invalid running version {}", cmd.current),
        )
    })?;
    let target = match &cmd.version {
        Some(raw) => Version::parse(raw).ok_or_else(|| {
            refused(
                "update_version",
                format!("invalid version {raw}; pass X.Y.Z"),
            )
        })?,
        None => {
            let tag = cmd
                .host
                .latest_tag()
                .map_err(|why| failed("update_resolve", why))?;
            let latest = Version::parse(&tag)
                .ok_or_else(|| failed("update_resolve", format!("unexpected release tag {tag}")))?;
            // The newest release never downgrades a newer build; `--version` may.
            latest.max(current)
        }
    };
    let exe = cmd
        .exe
        .as_deref()
        .ok_or_else(|| refused("update_binary", "cannot locate the running executable"))?;
    let binary = scaffold::canonical(exe)?;
    let owner = if is_npm(&binary) {
        Owner::Npm
    } else {
        Owner::Standalone
    };
    let command = (owner == Owner::Npm && target != current)
        .then(|| format!("npm install -g {NPM_PACKAGE}@{target}"));
    let mut report = Report {
        binary: binary.clone(),
        owner,
        current: current.to_string(),
        target: target.to_string(),
        action: Action::Current,
        command,
        init: None,
        changed: false,
        next: Vec::new(),
    };
    if target != current {
        report.action = match (owner, cmd.check) {
            (Owner::Npm, true) => Action::WouldNpmInstall,
            (Owner::Standalone, true) => Action::WouldReplace,
            (Owner::Npm, false) => npm(cmd.host, target)?,
            (Owner::Standalone, false) => replace(cmd, &binary, target)?,
        };
    }
    report.changed = matches!(report.action, Action::Replaced | Action::NpmInstalled);
    if report.action == Action::NpmCommand {
        if let Some(command) = &report.command {
            report.next.push(format!(
                "npm is not on PATH: run `{command}`, then `formation update`."
            ));
        }
        return Ok(report);
    }
    if cmd.check {
        return Ok(report);
    }
    let providers = super::init::installed_providers(&formation_home.join("init.json"))?;
    if providers.is_empty() {
        report.next.push(String::from(
            "No `formation init` install is recorded; run `formation init` to install the skill and hooks.",
        ));
        return Ok(report);
    }
    // The executable is already installed: a converge failure is reported, not fatal.
    let init = match cmd.host.init(&binary, &providers) {
        Ok(init) => init,
        Err(why) => {
            report.next.push(format!(
                "formation init did not run with the new binary ({why}); run `formation init`."
            ));
            return Ok(report);
        }
    };
    if init.get("changed").and_then(serde_json::Value::as_bool) == Some(true) {
        report.changed = true;
    }
    if let Some(steps) = init.get("next").and_then(serde_json::Value::as_array)
        && report.changed
    {
        report.next.extend(
            steps
                .iter()
                .filter_map(serde_json::Value::as_str)
                .map(str::to_owned),
        );
    }
    report.init = Some(init);
    Ok(report)
}

fn npm(host: &dyn Host, target: Version) -> Result<Action, Error> {
    let spec = format!("{NPM_PACKAGE}@{target}");
    match host.npm_install(&spec) {
        Ok(true) => Ok(Action::NpmInstalled),
        Ok(false) => Ok(Action::NpmCommand),
        Err(why) => Err(failed(
            "update_npm",
            format!("npm install -g {spec} failed: {why}"),
        )),
    }
}

/// Download the release asset beside the executable, verify it and rename it over.
fn replace(cmd: &Command<'_>, binary: &Path, target: Version) -> Result<Action, Error> {
    let asset = cmd.asset.ok_or_else(|| {
        refused(
            "update_platform",
            "no Formation release is built for this platform; build it with `make install`",
        )
    })?;
    let dir = binary
        .parent()
        .ok_or_else(|| refused("update_binary", "the executable has no directory"))?;
    let base = format!("{RELEASES}/download/v{target}");
    let staged = dir.join(format!(".formation.update.{}", std::process::id()));
    let checksum = dir.join(format!(".formation.update.{}.sha256", std::process::id()));
    let result = (|| {
        cmd.host
            .download(&format!("{base}/{asset}.sha256"), &checksum)
            .map_err(|why| failed("update_download", why))?;
        let expected = match scaffold::inspect(&checksum)? {
            scaffold::Entry::File { bytes, .. } => String::from_utf8_lossy(&bytes)
                .split_whitespace()
                .next()
                .unwrap_or_default()
                .to_ascii_lowercase(),
            scaffold::Entry::Missing
            | scaffold::Entry::Dir
            | scaffold::Entry::Link
            | scaffold::Entry::Other => String::new(),
        };
        if expected.len() != 64 || !expected.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(failed(
                "update_checksum",
                format!("invalid SHA-256 for {asset} v{target}"),
            ));
        }
        cmd.host
            .download(&format!("{base}/{asset}"), &staged)
            .map_err(|why| failed("update_download", why))?;
        let actual = cmd
            .host
            .sha256(&staged)
            .map_err(|why| failed("update_checksum", why))?;
        if actual != expected {
            return Err(failed(
                "update_checksum",
                format!("SHA-256 mismatch for {asset} v{target}; nothing was replaced"),
            ));
        }
        scaffold::chmod(&staged, 0o755)?;
        scaffold::rename(&staged, binary)
    })();
    let _ = scaffold::remove(&checksum);
    if result.is_err() {
        let _ = scaffold::remove(&staged);
    }
    result.map(|()| Action::Replaced)
}

/// Whether `binary` sits inside the npm package (`…/node_modules/@orbit-tools/formation/…`).
fn is_npm(binary: &Path) -> bool {
    let parts: Vec<_> = binary.components().map(|part| part.as_os_str()).collect();
    parts
        .windows(3)
        .any(|run| run[0] == "node_modules" && run[1] == "@orbit-tools" && run[2] == "formation")
}

fn refused(code: &'static str, message: impl Into<String>) -> Error {
    Error::new(Kind::Refused, code, std::io::Error::other(message.into()))
}

fn failed(code: &'static str, message: impl Into<String>) -> Error {
    Error::new(Kind::Io, code, std::io::Error::other(message.into()))
}
