//! The `update` app: `formation update`, which installs a published release of the executable
//! and then converges the installed skill and hooks through `formation init`.
//!
//! The app decides; the CLI's host port runs each child (`curl`, `openssl`, the new binary) with
//! a fixed argument vector under the supervised-process adapter. Ownership is established before
//! anything is overwritten (STD-03 R29): an executable is replaced only when its SHA-256 matches
//! its own version's signed checksum, which shows it is an unchanged release binary that can be
//! downloaded again. A local build is reported, never replaced. The new release must match its
//! own signed SHA-256 before it is renamed over the old one, and nothing it downloads runs before
//! that. The binary inside the `@orbit-tools/formation` npm package is updated the same way, in
//! place: `update` never runs npm, so no code from the package registry runs (STD-05 R23).
//! Rerunning finishes a partial run: the binary step is skipped once the version matches, and
//! init is idempotent.

mod version;

use cw_base::{Error, Kind};
use formation_store::scaffold;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

use crate::Env;
use crate::composition;
use crate::runtime::hidden;
use crate::runtime::{self, App, AuditAction, Ctx, RoomAccess};
use version::Version;

pub use super::init::HookProvider;

/// The repository that publishes Formation releases.
pub const RELEASES: &str = "https://github.com/constellation-works/formation/releases";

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
    /// The `@orbit-tools/formation` npm package; its binary is an unchanged release binary when
    /// the update verified it.
    Npm,
    /// An unchanged release binary: its SHA-256 matches its version's signed one.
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
    /// Replaced by the verified release asset.
    Replaced,
    /// Left to the operator: `command` says what to run, `next` why.
    Report,
}

/// What `formation update` did.
#[derive(Debug, serde::Serialize)]
pub struct Report {
    /// The running executable, rendered lossily as JSON so a non-UTF-8 path cannot fail
    /// serialization; the recovery `command` carries the exact directory bytes.
    #[serde(serialize_with = "serialize_binary")]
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
        let formation = composition::formation_home(ctx.env)?;
        update(ctx.env, &formation, &cmd)
    }
}

/// Install a release and converge the skill and hooks.
pub fn exec<R>(env: &Env, cmd: Command<'_>, finish: impl FnOnce(Result<Report, Error>) -> R) -> R {
    runtime::exec::<Update<'_>, R>(env, cmd, finish)
}

/// The executable as a JSON string: a valid UTF-8 path is unchanged and invalid
/// sequences become U+FFFD, matching the human report.
fn serialize_binary<S>(binary: &Path, serializer: S) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    serializer.serialize_str(&binary.to_string_lossy())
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
    report.changed |= report.action == Action::Replaced;
    if cmd.check || report.action == Action::Report {
        return Ok(report);
    }
    converge(formation_home, cmd, &binary, &mut report);
    Ok(report)
}

/// The fallback for an executable `update` cannot replace. Verify the signed manifest
/// with the embedded key, then install the matching asset. Nothing downloaded is executed.
fn installer_command(dir: &Path, target: Version, asset: &str) -> String {
    let quote = |text: &str| format!("'{}'", text.replace('\'', "'\\''"));
    let base = format!("{RELEASES}/download/v{target}");
    let fetch = concat!(
        "curl --disable --fail --silent --show-error --location",
        " --proto '=https' --proto-redir '=https'"
    );
    let (set_dir, stage, dest) = match dir.to_str() {
        Some(text) if !text.chars().any(hidden) => (
            String::new(),
            quote(&format!("{text}/.formation.XXXXXX")),
            quote(&format!("{text}/formation")),
        ),
        _ => (
            format!(
                concat!(
                    // Keep the trailing newline(s) of a physical cwd when resolving a relative $d.
                    "case \"$d\" in /*) ;; *) p=$(pwd -P && printf X) ",
                    "&& p=${{p%X}} && p=${{p%?}} && d=\"${{p%/}}/$d\";; esac ",
                    "&& t=$(printf '%b' '{}X') && t=${{t%X}} && cd -- \"$t\" && "
                ),
                encode_printf_bytes(path_bytes(dir))
            ),
            String::from(".formation.XXXXXX"),
            String::from("./formation"),
        ),
    };
    format!(
        concat!(
            "(LC_ALL=C; export LC_ALL; d=$(mktemp -d) && s= ",
            "&& trap 'if [ -n \"$s\" ]; then rm -f \"$s\"; fi; rm -rf \"$d\"' EXIT ",
            "&& trap 'exit 1' HUP INT TERM ",
            "&& printf '%b' {key} > \"$d/key\" ",
            "&& {fetch} --output \"$d/checksums\" {manifest} ",
            "&& {fetch} --output \"$d/signature\" {signature} ",
            "&& openssl dgst -sha256 -verify \"$d/key\" -signature \"$d/signature\" \"$d/checksums\" ",
            "&& expected=$(awk -v asset={asset} -v tag=v{tag} '",
            "NR == 1 {{ valid = ($0 == \"# release \" tag); next }} ",
            "/^# release / {{ valid = 0 }} ",
            "substr($0, 65) == \"  \" asset {{ digest = substr($0, 1, 64); matches++ }} ",
            "END {{ if (!valid || matches != 1 || digest !~ /^[0-9a-f]+$/) exit 1; print digest }}' \"$d/checksums\") ",
            "&& {fetch} --output \"$d/formation\" {bin} ",
            "&& {{ if command -v sha256sum >/dev/null 2>&1 ",
            "&& actual=$(sha256sum < \"$d/formation\"); then :; ",
            "elif command -v shasum >/dev/null 2>&1 ",
            "&& actual=$(shasum -a 256 < \"$d/formation\"); then :; ",
            "else exit 1; fi; }} ",
            "&& actual=${{actual%% *}} && [ \"$actual\" = \"$expected\" ] ",
            "&& {set_dir}s=$(mktemp {stage}) && install -m 0755 \"$d/formation\" \"$s\" ",
            "&& mv -f \"$s\" {dest} && s=)",
        ),
        fetch = fetch,
        key = quote(&PUBLIC_KEY.replace('\n', "\\n")),
        manifest = quote(&format!("{base}/{MANIFEST}")),
        signature = quote(&format!("{base}/{MANIFEST}.sig")),
        tag = target,
        asset = quote(asset),
        bin = quote(&format!("{base}/{asset}")),
        set_dir = set_dir,
        stage = stage,
        dest = dest,
    )
}

#[cfg(unix)]
fn path_bytes(path: &Path) -> std::borrow::Cow<'_, [u8]> {
    use std::os::unix::ffi::OsStrExt;
    std::borrow::Cow::Borrowed(path.as_os_str().as_bytes())
}

#[cfg(not(unix))]
fn path_bytes(path: &Path) -> std::borrow::Cow<'_, [u8]> {
    match path.to_string_lossy() {
        std::borrow::Cow::Borrowed(text) => std::borrow::Cow::Borrowed(text.as_bytes()),
        std::borrow::Cow::Owned(text) => std::borrow::Cow::Owned(text.into_bytes()),
    }
}

/// Encode raw path bytes for POSIX `printf '%b' '...'` using only printable ASCII.
/// Bytes outside `0x20..=0x7e` become `\0ooo` (always three octal digits after `\0` so a
/// following digit is never absorbed).
fn encode_printf_bytes(bytes: std::borrow::Cow<'_, [u8]>) -> String {
    use std::fmt::Write as _;
    let mut encoded = String::with_capacity(bytes.len() + 8);
    for &byte in bytes.as_ref() {
        match byte {
            b'\'' => encoded.push_str("'\\''"),
            b'\\' => encoded.push_str("\\\\"),
            0x20..=0x7e => encoded.push(char::from(byte)),
            other => {
                let _ = write!(encoded, "\\0{other:03o}");
            }
        }
    }
    encoded
}

/// Replace a release binary with the target release after checking both signed digests;
/// report anything that is not a release binary. The binary of an npm install is replaced in
/// place at `binaries/formation`, and the package's other files are left as they are.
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
    report.owner = if is_npm(binary) {
        Owner::Npm
    } else {
        Owner::Release
    };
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
    let mut rows = manifest.split('\n');
    if rows.next() != Some(format!("# release v{version}").as_str())
        || rows.clone().any(|row| row.starts_with("# release "))
    {
        return Err(failed(
            "update_checksum",
            format!(
                "invalid signed release identity for v{version}. Use a trusted current installer with a version-bound release."
            ),
        ));
    }
    let mut entries = rows.filter_map(|line| {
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
