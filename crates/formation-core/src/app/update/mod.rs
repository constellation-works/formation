//! The `update` app: `formation update`, which installs a published release of the executable
//! and then converges the installed skill and hooks through `formation init`.
//!
//! The CLI's host port runs each child (`curl`, `openssl`, `npm`, the new binary) with a fixed
//! argument vector under the supervised-process adapter. Ownership is established before
//! anything is overwritten (STD-03 R29): an executable inside the `@orbit-tools/formation` npm
//! package is upgraded through npm, never overwritten; any other executable is replaced only when
//! its SHA-256 matches its own version's signed checksum, which shows it is an unchanged
//! release binary that can be downloaded again. A local build is reported, never replaced. The
//! new release must match its own signed SHA-256 before it is renamed over the old one.
//! Rerunning finishes a partial run: the binary step is skipped once the version matches, and
//! init is idempotent.

mod version;

use cw_base::{Error, Kind};
use formation_store::scaffold;
use sha2::{Digest, Sha256};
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

/// The largest executable `update` reads or accepts.
const BINARY_CAP: u64 = 256 * 1024 * 1024;

const MANIFEST: &str = "formation-checksums.txt";

const PUBLIC_KEY: &str = include_str!("../../../../../release-signing.pub");

/// Children `update` asks its host to run. Each takes the absolute program it resolved.
pub trait Host {
    /// Follow `<RELEASES>/latest` with `curl` and return the final URL.
    ///
    /// # Errors
    /// Why the request failed.
    fn latest_url(&self, curl: &Path) -> Result<String, String>;

    /// Fetch the small file at `url` with `curl` into memory; `None` when it is not published
    /// (HTTP 404).
    ///
    /// # Errors
    /// Why the request failed, any other HTTP status included.
    fn fetch(&self, curl: &Path, url: &str) -> Result<Option<Vec<u8>>, String>;

    /// Verify the exact manifest bytes with the pinned public key and detached signature.
    ///
    /// # Errors
    /// Why verification failed.
    fn verify(
        &self,
        openssl: &Path,
        public_key: &str,
        manifest: &[u8],
        signature: &[u8],
    ) -> Result<(), String>;

    /// Download `url` with `curl` into `dest`, an empty file this run created.
    ///
    /// # Errors
    /// Why the download failed.
    fn download(&self, curl: &Path, url: &str, dest: &Path) -> Result<(), String>;

    /// Run `npm root -g` and return the global package directory it prints.
    ///
    /// # Errors
    /// Why npm failed.
    fn npm_root(&self, npm: &Path) -> Result<PathBuf, String>;

    /// Run `npm install -g <spec>`.
    ///
    /// # Errors
    /// Why npm failed.
    fn npm_install(&self, npm: &Path, spec: &str) -> Result<(), String>;

    /// Run the package wrapper to materialize the binary and return its version output.
    ///
    /// # Errors
    /// Why the wrapper failed.
    fn npm_version(&self, wrapper: &Path) -> Result<String, String>;

    /// Run `<exe> init --provider … --json`, returning its JSON report.
    ///
    /// # Errors
    /// Why init failed or was refused.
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
    /// An unchanged release binary: its SHA-256 matches its version's published one.
    Release,
    /// Not a published release: a local build, or a binary changed since it was installed.
    Unrecognized,
    /// Not checked, because nothing is to be replaced.
    Unchecked,
}

/// What happened to the executable.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// Already at the target version.
    Current,
    /// `--check`: the executable would be replaced.
    WouldReplace,
    /// `--check`: the target platform checksum is absent, so availability is unverified.
    TargetUnverified,
    /// `--check`: npm would install the target.
    WouldNpmInstall,
    /// Replaced by the verified release asset.
    Replaced,
    /// Upgraded through npm.
    NpmInstalled,
    /// Left to the operator: `command` says what to run, `next` why.
    Report,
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
    /// The command that installs the target, when the operator must run it.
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

/// The download target this run creates beside the executable, so the final rename stays on
/// one filesystem. It is created exclusively under an unpredictable name, so `curl` never
/// writes through a planted link.
struct Staging(PathBuf);

impl Staging {
    fn create(dir: &Path) -> Result<Self, Error> {
        let pid = std::process::id();
        for attempt in 0..16_u32 {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |since| since.subsec_nanos());
            let path = dir.join(format!(".formation.update.{pid}.{nanos:08x}{attempt}"));
            if scaffold::create_new(&path)? {
                return Ok(Self(path));
            }
        }
        Err(failed(
            "update_binary",
            format!("could not create a staging file in {}", dir.display()),
        ))
    }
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
        update(ctx.env, &roots.formation, &cmd)
    }
}

/// Install a release and converge the skill and hooks.
pub fn exec<R>(env: &Env, cmd: Command<'_>, finish: impl FnOnce(Result<Report, Error>) -> R) -> R {
    runtime::exec::<Update<'_>, R>(env, cmd, finish)
}

fn update(env: &Env, formation_home: &Path, cmd: &Command<'_>) -> Result<Report, Error> {
    let current = Version::parse(cmd.current).ok_or_else(|| {
        refused(
            "update_version",
            format!("invalid running version {}", cmd.current),
        )
    })?;
    let exe = cmd
        .exe
        .as_deref()
        .ok_or_else(|| refused("update_binary", "cannot locate the running executable"))?;
    let binary = scaffold::canonical(exe)?;
    let npm_owned = is_npm(&binary);
    let curl = composition::find_program(env, "curl");
    let target = match &cmd.version {
        Some(raw) => Version::parse(raw).ok_or_else(|| {
            usage(
                "update_version",
                format!("invalid version {raw}; pass X.Y.Z"),
            )
        })?,
        None => {
            let curl = curl
                .as_deref()
                .ok_or_else(|| refused("update_curl", "curl is not on PATH; install curl"))?;
            let url = cmd
                .host
                .latest_url(curl)
                .map_err(|why| failed("update_resolve", why))?;
            let tag = url.trim().rsplit_once("/tag/").map(|(_, tag)| tag);
            let latest = tag.and_then(Version::parse).ok_or_else(|| {
                failed(
                    "update_resolve",
                    format!("no published release found at {RELEASES}"),
                )
            })?;
            // The newest release never moves a newer build back; `--version` may.
            latest.max(current)
        }
    };
    let mut report = Report {
        binary: binary.clone(),
        owner: if npm_owned {
            Owner::Npm
        } else {
            Owner::Unchecked
        },
        current: current.to_string(),
        target: target.to_string(),
        action: Action::Current,
        command: None,
        init: None,
        changed: false,
        next: Vec::new(),
    };
    if target != current {
        if npm_owned {
            npm(env, cmd, curl.as_deref(), &binary, target, &mut report)?;
        } else {
            replace(
                env,
                cmd,
                curl.as_deref(),
                &binary,
                current,
                target,
                &mut report,
            )?;
        }
    }
    report.changed |= matches!(report.action, Action::Replaced | Action::NpmInstalled);
    if cmd.check || report.action == Action::Report {
        return Ok(report);
    }
    converge(formation_home, cmd, &binary, &mut report);
    Ok(report)
}

fn npm(
    env: &Env,
    cmd: &Command<'_>,
    curl: Option<&Path>,
    binary: &Path,
    target: Version,
    report: &mut Report,
) -> Result<(), Error> {
    let spec = format!("{NPM_PACKAGE}@{target}");
    let command = format!("npm install -g {spec}");
    report.command = Some(command.clone());
    let Some(npm) = composition::find_program(env, "npm") else {
        report.action = Action::Report;
        report.next.push(format!(
            "npm is not on PATH: run `{command}`, then `formation update`."
        ));
        return Ok(());
    };
    let (package_path, package) = match npm_package(cmd, &npm, binary) {
        Ok(package) => package,
        Err(why) => {
            report.action = Action::Report;
            report.next.push(format!(
                "npm cannot verify the package this binary runs from ({why}); nothing was installed. Run `{command}` with the npm that owns {}.",
                binary.display()
            ));
            return Ok(());
        }
    };
    if binary != package.join("binaries/formation") {
        report.action = Action::Report;
        report.next.push(format!(
            "npm package binary is not at the supported path; nothing was installed. Run `{command}` with the npm that owns {}.",
            binary.display()
        ));
        return Ok(());
    }
    let curl = curl.ok_or_else(|| {
        refused(
            "update_curl",
            "curl is required to verify the target release",
        )
    })?;
    let asset = platform_asset(cmd)?;
    expected_digest(env, cmd.host, curl, target, asset)?
        .ok_or_else(|| missing_asset(target, asset))?;
    if cmd.check {
        report.action = Action::WouldNpmInstall;
        return Ok(());
    }
    cmd.host
        .npm_install(&npm, &spec)
        .map_err(|why| failed("update_npm", format!("`{command}` failed: {why}")))?;
    match npm_installed(&package_path, &package) {
        Ok(found) if found == target.to_string() => {
            report.changed = true;
            let wrapper = package.join("bin/formation.js");
            let verified = cmd.host.npm_version(&wrapper).and_then(|output| {
                let version = output
                    .trim()
                    .strip_prefix("formation ")
                    .unwrap_or(output.trim());
                if version == target.to_string() {
                    Ok(())
                } else {
                    Err(format!(
                        "binary reports version {version}, expected {target}"
                    ))
                }
            });
            match verified {
                Ok(()) => report.action = Action::NpmInstalled,
                Err(why) => {
                    return Err(failed(
                        "update_npm_verify",
                        format!(
                            "npm installed package {spec}, but binary verification failed ({why}); skill and hook convergence is pending. Repair the package with `{command}`, verify `formation --version`, then rerun `formation update --version {target}`."
                        ),
                    ));
                }
            }
        }
        Ok(found) => {
            report.action = Action::Report;
            report.next.push(format!(
                "npm finished, but the package this binary runs from is still at {found}. Run `{command}` with the npm that owns {}.",
                binary.display()
            ));
        }
        Err(why) => {
            report.action = Action::Report;
            report.next.push(format!(
                "npm finished, but the upgrade could not be confirmed ({why}). Run `{command}` with the npm that owns {}.",
                binary.display()
            ));
        }
    }
    Ok(())
}

/// Resolve the selected global package and prove it contains the running binary.
fn npm_package(cmd: &Command<'_>, npm: &Path, binary: &Path) -> Result<(PathBuf, PathBuf), String> {
    let root = cmd.host.npm_root(npm)?;
    let package_path = root.join(NPM_PACKAGE);
    let package = scaffold::canonical(&package_path)
        .map_err(|_| format!("{NPM_PACKAGE} is not under {}", root.display()))?;
    if !binary.starts_with(&package) {
        return Err(format!(
            "this binary is not under `npm root -g` ({})",
            root.display()
        ));
    }
    Ok((package_path, package))
}

/// Read the version from the same package that was qualified before installation.
fn npm_installed(package_path: &Path, package: &Path) -> Result<String, String> {
    let installed = scaffold::canonical(package_path).map_err(|error| error.to_string())?;
    if installed != package {
        return Err(String::from(
            "the global package path changed during installation",
        ));
    }
    let manifest = scaffold::read(&package.join("package.json"), 1 << 20)
        .map_err(|error| error.to_string())?;
    let manifest: serde_json::Value =
        serde_json::from_slice(&manifest).map_err(|error| error.to_string())?;
    manifest
        .get("version")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| String::from("its package.json has no version"))
}

/// The fallback for an executable `update` cannot replace. Verify the signed manifest
/// with the embedded key, then install the matching asset. Nothing downloaded is executed.
fn installer_command(dir: &Path, target: Version, asset: &str) -> String {
    let quote = |text: &str| format!("'{}'", text.replace('\'', "'\\''"));
    let dir = dir.to_string_lossy();
    let base = format!("{RELEASES}/download/v{target}");
    let fetch = concat!(
        "curl --disable --fail --silent --show-error --location",
        " --proto '=https' --proto-redir '=https'"
    );
    format!(
        concat!(
            "(LC_ALL=C; export LC_ALL; d=$(mktemp -d) && s= ",
            "&& trap 'if [ -n \"$s\" ]; then rm -f \"$s\"; fi; rm -rf \"$d\"' EXIT ",
            "&& trap 'exit 1' HUP INT TERM ",
            "&& printf '%b' {key} > \"$d/key\" ",
            "&& {fetch} --output \"$d/checksums\" {manifest} ",
            "&& {fetch} --output \"$d/signature\" {signature} ",
            "&& openssl dgst -sha256 -verify \"$d/key\" -signature \"$d/signature\" \"$d/checksums\" ",
            "&& expected=$(awk -v asset={asset} '",
            "substr($0, 65) == \"  \" asset {{ digest = substr($0, 1, 64); matches++ }} ",
            "END {{ if (matches != 1 || digest !~ /^[0-9a-f]+$/) exit 1; print digest }}' \"$d/checksums\") ",
            "&& {fetch} --output \"$d/formation\" {bin} ",
            "&& {{ if command -v sha256sum >/dev/null 2>&1 ",
            "&& actual=$(sha256sum < \"$d/formation\"); then :; ",
            "elif command -v shasum >/dev/null 2>&1 ",
            "&& actual=$(shasum -a 256 < \"$d/formation\"); then :; ",
            "else exit 1; fi; }} ",
            "&& actual=${{actual%% *}} && [ \"$actual\" = \"$expected\" ] ",
            "&& s=$(mktemp {stage}) && install -m 0755 \"$d/formation\" \"$s\" ",
            "&& mv -f \"$s\" {dest} && s=)",
        ),
        fetch = fetch,
        key = quote(&PUBLIC_KEY.replace('\n', "\\n")),
        manifest = quote(&format!("{base}/{MANIFEST}")),
        signature = quote(&format!("{base}/{MANIFEST}.sig")),
        asset = quote(asset),
        bin = quote(&format!("{base}/{asset}")),
        stage = quote(&format!("{dir}/.formation.XXXXXX")),
        dest = quote(&format!("{dir}/formation")),
    )
}

/// Replace a release binary with the target release after checking both signed digests.
fn replace(
    env: &Env,
    cmd: &Command<'_>,
    curl: Option<&Path>,
    binary: &Path,
    current: Version,
    target: Version,
    report: &mut Report,
) -> Result<(), Error> {
    let asset = platform_asset(cmd)?;
    let dir = binary
        .parent()
        .ok_or_else(|| refused("update_binary", "the executable has no directory"))?;
    let installer = installer_command(dir, target, asset);
    let Some(curl) = curl else {
        report.action = Action::Report;
        report.command = Some(installer);
        report.next.push(String::from(
            "curl is not on PATH: install it and rerun `formation update`.",
        ));
        return Ok(());
    };
    // Ownership needs this version's signed digest. Fetch errors abort the check.
    let installed = expected_digest(env, cmd.host, curl, current, asset)?;
    let (bytes, destination) = scaffold::read_for_replace(binary, BINARY_CAP)?;
    let running = digest(&bytes);
    drop(bytes);
    if installed.as_deref() != Some(running.as_str()) {
        let why = if installed.is_some() {
            format!(
                "it is not the published v{current} release (a local build, or changed since it was installed)"
            )
        } else {
            format!("v{current} has no signed platform checksum")
        };
        report.owner = Owner::Unrecognized;
        report.action = Action::Report;
        report.command = Some(installer.clone());
        report.next.push(format!(
            "This binary is not replaced: {why}. Install v{target} with `{installer}`, or rebuild from a checkout with `make install`."
        ));
        return Ok(());
    }
    report.owner = Owner::Release;
    let expected = expected_digest(env, cmd.host, curl, target, asset)?;
    if cmd.check {
        if expected.is_some() {
            report.action = Action::WouldReplace;
        } else {
            report.action = Action::TargetUnverified;
            report.next.push(format!(
                "v{target} has no signed platform checksum; target availability is unverified and the installation is unchanged."
            ));
        }
        return Ok(());
    }
    let expected = expected.ok_or_else(|| missing_asset(target, asset))?;
    let staging = Staging::create(dir)?;
    let result = (|| {
        let url = format!("{RELEASES}/download/v{target}/{asset}");
        cmd.host
            .download(curl, &url, &staging.0)
            .map_err(|why| failed("update_download", why))?;
        if digest(&scaffold::read(&staging.0, BINARY_CAP)?) != expected {
            return Err(failed(
                "update_checksum",
                format!("SHA-256 mismatch for {asset} v{target}; nothing was replaced"),
            ));
        }
        scaffold::chmod(&staging.0, 0o755)?;
        if !scaffold::durable_replace(&staging.0, &destination)? {
            return Err(refused(
                "update_conflict",
                format!(
                    "{} changed during update and was left as found. Rerun `formation update`.",
                    binary.display()
                ),
            ));
        }
        report.action = Action::Replaced;
        Ok(())
    })();
    if result.is_err() {
        let _ = scaffold::remove(&staging.0);
    }
    result
}

/// Run the new binary's `init` for the providers an earlier `init` installed.
fn converge(formation_home: &Path, cmd: &Command<'_>, binary: &Path, report: &mut Report) {
    let receipt = formation_home.join("init.json");
    let providers = match super::init::installed_providers(&receipt) {
        Ok(providers) => providers,
        Err(error) => {
            report.next.push(format!(
                "Skill and hook convergence is pending: cannot read the init receipt {} ({error}). Repair access or restore a valid receipt, then rerun `formation update`.",
                receipt.display()
            ));
            return;
        }
    };
    if providers.is_empty() {
        report.next.push(String::from(
            "No `formation init` install is recorded; run `formation init` to install the skill and hooks.",
        ));
        return;
    }
    // The executable is already installed: a converge failure is reported, not fatal.
    let init = match cmd.host.init(binary, &providers) {
        Ok(init) => init,
        Err(why) => {
            report.next.push(format!(
                "formation init did not run with the new binary ({why}); run `formation init`."
            ));
            return;
        }
    };
    if init.get("changed").and_then(serde_json::Value::as_bool) == Some(true) {
        report.changed = true;
        if let Some(steps) = init.get("next").and_then(serde_json::Value::as_array) {
            report.next.extend(
                steps
                    .iter()
                    .filter_map(serde_json::Value::as_str)
                    .map(str::to_owned),
            );
        }
    }
    report.init = Some(init);
}

fn platform_asset<'a>(cmd: &Command<'a>) -> Result<&'a str, Error> {
    cmd.asset.ok_or_else(|| {
        refused(
            "update_platform",
            "no Formation release is built for this platform; build it with `make install`",
        )
    })
}

fn missing_asset(version: Version, asset: &str) -> Error {
    failed(
        "update_resolve",
        format!("v{version} has no signed checksum for {asset}"),
    )
}

/// Read the platform SHA-256 only after verifying the exact manifest bytes.
fn expected_digest(
    env: &Env,
    host: &dyn Host,
    curl: &Path,
    version: Version,
    asset: &str,
) -> Result<Option<String>, Error> {
    let url = format!("{RELEASES}/download/v{version}/{MANIFEST}");
    let Some(manifest) = host
        .fetch(curl, &url)
        .map_err(|why| failed("update_download", why))?
    else {
        return Ok(None);
    };
    let openssl = composition::find_program(env, "openssl").ok_or_else(|| {
        refused(
            "update_signature",
            "openssl is required to verify release checksums",
        )
    })?;
    let signature = host
        .fetch(curl, &format!("{url}.sig"))
        .map_err(|why| failed("update_download", why))?
        .ok_or_else(|| {
            refused(
                "update_signature",
                format!("v{version} has no release checksum signature"),
            )
        })?;
    host.verify(&openssl, PUBLIC_KEY, &manifest, &signature)
        .map_err(|why| {
            refused(
                "update_signature",
                format!("cannot verify release checksum signature for v{version} ({why})"),
            )
        })?;

    let invalid = || {
        failed(
            "update_checksum",
            format!("invalid signed SHA-256 for {asset} v{version}"),
        )
    };
    let manifest = std::str::from_utf8(&manifest).map_err(|_| invalid())?;
    let mut entries = manifest.lines().filter_map(|line| {
        let (digest, name) = line.split_once("  ")?;
        (name == asset).then_some(digest)
    });
    let Some(digest) = entries.next() else {
        return Ok(None);
    };
    if digest.len() != 64
        || !digest
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        || entries.next().is_some()
    {
        return Err(invalid());
    }
    Ok(Some(digest.to_owned()))
}

/// Lowercase hex SHA-256.
fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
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

fn usage(code: &'static str, message: impl Into<String>) -> Error {
    Error::new(Kind::Usage, code, std::io::Error::other(message.into()))
}

fn failed(code: &'static str, message: impl Into<String>) -> Error {
    Error::new(Kind::Io, code, std::io::Error::other(message.into()))
}
