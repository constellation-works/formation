//! `formation update` exercised through the built CLI against a fake `curl` that serves release
//! files from the temp home, so no test reaches the network.
#![expect(clippy::unwrap_used, reason = "fixture failures should panic")]
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a test sets up fixture files and runs the built binary; production code may not"
)]

mod support;

use cw_testkit::{Goldens, TempRoot};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::Write;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use support::{CHILD_DEADLINE, SpawnedChild};

const ASSET: &str = if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
    "formation-aarch64-apple-darwin"
} else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
    "formation-x86_64-apple-darwin"
} else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
    "formation-aarch64-unknown-linux-gnu"
} else {
    "formation-x86_64-unknown-linux-gnu"
};

/// Serves `<url after /download/>` from `$HOME/releases/`. With `--output` it fails like
/// `curl --fail` on a missing file; otherwise it prints the body and the `--write-out` status.
/// `$HOME/offline` makes every request fail like a dropped connection.
/// An asset's optional `.before-download` script runs before the copy, with the install directory.
const FAKE_CURL: &str = r#"#!/bin/sh
[ -e "$HOME/offline" ] && { echo "Could not resolve host: github.com" >&2; exit 6; }
out=
while [ "$#" -gt 1 ]; do
    [ "$1" = "--output" ] && out=$2
    shift
done
file="$HOME/releases/${1#*/download/}"
if [ -n "$out" ]; then
    [ -f "$file" ] || { echo "The requested URL returned error: 404" >&2; exit 22; }
    if [ -x "$file.before-download" ]; then
        "$file.before-download" "${out%/*}" || exit 1
    fi
    cp "$file" "$out"
elif [ -f "$file" ]; then
    cat "$file"; printf '\n200'
else
    printf 'Not Found\n404'
fi
"#;

const MANIFEST: &str = "formation-checksums.txt";

const PUBLIC_KEY: &[u8] = include_bytes!("../../../release-signing.pub");

// Require the shipped trust anchor, then verify with the fixture key so tests
// never need the release private key. No override exists in the product.
const FAKE_OPENSSL: &str = r#"#!/bin/sh
set -eu
[ "$1 $2 $3" = "dgst -sha256 -verify" ]
cmp "$4" "$HOME/production.pub"
shift 4
exec /usr/bin/openssl dgst -sha256 -verify "$HOME/fixture.pub" "$@"
"#;

/// The new release: a stand-in that answers the converging `init` without being Formation.
const NEW_RELEASE: &str = "#!/bin/sh\nprintf '{\"changed\":false,\"next\":[]}\\n'\n";

/// A target release that records when it runs and answers the converging `init`.
const RECORDING_RELEASE: &str =
    "#!/bin/sh\necho target >> \"$HOME/ran\"\nprintf '{\"changed\":false,\"next\":[]}\\n'\n";

/// A fixture executable that does nothing.
const MARKER_SCRIPT: &[u8] = b"#!/bin/sh\nexit 0\n";

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn executable(path: &Path, text: &[u8]) {
    support::write_executable(path, text);
}

fn openssl(args: &[&std::ffi::OsStr]) -> Vec<u8> {
    let mut cmd = std::process::Command::new("/usr/bin/openssl");
    cmd.env_clear().args(args);
    let output = SpawnedChild::spawn(&mut cmd).wait_within(CHILD_DEADLINE);
    assert!(output.status.success(), "{output:?}");
    output.stdout
}

fn fixture_key() -> &'static Vec<u8> {
    static KEY: OnceLock<Vec<u8>> = OnceLock::new();
    KEY.get_or_init(|| {
        openssl(&[
            "genpkey".as_ref(),
            "-algorithm".as_ref(),
            "RSA".as_ref(),
            "-pkeyopt".as_ref(),
            "rsa_keygen_bits:2048".as_ref(),
        ])
    })
}

fn release_fixture(root: &TempRoot) {
    executable(&root.bin().join("curl"), FAKE_CURL.as_bytes());
    executable(&root.bin().join("openssl"), FAKE_OPENSSL.as_bytes());
    std::fs::write(root.home().join("production.pub"), PUBLIC_KEY).unwrap();
    let mut key = tempfile::NamedTempFile::new().unwrap();
    key.write_all(fixture_key()).unwrap();
    let public = openssl(&[
        "pkey".as_ref(),
        "-in".as_ref(),
        key.path().as_os_str(),
        "-pubout".as_ref(),
    ]);
    std::fs::write(root.home().join("fixture.pub"), public).unwrap();
}

fn npm_release_fixture(root: &TempRoot) {
    release_fixture(root);
    let bytes = NEW_RELEASE.as_bytes();
    release(&root.home(), "9.9.9", bytes, &sha256(bytes));
}

fn release(home: &Path, version: &str, asset: &[u8], digest: &str) {
    let dir = home.join("releases").join(format!("v{version}"));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(ASSET), asset).unwrap();
    let manifest = dir.join(MANIFEST);
    std::fs::write(
        &manifest,
        format!("# release v{version}\n{digest}  {ASSET}\n"),
    )
    .unwrap();
    sign(&dir);
}

/// Sign the manifest in a release directory with the fixture key.
fn sign(dir: &Path) {
    let manifest = dir.join(MANIFEST);
    let mut key = tempfile::NamedTempFile::new().unwrap();
    key.write_all(fixture_key()).unwrap();
    let signature = openssl(&[
        "dgst".as_ref(),
        "-sha256".as_ref(),
        "-sign".as_ref(),
        key.path().as_os_str(),
        manifest.as_os_str(),
    ]);
    std::fs::write(dir.join(format!("{MANIFEST}.sig")), signature).unwrap();
}

fn recovery_command(root: &TempRoot, binary: &Path, digest: &str) -> String {
    let installed = std::fs::read(binary).unwrap();
    release(
        &root.home(),
        env!("CARGO_PKG_VERSION"),
        &installed,
        &"0".repeat(64),
    );
    release(&root.home(), "9.9.9", NEW_RELEASE.as_bytes(), digest);
    let output = update(root, binary, &["--version", "9.9.9", "--json"]);
    assert!(output.status.success(), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["action"], "report");
    assert_eq!(std::fs::read(binary).unwrap(), installed);
    report["command"].as_str().unwrap().to_owned()
}

/// The recovery command needs core utilities but deliberately has no checksum utility on PATH.
fn recovery_path_without_checksum_tools(root: &TempRoot) -> PathBuf {
    for name in ["awk", "cat", "cmp", "cp", "install", "mktemp", "mv", "rm"] {
        let source = ["/usr/bin", "/bin"]
            .into_iter()
            .map(|dir| Path::new(dir).join(name))
            .find(|path| path.is_file())
            .unwrap_or_else(|| panic!("missing test utility {name}"));
        std::os::unix::fs::symlink(source, root.bin().join(name)).unwrap();
    }
    root.bin()
}

fn before_download(root: &TempRoot, version: &str, script: &str) {
    let path = root
        .home()
        .join("releases")
        .join(format!("v{version}"))
        .join(format!("{ASSET}.before-download"));
    executable(&path, script.as_bytes());
}

/// A temp root with the fake curl on `PATH` and a copy of the built binary published as the
/// current release.
fn installed() -> (TempRoot, PathBuf) {
    let root = TempRoot::new("FORMATION").unwrap();
    release_fixture(&root);
    let built = std::fs::read(env!("CARGO_BIN_EXE_formation")).unwrap();
    let binary = root.path().join("install").join("formation");
    executable(&binary, &built);
    release(
        &root.home(),
        env!("CARGO_PKG_VERSION"),
        &built,
        &sha256(&built),
    );
    (root, binary)
}

/// Run `cmd` to completion under the fixture owner's deadline, output cap and reaping.
fn bounded(cmd: &mut std::process::Command) -> std::process::Output {
    SpawnedChild::spawn(cmd).wait_within(CHILD_DEADLINE)
}

fn update(root: &TempRoot, binary: &Path, args: &[&str]) -> std::process::Output {
    bounded(root.command(binary).arg("update").args(args))
}

fn update_guidance() -> &'static str {
    include_str!("../../../docs/usage.md")
        .split_once("### Updating Formation\n")
        .unwrap()
        .1
        .split_once("\n## ")
        .unwrap()
        .0
}

/// `--check` with an exact version reports without changing anything.
#[test]
fn update_check_reports_without_changing_anything() {
    let (root, binary) = installed();
    let output = update(&root, &binary, &["--check", "--version", "0.0.1", "--json"]);
    assert!(output.status.success(), "{output:?}");
    let text = std::str::from_utf8(&output.stdout)
        .unwrap()
        .replace(binary.canonicalize().unwrap().to_str().unwrap(), "<binary>")
        .replace(env!("CARGO_PKG_VERSION"), "<version>");
    Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"))
        .check("output/update-check.json", &text)
        .unwrap();
    let entries: Vec<_> = std::fs::read_dir(binary.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(entries, ["formation"]);
    assert!(!root.home().join(".formation").exists());
    assert_eq!(
        std::fs::read(&binary).unwrap(),
        std::fs::read(env!("CARGO_BIN_EXE_formation")).unwrap()
    );
}

/// A transient response body must not contaminate the recovered target checksum.
#[test]
fn update_check_retries_target_checksum_without_reusing_the_error_body() {
    for valid in [true, false] {
        let (root, binary) = installed();
        let built = std::fs::read(&binary).unwrap();
        let checksum = sha256(NEW_RELEASE.as_bytes());
        release(
            &root.home(),
            "9.9.9",
            NEW_RELEASE.as_bytes(),
            if valid { &checksum } else { "invalid" },
        );
        let curl = FAKE_CURL.replace(
            "if [ -n \"$out\" ]; then",
            concat!(
                "if [ \"${file#*v9.9.9/}\" != \"$file\" ] && ",
                "[ -z \"$out\" ] && [ ! -e \"$HOME/retried\" ]; then\n",
                "    : > \"$HOME/retried\"; printf 'temporary failure\\n503'; exit 0\n",
                "fi\n",
                "[ -n \"$out\" ] && : > \"$HOME/downloaded\"\n",
                "if [ -n \"$out\" ]; then"
            ),
        );
        executable(&root.bin().join("curl"), curl.as_bytes());
        let output = update(&root, &binary, &["--check", "--version", "9.9.9", "--json"]);
        assert!(root.home().join("retried").exists());
        if valid {
            assert!(output.status.success(), "{output:?}");
            let report: Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(report["action"], "would_replace");
            assert_eq!(report["changed"], false);
        } else {
            assert!(!output.status.success(), "{output:?}");
            let error: Value = serde_json::from_slice(&output.stderr).unwrap();
            assert_eq!(error["code"], "update_checksum");
        }
        assert!(!root.home().join("downloaded").exists());
        assert_eq!(std::fs::read(&binary).unwrap(), built);
    }
}

/// Serves one transient response for the target checksum, then the real file.
fn transient_target_curl(response: &str) -> String {
    FAKE_CURL.replace(
        "if [ -n \"$out\" ]; then",
        &format!(
            concat!(
                "if [ \"${{file#*v9.9.9/}}\" != \"$file\" ] && ",
                "[ -z \"$out\" ] && [ ! -e \"$HOME/retried\" ]; then\n",
                "    : > \"$HOME/retried\"; printf '{response}'; exit 0\n",
                "fi\n",
                "[ -n \"$out\" ] && : > \"$HOME/downloaded\"\n",
                "if [ -n \"$out\" ]; then"
            ),
            response = response
        ),
    )
}

/// curl retries HTTP 522 and 524 like the other transient statuses.
#[test]
fn update_check_retries_cloudflare_transient_checksum_statuses() {
    for status in ["522", "524"] {
        let (root, binary) = installed();
        let built = std::fs::read(&binary).unwrap();
        release(
            &root.home(),
            "9.9.9",
            NEW_RELEASE.as_bytes(),
            &sha256(NEW_RELEASE.as_bytes()),
        );
        let curl = transient_target_curl(&format!("\\n{status} "));
        executable(&root.bin().join("curl"), curl.as_bytes());
        let output = update(&root, &binary, &["--check", "--version", "9.9.9", "--json"]);
        assert!(root.home().join("retried").exists(), "{status}");
        assert!(output.status.success(), "{status}: {output:?}");
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["action"], "would_replace", "{status}");
        assert_eq!(report["changed"], false, "{status}");
        assert!(!root.home().join("downloaded").exists(), "{status}");
        assert_eq!(std::fs::read(&binary).unwrap(), built, "{status}");
    }
}

/// A `Retry-After` on a transient checksum response replaces the 1 second backoff.
#[test]
fn update_check_honors_retry_after_within_the_deadline() {
    let (root, binary) = installed();
    release(
        &root.home(),
        "9.9.9",
        NEW_RELEASE.as_bytes(),
        &sha256(NEW_RELEASE.as_bytes()),
    );
    let curl = transient_target_curl("slow down\\n429 2");
    executable(&root.bin().join("curl"), curl.as_bytes());
    let start = std::time::Instant::now();
    let output = update(&root, &binary, &["--check", "--version", "9.9.9", "--json"]);
    let elapsed = start.elapsed();
    assert!(output.status.success(), "{output:?}");
    assert!(elapsed >= Duration::from_secs(2), "{elapsed:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["action"], "would_replace");

    // A delay past the overall deadline fails at once instead of waiting or retrying early.
    let (root, binary) = installed();
    release(
        &root.home(),
        "9.9.9",
        NEW_RELEASE.as_bytes(),
        &sha256(NEW_RELEASE.as_bytes()),
    );
    let curl = transient_target_curl("slow down\\n503 86400");
    executable(&root.bin().join("curl"), curl.as_bytes());
    let start = std::time::Instant::now();
    let output = update(&root, &binary, &["--check", "--version", "9.9.9", "--json"]);
    assert!(start.elapsed() < Duration::from_secs(60));
    assert!(!output.status.success(), "{output:?}");
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(error["code"], "update_download");
    assert!(error["error"].as_str().unwrap().contains("timed out"));
}

/// Missing and unreachable target checksums leave the installed release untouched.
#[test]
fn update_check_missing_or_unreachable_target_does_not_download() {
    for unreachable in [false, true] {
        let (root, binary) = installed();
        let built = std::fs::read(&binary).unwrap();
        let target_failure = if unreachable {
            "echo 'connection failed' >&2; exit 6"
        } else {
            "printf 'Not Found\\n404'; exit 0"
        };
        let curl = FAKE_CURL.replace(
            "if [ -n \"$out\" ]; then",
            &format!(
                "[ -n \"$out\" ] && : > \"$HOME/downloaded\"\n\
                 case \"$file\" in */v9.9.9/formation-checksums.txt) {target_failure};; esac\n\
                 if [ -n \"$out\" ]; then"
            ),
        );
        executable(&root.bin().join("curl"), curl.as_bytes());
        let output = update(&root, &binary, &["--check", "--version", "9.9.9", "--json"]);
        if unreachable {
            assert!(!output.status.success(), "{output:?}");
            let error: Value = serde_json::from_slice(&output.stderr).unwrap();
            assert_eq!(error["code"], "update_download");
        } else {
            assert!(output.status.success(), "{output:?}");
            let report: Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(report["action"], "target_unverified");
            assert_eq!(report["changed"], false);
        }
        assert!(!root.home().join("downloaded").exists());
        assert_eq!(std::fs::read(&binary).unwrap(), built);
    }
}

/// A malformed `--version` is a usage error: exit 2 in both modes, without
/// consulting the release host or changing any state.
#[test]
fn update_rejects_malformed_version_as_usage() {
    for raw in ["bogus", "1.2", "1.2.3.4", "1.02.3", "1.2.3-pre", "v", ""] {
        // JSON mode, offline so any host consult would fail differently.
        let (root, binary) = installed();
        let built = std::fs::read(env!("CARGO_BIN_EXE_formation")).unwrap();
        std::fs::write(root.home().join("offline"), b"").unwrap();
        let output = update(&root, &binary, &["--version", raw, "--json"]);
        assert_eq!(output.status.code(), Some(2), "{raw:?}: {output:?}");
        assert!(output.stdout.is_empty(), "{raw:?}: {output:?}");
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["code"], "update_version", "{raw:?}: {error}");
        let message = error["error"].as_str().unwrap();
        assert!(message.contains("invalid version"), "{raw:?}: {message:?}");
        assert!(message.contains("pass X.Y.Z"), "{raw:?}: {message:?}");
        if !raw.is_empty() {
            assert!(message.contains(raw), "{raw:?}: {message:?}");
        }
        // Nothing was read from the release host and nothing changed.
        let entries: Vec<_> = std::fs::read_dir(binary.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(entries, ["formation"], "{raw:?}");
        assert!(!root.home().join(".formation").exists(), "{raw:?}");
        assert_eq!(std::fs::read(&binary).unwrap(), built, "{raw:?}");

        // Human mode reports the same usage diagnostic on one stderr line.
        let (root, binary) = installed();
        let built = std::fs::read(env!("CARGO_BIN_EXE_formation")).unwrap();
        std::fs::write(root.home().join("offline"), b"").unwrap();
        let output = bounded(
            root.command(&binary)
                .env("FORMATION_FORMAT", "human")
                .arg("update")
                .arg("--version")
                .arg(raw),
        );
        assert_eq!(output.status.code(), Some(2), "{raw:?}: {output:?}");
        assert!(output.stdout.is_empty(), "{raw:?}: {output:?}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.starts_with("error: "), "{raw:?}: {stderr:?}");
        assert!(stderr.contains("invalid version"), "{raw:?}: {stderr:?}");
        assert!(stderr.contains("pass X.Y.Z"), "{raw:?}: {stderr:?}");
        assert_eq!(stderr.lines().count(), 1, "{raw:?}: {stderr:?}");
        let entries: Vec<_> = std::fs::read_dir(binary.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(entries, ["formation"], "{raw:?}");
        assert!(!root.home().join(".formation").exists(), "{raw:?}");
        assert_eq!(std::fs::read(&binary).unwrap(), built, "{raw:?}");
    }
}

/// `vX.Y.Z` stays accepted alongside `X.Y.Z`; genuine failures keep exit 1.
#[test]
fn update_accepts_v_prefixed_version_and_keeps_failure_exit_1() {
    let (root, binary) = installed();
    let output = update(
        &root,
        &binary,
        &["--check", "--version", "v0.0.1", "--json"],
    );
    assert!(output.status.success(), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["target"], "0.0.1", "{report}");

    let (root, binary) = installed();
    std::fs::write(root.home().join("offline"), b"").unwrap();
    let output = update(&root, &binary, &["--version", "9.9.9", "--json"]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(error["code"], "update_download", "{error}");
}

/// The human report does not promise to replace an unverified target.
#[test]
fn update_check_marks_missing_target_unverified_for_humans() {
    let (root, binary) = installed();
    let output = update(&root, &binary, &["--check", "--version", "0.0.1"]);
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("target availability unverified"), "{text}");
    assert!(text.contains("has no signed platform checksum"), "{text}");
    assert!(
        !text.contains("would download, verify and replace"),
        "{text}"
    );
}

/// A target manifest without a signature, or one the signature does not match, is refused before
/// anything downloads, for a release install and for the binary inside an npm install; the install
/// is unchanged and no npm or package code runs.
#[test]
fn update_refuses_an_unverified_release_signature() {
    for (npm, missing) in [(false, false), (false, true), (true, false), (true, true)] {
        let (root, binary) = if npm {
            let root = TempRoot::new("FORMATION").unwrap();
            let (_, binary) = npm_installed(&root);
            (root, binary)
        } else {
            installed()
        };
        npm_release_fixture(&root);
        let original = std::fs::read(&binary).unwrap();
        let install = if npm {
            binary.parent().unwrap().parent().unwrap().to_owned()
        } else {
            binary.parent().unwrap().to_owned()
        };
        let before = tree(&install);
        let dir = root.home().join("releases/v9.9.9");
        if missing {
            std::fs::remove_file(dir.join(format!("{MANIFEST}.sig"))).unwrap();
        } else {
            let manifest = dir.join(MANIFEST);
            let mut bytes = std::fs::read(&manifest).unwrap();
            bytes.push(b'\n');
            std::fs::write(manifest, bytes).unwrap();
        }
        before_download(&root, "9.9.9", "#!/bin/sh\ntouch \"$HOME/downloaded\"\n");
        for check in [false, true] {
            let mut args = vec!["--version", "9.9.9", "--json"];
            if check {
                args.push("--check");
            }
            let output = update(&root, &binary, &args);
            assert!(!output.status.success(), "{output:?}");
            let error: Value = serde_json::from_slice(&output.stderr).unwrap();
            assert_eq!(error["code"], "update_signature");
            assert!(output.stdout.is_empty());
            assert!(!root.home().join("downloaded").exists());
            assert_eq!(ran(&root), "");
            assert_eq!(tree(&install), before);
            assert_eq!(std::fs::read(&binary).unwrap(), original);
        }
    }
}

/// Signed metadata must name the selected release.
#[test]
fn update_requires_the_selected_release() {
    let (root, binary) = installed();
    npm_release_fixture(&root);
    let original = std::fs::read(&binary).unwrap();
    let dir = root.home().join("releases/v9.9.9");
    let manifest = dir.join(MANIFEST);
    let valid = std::fs::read_to_string(&manifest).unwrap();
    let (_, rows) = valid.split_once('\n').unwrap();
    for header in ["", "# release v1.2.3\n"] {
        std::fs::write(&manifest, format!("{header}{rows}")).unwrap();
        sign(&dir);
        let output = update(&root, &binary, &["--version", "9.9.9", "--json"]);
        assert!(!output.status.success());
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["code"], "update_checksum");
        assert_eq!(std::fs::read(&binary).unwrap(), original);
    }
}

/// A verified release binary is replaced by the verified target, which then converges init.
#[test]
fn update_replaces_a_release_binary_and_converges_init() {
    let (root, binary) = installed();
    let claude = root.home().join(".claude");
    std::fs::create_dir(&claude).unwrap();
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    let init = bounded(root.command(&binary).args(["init", "--json"]));
    assert!(init.status.success(), "{init:?}");
    release(
        &root.home(),
        "9.9.9",
        NEW_RELEASE.as_bytes(),
        &sha256(NEW_RELEASE.as_bytes()),
    );
    let output = update(&root, &binary, &["--version", "9.9.9", "--json"]);
    assert!(output.status.success(), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["action"], "replaced");
    assert_eq!(report["owner"], "release");
    assert_eq!(report["init"]["changed"], false);
    assert_eq!(std::fs::read(&binary).unwrap(), NEW_RELEASE.as_bytes());
}

/// A plugin installed after init is reported separately from other provider changes.
#[test]
fn update_reports_skipped_and_refreshed_providers() {
    for mixed in [false, true] {
        for json in [false, true] {
            let (root, binary) = installed();
            let init = bounded(root.command(&binary).args([
                "init",
                "--provider",
                "claude",
                "--provider",
                "codex",
                "--json",
            ]));
            assert!(init.status.success(), "{init:?}");
            let plugins = root.home().join(".claude/plugins/installed_plugins.json");
            std::fs::create_dir_all(plugins.parent().unwrap()).unwrap();
            std::fs::write(
                &plugins,
                r#"{"version":2,"plugins":{"formation@local":[{"scope":"user"}]}}"#,
            )
            .unwrap();
            std::fs::set_permissions(&plugins, std::fs::Permissions::from_mode(0o644)).unwrap();
            if mixed {
                std::fs::remove_file(root.home().join(".agents/skills/formation/SKILL.md"))
                    .unwrap();
            }
            let args = if json {
                vec!["--version", env!("CARGO_PKG_VERSION"), "--json"]
            } else {
                vec!["--version", env!("CARGO_PKG_VERSION")]
            };
            let output = update(&root, &binary, &args);
            assert!(output.status.success(), "{output:?}");
            if json {
                let report: Value = serde_json::from_slice(&output.stdout).unwrap();
                assert_eq!(report["init"]["changed"], mixed, "{report}");
                let providers = report["init"]["providers"].as_array().unwrap();
                let claude = providers
                    .iter()
                    .find(|provider| provider["provider"] == "claude")
                    .unwrap();
                assert_eq!(claude["status"], "skipped");
                assert!(
                    claude["reason"]
                        .as_str()
                        .unwrap()
                        .contains("formation@local")
                );
            } else {
                let text = String::from_utf8(output.stdout).unwrap();
                assert!(
                    text.contains(
                        "claude: skipped, the formation@local plugin entry makes this provider plugin-managed"
                    ),
                    "{text}"
                );
                assert!(
                    text.contains(if mixed {
                        "codex: refreshed"
                    } else {
                        "codex: already current"
                    }),
                    "{text}"
                );
                assert!(
                    !text.contains("init: skill and hooks already current"),
                    "{text}"
                );
            }
        }
    }
}

/// A broken receipt leaves the installed binary and its pending convergence visible together.
#[test]
fn update_reports_installed_binary_when_receipt_cannot_be_read() {
    let guidance = update_guidance();
    assert!(guidance.contains("An unreadable init receipt leaves convergence pending"));
    assert!(guidance.contains("even though the new binary is in place"));
    assert!(guidance.contains("restore a valid one, then rerun `formation update`"));
    for receipt in ["not json", r#"{"format":999,"version":"old"}"#] {
        let (root, binary) = installed();
        let formation_home = root.home().join(".formation");
        std::fs::create_dir_all(&formation_home).unwrap();
        let receipt_path = formation_home.join("init.json");
        std::fs::write(&receipt_path, receipt).unwrap();
        release(
            &root.home(),
            "9.9.9",
            NEW_RELEASE.as_bytes(),
            &sha256(NEW_RELEASE.as_bytes()),
        );

        let output = update(&root, &binary, &["--version", "9.9.9", "--json"]);
        assert!(output.status.success(), "{output:?}");
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["action"], "replaced", "{report}");
        assert_eq!(report["target"], "9.9.9", "{report}");
        assert_eq!(report["changed"], true, "{report}");
        let next = report["next"].to_string();
        assert!(next.contains("convergence is pending"), "{report}");
        assert!(next.contains("restore a valid receipt"), "{report}");
        assert!(next.contains("formation update"), "{report}");
        assert_eq!(std::fs::read(&binary).unwrap(), NEW_RELEASE.as_bytes());
        assert_eq!(std::fs::read_to_string(receipt_path).unwrap(), receipt);
    }
}

/// Even a different file with identical bytes is a change of destination.
#[test]
fn update_preserves_a_replaced_destination() {
    let (root, binary) = installed();
    let built = std::fs::read(&binary).unwrap();
    let replacement = binary.with_file_name("replacement");
    executable(&replacement, &built);
    let inode = std::fs::metadata(&replacement).unwrap().ino();
    release(
        &root.home(),
        "9.9.9",
        NEW_RELEASE.as_bytes(),
        &sha256(NEW_RELEASE.as_bytes()),
    );
    before_download(
        &root,
        "9.9.9",
        "#!/bin/sh\nmv -f \"$1/replacement\" \"$1/formation\"\n",
    );

    let output = update(&root, &binary, &["--version", "9.9.9", "--json"]);
    assert!(!output.status.success(), "{output:?}");
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(error["code"], "update_conflict", "{error}");
    assert_eq!(std::fs::metadata(&binary).unwrap().ino(), inode);
    assert_eq!(std::fs::read(&binary).unwrap(), built);
    let mut leftovers: Vec<_> = std::fs::read_dir(binary.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    leftovers.sort();
    assert_eq!(leftovers, [".formation.update.lock", "formation"]);
}

/// Complete a newer update from the older update's download, before the older commit.
fn overlapping_updates(root: &TempRoot, binary: &Path, other_name: &str) -> std::process::Output {
    let older = b"#!/bin/sh\n# Older fixture release\n";
    release(&root.home(), "9.9.8", older, &sha256(older));
    release(
        &root.home(),
        "9.9.9",
        NEW_RELEASE.as_bytes(),
        &sha256(NEW_RELEASE.as_bytes()),
    );
    before_download(
        root,
        "9.9.8",
        &format!("#!/bin/sh\nexec \"$1/{other_name}\" update --version 9.9.9 --json >/dev/null\n"),
    );
    update(root, binary, &["--version", "9.9.8", "--json"])
}

#[test]
fn update_conflicts_with_an_overlapping_update_to_the_same_install() {
    let (root, binary) = installed();
    let output = overlapping_updates(&root, &binary, "formation");
    assert!(!output.status.success(), "{output:?}");
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(error["code"], "update_conflict", "{error}");
    assert_eq!(std::fs::read(&binary).unwrap(), NEW_RELEASE.as_bytes());
}

#[test]
fn update_allows_an_overlapping_update_to_another_install() {
    let (root, binary) = installed();
    let other = binary.with_file_name("other-formation");
    std::fs::copy(&binary, &other).unwrap();
    let output = overlapping_updates(&root, &binary, "other-formation");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        std::fs::read(&binary).unwrap(),
        b"#!/bin/sh\n# Older fixture release\n"
    );
    assert_eq!(std::fs::read(&other).unwrap(), NEW_RELEASE.as_bytes());
}

/// A download that does not match its published SHA-256 replaces nothing.
#[test]
fn update_refuses_a_download_with_the_wrong_checksum() {
    let (root, binary) = installed();
    release(
        &root.home(),
        "9.9.9",
        NEW_RELEASE.as_bytes(),
        &"0".repeat(64),
    );
    let output = update(&root, &binary, &["--version", "9.9.9", "--json"]);
    assert!(!output.status.success());
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(error["code"], "update_checksum");
    assert_eq!(
        std::fs::read(&binary).unwrap(),
        std::fs::read(env!("CARGO_BIN_EXE_formation")).unwrap()
    );
    let leftovers: Vec<_> = std::fs::read_dir(binary.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(leftovers, ["formation"]);
}

/// The recovery command fetches nothing it executes, and curl runs with the updater's policy.
fn assert_safe_recovery(command: &str) {
    for required in [
        "--disable",
        "--fail",
        "--proto '=https'",
        "--proto-redir '=https'",
        "--location",
    ] {
        assert!(command.contains(required), "{required} missing: {command}");
    }
    assert!(!command.contains("install.sh"), "{command}");
    assert!(!command.contains("| sh "), "{command}");
    assert!(!command.contains("curl -fsSL"), "{command}");
    assert!(command.contains(MANIFEST), "{command}");
    assert!(command.contains(&format!("{MANIFEST}.sig")), "{command}");
    assert!(
        command.contains("openssl dgst -sha256 -verify"),
        "{command}"
    );
}

/// A binary that is not its version's published release is reported, never replaced.
#[test]
fn update_reports_a_local_build_instead_of_replacing_it() {
    let (root, binary) = installed();
    let built = std::fs::read(env!("CARGO_BIN_EXE_formation")).unwrap();
    release(
        &root.home(),
        env!("CARGO_PKG_VERSION"),
        &built,
        &"0".repeat(64),
    );
    let output = update(&root, &binary, &["--version", "9.9.9", "--json"]);
    assert!(output.status.success(), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["action"], "report");
    assert_eq!(report["owner"], "unrecognized");
    assert_safe_recovery(report["command"].as_str().unwrap());
    assert_eq!(std::fs::read(&binary).unwrap(), built);
    let human = update(&root, &binary, &["--version", "9.9.9"]);
    assert!(human.status.success(), "{human:?}");
    let text = String::from_utf8(human.stdout).unwrap();
    assert!(text.contains(report["command"].as_str().unwrap()), "{text}");
    assert!(!text.contains("install.sh"), "{text}");
    assert_eq!(std::fs::read(&binary).unwrap(), built);
}

/// Without `curl` the owner is unchecked and the report carries the same safe recovery command.
#[test]
fn update_reports_the_verified_recovery_when_curl_is_missing() {
    let root = TempRoot::new("FORMATION").unwrap();
    let built = std::fs::read(env!("CARGO_BIN_EXE_formation")).unwrap();
    let binary = root.path().join("install").join("formation");
    executable(&binary, &built);
    let run = |extra: &[&str]| {
        let mut cmd = root.command(&binary);
        cmd.env("PATH", root.bin())
            .arg("update")
            .args(["--version", "9.9.9"])
            .args(extra);
        SpawnedChild::spawn(&mut cmd).wait_within(CHILD_DEADLINE)
    };
    let output = run(&["--json"]);
    assert!(output.status.success(), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["action"], "report");
    assert_eq!(report["owner"], "unchecked");
    let command = report["command"].as_str().unwrap();
    assert_safe_recovery(command);
    let human = run(&[]);
    assert!(human.status.success(), "{human:?}");
    assert!(String::from_utf8(human.stdout).unwrap().contains(command));
    assert_eq!(std::fs::read(&binary).unwrap(), built);
}

/// The reported command installs a release whose bytes match the published SHA-256 and refuses
/// any other, leaving the destination as it was.
#[test]
fn update_recovery_command_installs_only_verified_bytes() {
    let (root, binary) = installed();
    let built = std::fs::read(env!("CARGO_BIN_EXE_formation")).unwrap();
    release(
        &root.home(),
        env!("CARGO_PKG_VERSION"),
        &built,
        &"0".repeat(64),
    );
    release(
        &root.home(),
        "9.9.9",
        NEW_RELEASE.as_bytes(),
        &"0".repeat(64),
    );
    let output = update(&root, &binary, &["--version", "9.9.9", "--json"]);
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let command = report["command"].as_str().unwrap();
    let run = || {
        let mut cmd = root.command("sh");
        cmd.args(["-c", command]);
        SpawnedChild::spawn(&mut cmd).wait_within(CHILD_DEADLINE)
    };
    let refused = run();
    assert!(!refused.status.success(), "{refused:?}");
    assert_eq!(std::fs::read(&binary).unwrap(), built);
    release(
        &root.home(),
        "9.9.9",
        NEW_RELEASE.as_bytes(),
        &sha256(NEW_RELEASE.as_bytes()),
    );
    let signature = root
        .home()
        .join("releases/v9.9.9")
        .join(format!("{MANIFEST}.sig"));
    let dir = root.home().join("releases/v9.9.9");
    let manifest = dir.join(MANIFEST);
    let valid = std::fs::read_to_string(&manifest).unwrap();
    let (_, rows) = valid.split_once('\n').unwrap();
    for header in ["", "# release v1.2.3\n"] {
        std::fs::write(&manifest, format!("{header}{rows}")).unwrap();
        sign(&dir);
        let refused = run();
        assert!(!refused.status.success(), "{refused:?}");
        assert_eq!(std::fs::read(&binary).unwrap(), built);
    }
    std::fs::write(manifest, valid).unwrap();
    sign(&dir);
    let valid_signature = std::fs::read(&signature).unwrap();
    std::fs::write(&signature, b"wrong signature").unwrap();
    let refused = run();
    assert!(!refused.status.success(), "{refused:?}");
    assert_eq!(std::fs::read(&binary).unwrap(), built);
    std::fs::write(signature, valid_signature).unwrap();

    let installed = run();
    assert!(installed.status.success(), "{installed:?}");
    assert_eq!(std::fs::read(&binary).unwrap(), NEW_RELEASE.as_bytes());
    let leftovers: Vec<_> = std::fs::read_dir(binary.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(leftovers, ["formation"]);
}

/// Empty or malformed checksums are refused, and a valid checksum is still refused when neither
/// supported checksum utility is available. These failures happen before creating a staged file.
#[test]
fn update_recovery_command_requires_checksum_tool_and_lowercase_digest() {
    let digests = [
        String::new(),
        "0".repeat(63),
        "A".repeat(64),
        format!("{}g", "0".repeat(63)),
        sha256(NEW_RELEASE.as_bytes()),
    ];
    for digest in digests {
        let (root, binary) = installed();
        let original = std::fs::read(&binary).unwrap();
        let command = recovery_command(&root, &binary, &digest);
        let path = recovery_path_without_checksum_tools(&root);
        let mut cmd = root.command("/bin/sh");
        cmd.env("PATH", path).args(["-c", &command]);
        let output = SpawnedChild::spawn(&mut cmd).wait_within(CHILD_DEADLINE);
        assert!(!output.status.success(), "digest {digest:?}: {output:?}");
        assert_eq!(std::fs::read(&binary).unwrap(), original);
        let entries: Vec<_> = std::fs::read_dir(binary.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(entries, ["formation"]);
    }
}

/// A failed rename or a signal before it completes removes the staged file and preserves the
/// destination binary.
#[test]
fn update_recovery_command_cleans_staging_when_rename_fails_or_is_interrupted() {
    for (program, script) in [
        ("install", "#!/bin/sh\nexit 1\n"),
        ("mv", "#!/bin/sh\nexit 1\n"),
        ("mv", "#!/bin/sh\nkill -TERM \"$PPID\"\nexit 0\n"),
    ] {
        let (root, binary) = installed();
        let original = std::fs::read(&binary).unwrap();
        let command = recovery_command(&root, &binary, &sha256(NEW_RELEASE.as_bytes()));
        executable(&root.bin().join(program), script.as_bytes());
        let mut cmd = root.command("sh");
        cmd.args(["-c", &command]);
        let output = SpawnedChild::spawn(&mut cmd).wait_within(CHILD_DEADLINE);
        assert!(!output.status.success(), "{output:?}");
        assert_eq!(std::fs::read(&binary).unwrap(), original);
        let entries: Vec<_> = std::fs::read_dir(binary.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(entries, ["formation"]);
    }
}

/// A download that cannot reach the release is an error, not an ownership verdict.
#[test]
fn update_fails_when_the_release_cannot_be_reached() {
    let (root, binary) = installed();
    std::fs::write(root.home().join("offline"), b"").unwrap();
    let output = update(&root, &binary, &["--version", "9.9.9", "--json"]);
    assert!(!output.status.success(), "{output:?}");
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(error["code"], "update_download");
}

/// `--check` writes nothing into the install directory, so a read-only one is fine.
#[test]
fn update_check_writes_nothing_beside_the_binary() {
    let (root, binary) = installed();
    release(
        &root.home(),
        "9.9.9",
        NEW_RELEASE.as_bytes(),
        &sha256(NEW_RELEASE.as_bytes()),
    );
    let dir = binary.parent().unwrap().to_path_buf();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
    let output = update(&root, &binary, &["--check", "--version", "9.9.9", "--json"]);
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(output.status.success(), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["action"], "would_replace");
    assert!(report["next"].as_array().unwrap().is_empty());
    let entries: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(entries, ["formation"]);
}

/// Every path and file digest under `dir`, sorted, so a run can be shown to have changed nothing.
fn tree(dir: &Path) -> Vec<(PathBuf, Option<String>)> {
    let mut paths = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        for entry in std::fs::read_dir(&next).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path.clone());
            }
            paths.push(path);
        }
    }
    paths.sort();
    paths
        .into_iter()
        .map(|path| {
            let digest = path
                .is_file()
                .then(|| sha256(&std::fs::read(&path).unwrap()));
            (path, digest)
        })
        .collect()
}

/// An npm install of the current release: the package files, the binary its postinstall would
/// fetch, stand-ins for npm, the package wrapper and its installer script that record any run,
/// and the current release published with a signed manifest. Returns the package directory and
/// its binary.
fn npm_installed(root: &TempRoot) -> (PathBuf, PathBuf) {
    release_fixture(root);
    let package = root
        .path()
        .join("global/lib/node_modules/@orbit-tools/formation");
    let binary = package.join("binaries/formation");
    let built = std::fs::read(env!("CARGO_BIN_EXE_formation")).unwrap();
    executable(&binary, &built);
    release(
        &root.home(),
        env!("CARGO_PKG_VERSION"),
        &built,
        &sha256(&built),
    );
    std::fs::write(
        package.join("package.json"),
        format!(
            "{{\"version\":\"{}\",\"scripts\":{{\"postinstall\":\"node scripts/install-binary.js\"}}}}",
            env!("CARGO_PKG_VERSION")
        ),
    )
    .unwrap();
    executable(
        &package.join("bin/formation.js"),
        b"#!/bin/sh\necho wrapper >> \"$HOME/ran\"\n",
    );
    executable(
        &package.join("scripts/install-binary.js"),
        b"#!/bin/sh\necho installer >> \"$HOME/ran\"\n",
    );
    executable(
        &root.bin().join("npm"),
        b"#!/bin/sh\necho npm >> \"$HOME/ran\"\n",
    );
    (package, binary)
}

/// What the recording stand-ins wrote, in run order.
fn ran(root: &TempRoot) -> String {
    std::fs::read_to_string(root.home().join("ran")).unwrap_or_default()
}

/// The binary inside an npm install is replaced in place by the target release only after both
/// signed digests match; `--check` first predicts it and writes nothing. npm, the package wrapper
/// and its installer never run, and the target first runs for the converging `init`.
#[test]
fn update_replaces_a_verified_npm_binary_without_running_package_code() {
    let root = TempRoot::new("FORMATION").unwrap();
    let (package, binary) = npm_installed(&root);
    let guidance = update_guidance();
    assert!(guidance.contains("`update` never runs npm or any other package-registry code"));
    assert!(guidance.contains("It replaces only the package's `binaries/formation`"));
    // Even an npm pointed at another prefix must never be consulted or install there.
    executable(
        &root.bin().join("npm"),
        b"#!/bin/sh\necho npm >> \"$HOME/ran\"\necho \"$HOME/other/lib/node_modules\"\n",
    );
    let claude = root.home().join(".claude");
    std::fs::create_dir(&claude).unwrap();
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    let init = bounded(
        root.command(&binary)
            .args(["init", "--provider", "claude", "--json"]),
    );
    assert!(init.status.success(), "{init:?}");
    release(
        &root.home(),
        "9.9.9",
        RECORDING_RELEASE.as_bytes(),
        &sha256(RECORDING_RELEASE.as_bytes()),
    );
    let before = tree(&package);
    let output = update(&root, &binary, &["--check", "--version", "9.9.9", "--json"]);
    assert!(output.status.success(), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["action"], "would_replace", "{report}");
    assert_eq!(report["owner"], "npm", "{report}");
    assert_eq!(report["changed"], false);
    assert!(report.get("command").is_none(), "{report}");
    assert_eq!(ran(&root), "");
    assert_eq!(tree(&package), before);

    let output = update(&root, &binary, &["--version", "9.9.9", "--json"]);
    assert!(output.status.success(), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["action"], "replaced", "{report}");
    assert_eq!(report["owner"], "npm", "{report}");
    assert_eq!(report["changed"], true);
    assert!(report.get("command").is_none(), "{report}");
    assert_eq!(report["init"]["changed"], false, "{report}");
    assert_eq!(
        std::fs::read(&binary).unwrap(),
        RECORDING_RELEASE.as_bytes()
    );
    assert_eq!(ran(&root), "target\n");
    for file in [
        "package.json",
        "bin/formation.js",
        "scripts/install-binary.js",
    ] {
        let path = package.join(file);
        let unchanged = before.iter().find(|(entry, _)| *entry == path).unwrap();
        assert_eq!(
            unchanged.1,
            Some(sha256(&std::fs::read(&path).unwrap())),
            "{file}"
        );
    }
}

/// An npm install that is not its version's signed release binary, or a target whose signed
/// manifest does not vouch for the download, is never replaced: the run reports or refuses with
/// the package byte-unchanged, and no npm, package or downloaded code runs. A report carries the
/// signed manual install command for the package's `binaries/formation`, and that command installs
/// the verified target there without touching the package's other files.
#[test]
fn update_keeps_an_npm_install_it_cannot_verify() {
    // (case, result under --check, result without it): an action, or an error code.
    for (case, check, run) in [
        ("legacy", "report", "report"),
        ("modified", "report", "report"),
        ("mismatched", "would_replace", "update_checksum"),
        ("malformed", "update_checksum", "update_checksum"),
        ("unlisted", "target_unverified", "update_resolve"),
    ] {
        let root = TempRoot::new("FORMATION").unwrap();
        let (package, binary) = npm_installed(&root);
        let digest = if case == "mismatched" {
            "0".repeat(64)
        } else {
            sha256(RECORDING_RELEASE.as_bytes())
        };
        release(&root.home(), "9.9.9", RECORDING_RELEASE.as_bytes(), &digest);
        let current = root
            .home()
            .join("releases")
            .join(format!("v{}", env!("CARGO_PKG_VERSION")));
        let target = root.home().join("releases/v9.9.9");
        match case {
            "legacy" => {
                std::fs::remove_file(current.join(MANIFEST)).unwrap();
                std::fs::remove_file(current.join(format!("{MANIFEST}.sig"))).unwrap();
            }
            "modified" => {
                let mut bytes = std::fs::read(&binary).unwrap();
                bytes.push(b'\n');
                std::fs::write(&binary, bytes).unwrap();
            }
            "malformed" => {
                std::fs::write(
                    target.join(MANIFEST),
                    format!("# release v9.9.9\nnot-a-digest  {ASSET}\n"),
                )
                .unwrap();
                sign(&target);
            }
            "unlisted" => {
                std::fs::write(
                    target.join(MANIFEST),
                    format!("# release v9.9.9\n{digest}  formation-other-platform\n"),
                )
                .unwrap();
                sign(&target);
            }
            _ => {}
        }
        let installed = std::fs::read(&binary).unwrap();
        let before = tree(&package);
        let dir = binary.canonicalize().unwrap().parent().unwrap().to_owned();
        let mut command = None;
        for (mode, expected) in [("check", check), ("run", run)] {
            let mut args = vec!["--version", "9.9.9", "--json"];
            if mode == "check" {
                args.push("--check");
            }
            let output = update(&root, &binary, &args);
            if expected.starts_with("update_") {
                assert!(!output.status.success(), "{case} {mode}: {output:?}");
                assert!(output.stdout.is_empty(), "{case} {mode}");
                let error: Value = serde_json::from_slice(&output.stderr).unwrap();
                assert_eq!(error["code"], expected, "{case} {mode}: {error}");
            } else {
                assert!(output.status.success(), "{case} {mode}: {output:?}");
                let report: Value = serde_json::from_slice(&output.stdout).unwrap();
                assert_eq!(report["action"], expected, "{case} {mode}: {report}");
                assert_eq!(report["changed"], false, "{case} {mode}");
                if expected == "report" {
                    assert_eq!(report["owner"], "unrecognized", "{case} {mode}");
                    let text = report["command"].as_str().unwrap().to_owned();
                    assert_safe_recovery(&text);
                    assert!(!text.contains("npm"), "{case} {mode}: {text}");
                    assert!(
                        text.contains(&format!("'{}/formation'", dir.display())),
                        "{case} {mode}: {text}"
                    );
                    command = Some(text);
                } else {
                    assert_eq!(report["owner"], "npm", "{case} {mode}");
                    assert!(report.get("command").is_none(), "{case} {mode}");
                }
            }
            assert_eq!(ran(&root), "", "{case} {mode}");
            assert_eq!(tree(&package), before, "{case} {mode}");
            assert_eq!(std::fs::read(&binary).unwrap(), installed, "{case} {mode}");
            let mode_bits = std::fs::metadata(&binary).unwrap().permissions().mode();
            assert_eq!(mode_bits & 0o777, 0o755, "{case} {mode}");
        }
        if case == "legacy" {
            let mut cmd = root.command("sh");
            cmd.args(["-c", &command.unwrap()]);
            let output = SpawnedChild::spawn(&mut cmd).wait_within(CHILD_DEADLINE);
            assert!(output.status.success(), "{output:?}");
            assert_eq!(
                std::fs::read(&binary).unwrap(),
                RECORDING_RELEASE.as_bytes()
            );
            assert_eq!(ran(&root), "");
            for (path, digest) in before {
                if path != binary && path.is_file() {
                    assert_eq!(Some(sha256(&std::fs::read(&path).unwrap())), digest);
                }
            }
        }
    }
}

/// Both parent signals cancel an in-flight download and sweep its process group.
#[test]
fn update_signals_cancel_download_and_reap_its_group() {
    for signal in [libc::SIGINT, libc::SIGTERM] {
        let (root, binary) = installed();
        release(
            &root.home(),
            "9.9.9",
            NEW_RELEASE.as_bytes(),
            &sha256(NEW_RELEASE.as_bytes()),
        );
        let curl = FAKE_CURL.replace(
            "\"$file.before-download\" \"${out%/*}\" || exit 1",
            "exec \"$file.before-download\" \"${out%/*}\"",
        );
        executable(&root.bin().join("curl"), curl.as_bytes());
        before_download(
            &root,
            "9.9.9",
            "#!/bin/sh\nsleep 60 &\nworker=$!\ntrap 'kill \"$worker\" 2>/dev/null; wait \"$worker\"; exit 0' TERM\nprintf '%s %s\\n' \"$$\" \"$worker\" > \"$HOME/started\"\nwait \"$worker\"\n",
        );
        let mut child = SpawnedChild::spawn(root.command(&binary).args([
            "update",
            "--version",
            "9.9.9",
            "--json",
        ]));
        let marker = root.home().join("started");
        let pids = child.until(CHILD_DEADLINE, || {
            let text = std::fs::read_to_string(&marker).ok()?;
            let pids: Vec<libc::pid_t> = text
                .split_whitespace()
                .map(|pid| pid.parse().unwrap())
                .collect();
            (pids.len() == 2).then_some(pids)
        });
        let entries: Vec<_> = std::fs::read_dir(binary.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert!(
            entries
                .iter()
                .any(|name| name.to_string_lossy().starts_with(".formation.update."))
        );
        // SAFETY: the fixture owns this live Formation process.
        assert_eq!(
            unsafe { libc::kill(child.pid().try_into().unwrap(), signal) },
            0
        );
        let output = child.wait_within(CHILD_DEADLINE);
        assert!(!output.status.success(), "{output:?}");
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["code"], "update_download");
        assert!(error.to_string().contains("cancelled"), "{error}");
        // SAFETY: the leader PID identifies the fixture's separate process group.
        assert_eq!(unsafe { libc::kill(-pids[0], 0) }, -1);
        assert_eq!(
            std::io::Error::last_os_error().raw_os_error(),
            Some(libc::ESRCH)
        );
        for pid in pids {
            // SAFETY: signal zero checks existence without delivering a signal.
            assert_eq!(unsafe { libc::kill(pid, 0) }, -1, "process {pid} survived");
            assert_eq!(
                std::io::Error::last_os_error().raw_os_error(),
                Some(libc::ESRCH)
            );
        }
        assert_eq!(
            std::fs::read(&binary).unwrap(),
            std::fs::read(env!("CARGO_BIN_EXE_formation")).unwrap()
        );
        let entries: Vec<_> = std::fs::read_dir(binary.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(entries, ["formation"]);
    }
}

/// Convergence refuses unsafe provider directories and resumes after permissions are repaired.
#[test]
fn update_convergence_refuses_writable_provider_directories_and_recovers() {
    let guidance = update_guidance();
    assert!(guidance.contains("with the same arguments to attempt the skill and hook refresh"));
    assert!(guidance.contains("The refresh is only attempted"));
    assert!(guidance.contains("the new binary's `formation init` can still fail"));
    for (path, mode) in [(".claude", 0o775), (".claude/skills/formation", 0o777)] {
        let (root, binary) = installed();
        let initial = SpawnedChild::spawn(root.command(&binary).args([
            "init",
            "--provider",
            "claude",
            "--json",
        ]))
        .wait_within(CHILD_DEADLINE);
        assert!(initial.status.success(), "{initial:?}");
        let skill = root.home().join(".claude/skills/formation/SKILL.md");
        let original = std::fs::read(&skill).unwrap();
        let old = b"old release skill content\n";
        std::fs::write(&skill, old).unwrap();
        let mut hash = 0xcbf29ce484222325u64;
        for byte in old {
            hash = (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3);
        }
        let receipt = root.home().join(".formation/init.json");
        let mut doc: Value = serde_json::from_slice(&std::fs::read(&receipt).unwrap()).unwrap();
        let entries = doc["providers"]["claude"]["files"].as_object_mut().unwrap();
        let key = entries
            .keys()
            .find(|key| key.ends_with("SKILL.md"))
            .unwrap()
            .clone();
        entries.insert(key, Value::String(format!("fnv1a64:{hash:016x}")));
        std::fs::write(&receipt, serde_json::to_vec_pretty(&doc).unwrap()).unwrap();
        let before = std::fs::read(&receipt).unwrap();
        let unsafe_dir = root.home().join(path);
        std::fs::set_permissions(&unsafe_dir, std::fs::Permissions::from_mode(mode)).unwrap();
        let output = update(
            &root,
            &binary,
            &["--version", env!("CARGO_PKG_VERSION"), "--json"],
        );
        assert!(output.status.success(), "{output:?}");
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert!(
            report["next"]
                .to_string()
                .contains("formation init did not run with the new binary"),
            "{report}"
        );
        assert_eq!(std::fs::read(&skill).unwrap(), old);
        assert_eq!(std::fs::read(&receipt).unwrap(), before);
        std::fs::set_permissions(&unsafe_dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        let output = update(
            &root,
            &binary,
            &["--version", env!("CARGO_PKG_VERSION"), "--json"],
        );
        assert!(output.status.success(), "{output:?}");
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(
            report["init"]["providers"][0]["status"], "installed",
            "{report}"
        );
        assert_eq!(std::fs::read(&skill).unwrap(), original);
    }
}

/// A binary in a directory containing control characters, line separators, bidi marks, shell
/// metacharacters, and a trailing newline keeps every line of human output escaped while the
/// shown recovery command still installs into that exact directory.
#[test]
fn update_escapes_unusual_binary_directory_and_keeps_recovery_command_runnable() {
    let unusual = "dir\u{1b}[31m\u{202e}\u{2028}\u{2029}\n0%s\\'end\n";
    let root = TempRoot::new("FORMATION").unwrap();
    let built = std::fs::read(env!("CARGO_BIN_EXE_formation")).unwrap();
    let binary = root.path().join(unusual).join("formation");
    executable(&binary, &built);

    // Without curl on PATH: reproduces --check --version 9.9.9.
    let run_no_curl = |extra: &[&str]| {
        let mut cmd = root.command(&binary);
        cmd.env("PATH", root.bin())
            .arg("update")
            .args(["--version", "9.9.9", "--check"])
            .args(extra);
        SpawnedChild::spawn(&mut cmd).wait_within(CHILD_DEADLINE)
    };
    let json_out = run_no_curl(&["--json"]);
    assert!(json_out.status.success(), "{json_out:?}");
    let report: Value = serde_json::from_slice(&json_out.stdout).unwrap();
    let command = report["command"].as_str().unwrap();
    assert_safe_recovery(command);
    let human_out = run_no_curl(&[]);
    assert!(human_out.status.success(), "{human_out:?}");
    let text = String::from_utf8(human_out.stdout).unwrap();
    let forbidden = ['\u{1b}', '\u{202e}', '\u{2028}', '\u{2029}', '\r', '\t'];
    assert!(!text.contains(forbidden), "{text:?}");
    assert_eq!(text.lines().count(), 4, "{text:?}");
    assert!(text.contains(command), "{text:?}");
    assert!(
        text.contains(r"\u{1b}[31m\u{202e}\u{2028}\u{2029}\n0%s\'end\n"),
        "{text:?}"
    );
    assert_eq!(std::fs::read(&binary).unwrap(), built);

    // Unrecognized owner with fixture release: recovery command appears on both the action line
    // and in `next`, stays escaped, and installs the verified target into the exact directory.
    release_fixture(&root);
    release(
        &root.home(),
        env!("CARGO_PKG_VERSION"),
        &built,
        &"0".repeat(64),
    );
    release(
        &root.home(),
        "9.9.9",
        NEW_RELEASE.as_bytes(),
        &sha256(NEW_RELEASE.as_bytes()),
    );
    let human_out = update(&root, &binary, &["--version", "9.9.9"]);
    assert!(human_out.status.success(), "{human_out:?}");
    let text = String::from_utf8(human_out.stdout).unwrap();
    assert!(!text.contains(forbidden), "{text:?}");
    assert!(text.contains(command), "{text:?}");
    let shown_command = text
        .lines()
        .find_map(|line| line.split_once("left to you: `"))
        .and_then(|(_, rest)| rest.strip_suffix('`'))
        .unwrap();
    assert_eq!(shown_command, command);
    let mut install_cmd = root.command("sh");
    install_cmd.args(["-c", shown_command]);
    let install_out = SpawnedChild::spawn(&mut install_cmd).wait_within(CHILD_DEADLINE);
    assert!(install_out.status.success(), "{install_out:?}");
    assert_eq!(std::fs::read(&binary).unwrap(), NEW_RELEASE.as_bytes());
    let entries: Vec<_> = std::fs::read_dir(binary.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(entries, ["formation"]);

    // Unusual characters in FORMATION_HOME are escaped in `next` when init.json is unreadable.
    let weird_home = root.path().join("home\u{1b}[31m\u{202e}\u{2028}");
    std::fs::create_dir_all(&weird_home).unwrap();
    std::fs::write(weird_home.join("init.json"), "not json").unwrap();
    let (clean_root, clean_binary) = installed();
    let converge_out = bounded(
        clean_root
            .command(&clean_binary)
            .env("FORMATION_HOME", &weird_home)
            .args(["update", "--version", env!("CARGO_PKG_VERSION")]),
    );
    assert!(converge_out.status.success(), "{converge_out:?}");
    let text = String::from_utf8(converge_out.stdout).unwrap();
    assert!(!text.contains(forbidden), "{text:?}");
    assert!(text.contains(r"home\u{1b}[31m\u{202e}\u{2028}"), "{text:?}");
}

/// A non-UTF-8 binary directory path still produces a recovery command that installs into that
/// exact directory without lossy replacement characters. macOS filesystems reject
/// non-UTF-8 names (`EILSEQ` from `create_dir_all`), so the fixture cannot exist there; the
/// byte-oriented filesystems on other Unix platforms allow it.
#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn update_recovery_command_targets_a_non_utf8_directory() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let root = TempRoot::new("FORMATION").unwrap();
    release_fixture(&root);
    let built = std::fs::read(env!("CARGO_BIN_EXE_formation")).unwrap();
    let dir = root.path().join(OsStr::from_bytes(b"raw-\xff-dir"));
    let binary = dir.join("formation");
    executable(&binary, &built);
    release(
        &root.home(),
        env!("CARGO_PKG_VERSION"),
        &built,
        &"0".repeat(64),
    );
    release(
        &root.home(),
        "9.9.9",
        NEW_RELEASE.as_bytes(),
        &sha256(NEW_RELEASE.as_bytes()),
    );
    // The JSON report renders the binary lossily, as the human report does, while its
    // recovery command keeps the exact directory bytes and installs into it.
    let json_out = update(&root, &binary, &["--version", "9.9.9", "--json"]);
    assert!(json_out.status.success(), "{json_out:?}");
    let report: Value = serde_json::from_slice(&json_out.stdout).unwrap();
    assert_eq!(report["action"], "report", "{report}");
    let shown_binary = report["binary"].as_str().unwrap();
    assert_eq!(
        shown_binary,
        binary.canonicalize().unwrap().to_string_lossy(),
        "{report}"
    );
    assert!(shown_binary.contains('\u{fffd}'), "{report}");
    let json_command = report["command"].as_str().unwrap();
    assert_safe_recovery(json_command);
    assert!(json_command.contains(r"\0377"), "{json_command}");
    let mut install_cmd = root.command("sh");
    install_cmd.args(["-c", json_command]);
    let install_out = SpawnedChild::spawn(&mut install_cmd).wait_within(CHILD_DEADLINE);
    assert!(install_out.status.success(), "{install_out:?}");
    assert_eq!(std::fs::read(&binary).unwrap(), NEW_RELEASE.as_bytes());
    executable(&binary, &built);
    let human_out = update(&root, &binary, &["--version", "9.9.9"]);
    assert!(human_out.status.success(), "{human_out:?}");
    let text = String::from_utf8(human_out.stdout).unwrap();
    let shown_command = text
        .lines()
        .find_map(|line| line.split_once("left to you: `"))
        .and_then(|(_, rest)| rest.strip_suffix('`'))
        .unwrap();
    assert_safe_recovery(shown_command);
    assert!(shown_command.contains(r"\0377"), "{shown_command}");
    let mut install_cmd = root.command("sh");
    install_cmd.args(["-c", shown_command]);
    let install_out = SpawnedChild::spawn(&mut install_cmd).wait_within(CHILD_DEADLINE);
    assert!(install_out.status.success(), "{install_out:?}");
    assert_eq!(std::fs::read(&binary).unwrap(), NEW_RELEASE.as_bytes());
    let entries: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(entries, ["formation"]);
}

/// A relative `TMPDIR` stays bound to the verified download even when the working directory ends
/// in one or more newlines and the recovery command changes into an encoded binary directory.
#[test]
fn update_recovery_command_preserves_relative_tmpdir_with_trailing_newline_cwd() {
    let real_mktemp = ["/usr/bin", "/bin"]
        .into_iter()
        .map(|dir| Path::new(dir).join("mktemp"))
        .find(|path| path.is_file())
        .unwrap_or_else(|| panic!("missing test utility mktemp"));

    for (cwd_name, with_decoy) in [
        ("cwd", false),
        ("cwd\n", false),
        ("cwd\n\n", false),
        ("cwd\n", true),
    ] {
        let root = TempRoot::new("FORMATION").unwrap();
        release_fixture(&root);
        let built = std::fs::read(env!("CARGO_BIN_EXE_formation")).unwrap();
        let dir = root.path().join("install\n");
        let binary = dir.join("formation");
        executable(&binary, &built);
        let command = recovery_command(&root, &binary, &sha256(NEW_RELEASE.as_bytes()));

        let cwd = root.path().join(cwd_name);
        let rel = cwd.join("rel");
        std::fs::create_dir_all(&rel).unwrap();

        let decoy_file = with_decoy.then(|| {
            let wrapper = format!(
                concat!(
                    "#!/bin/sh\n",
                    "if [ \"${{1:-}}\" = \"-d\" ]; then\n",
                    "    mkdir -p \"$TMPDIR/fixed\" && printf '%s\\n' \"$TMPDIR/fixed\"\n",
                    "else\n",
                    "    exec '{}' \"$@\"\n",
                    "fi\n"
                ),
                real_mktemp.display()
            );
            executable(&root.bin().join("mktemp"), wrapper.as_bytes());
            let decoy_dir = root.path().join("cwd/rel/fixed");
            std::fs::create_dir_all(&decoy_dir).unwrap();
            let decoy_file = decoy_dir.join("formation");
            std::fs::write(&decoy_file, b"decoy bytes\n").unwrap();
            decoy_file
        });

        let mut cmd = root.command("sh");
        cmd.current_dir(&cwd)
            .env("TMPDIR", "rel")
            .args(["-c", &command]);
        let output = SpawnedChild::spawn(&mut cmd).wait_within(CHILD_DEADLINE);
        assert!(
            output.status.success(),
            "cwd {cwd_name:?} decoy={with_decoy}: {output:?}"
        );
        assert_eq!(
            std::fs::read(&binary).unwrap(),
            NEW_RELEASE.as_bytes(),
            "cwd {cwd_name:?} decoy={with_decoy}"
        );
        let temp_entries: Vec<_> = std::fs::read_dir(&rel)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert!(
            temp_entries.is_empty(),
            "cwd {cwd_name:?} decoy={with_decoy}: {temp_entries:?}"
        );
        let install_entries: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(
            install_entries,
            ["formation"],
            "cwd {cwd_name:?} decoy={with_decoy}"
        );
        if let Some(decoy_file) = decoy_file {
            assert_eq!(std::fs::read(decoy_file).unwrap(), b"decoy bytes\n");
        }
    }
}

/// A fork that is alive when the writer closes a fixture still holds the inode for writing, so
/// executing it fails with `ExecutableFileBusy` until that child lets go. This pins the failure
/// the fork lock exists to prevent. Linux refuses that exec; macOS runs it, so the control
/// exists only where the failure does.
#[cfg(target_os = "linux")]
#[test]
fn a_fork_holding_a_fixture_open_makes_its_exec_busy_until_it_exits() {
    let root = TempRoot::new("FORMATION").unwrap();
    let path = root.path().join("fixture");
    let mut fork = None;
    support::write_executable_while_open(&path, MARKER_SCRIPT, || {
        let mut stalled = support::StalledFork::start_unlocked();
        stalled.wait_forked();
        fork = Some(stalled);
    });
    let fork = fork.unwrap();
    let busy = support::exec_once(&path).unwrap_err();
    assert_eq!(
        busy.kind(),
        std::io::ErrorKind::ExecutableFileBusy,
        "{busy}"
    );
    fork.release();
    assert!(support::exec_once(&path).unwrap().success());
}

/// A thread that forks while a fixture is being written waits for the write to finish, so the
/// first exec of the fixture succeeds with no retry even while that fork is alive.
#[test]
fn a_fork_started_during_a_fixture_write_cannot_hold_it_open() {
    let root = TempRoot::new("FORMATION").unwrap();
    let path = root.path().join("fixture");
    let (started, started_rx) = std::sync::mpsc::channel();
    let (forks, forks_rx) = std::sync::mpsc::channel();
    std::thread::scope(|scope| {
        support::write_executable_while_open(&path, MARKER_SCRIPT, || {
            assert!(support::forks_excluded());
            scope.spawn(|| {
                started.send(()).unwrap();
                forks.send(support::StalledFork::start_locked()).unwrap();
            });
            started_rx.recv().unwrap();
            assert!(support::forks_excluded());
        });
        let mut fork = forks_rx.recv().unwrap();
        fork.wait_forked();
        let status = support::exec_once(&path).unwrap();
        assert!(status.success(), "{status:?}");
        fork.release();
    });
}
