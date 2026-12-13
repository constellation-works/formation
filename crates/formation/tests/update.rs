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

use support::SpawnedChild;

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

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn executable(path: &Path, text: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn openssl(args: &[&std::ffi::OsStr]) -> Vec<u8> {
    let mut cmd = std::process::Command::new("/usr/bin/openssl");
    cmd.env_clear().args(args);
    let output = SpawnedChild::spawn(&mut cmd).wait_within(Duration::from_secs(10));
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
    std::fs::write(&manifest, format!("{digest}  {ASSET}\n")).unwrap();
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

fn update(root: &TempRoot, binary: &Path, args: &[&str]) -> std::process::Output {
    root.command(binary)
        .arg("update")
        .args(args)
        .output()
        .unwrap()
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
        let output = root
            .command(&binary)
            .env("FORMATION_FORMAT", "human")
            .arg("update")
            .arg("--version")
            .arg(raw)
            .output()
            .unwrap();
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

/// Missing or invalid signatures are rejected before installing by either route.
#[test]
fn update_refuses_an_unverified_release_signature() {
    for (npm, missing) in [(false, false), (false, true), (true, false), (true, true)] {
        let (root, binary) = if npm {
            let root = TempRoot::new("FORMATION").unwrap();
            let binary = npm_package_at(&root, "binaries/formation");
            (root, binary)
        } else {
            installed()
        };
        npm_release_fixture(&root);
        let original = std::fs::read(&binary).unwrap();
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
            assert!(!root.home().join("install-ran").exists());
            assert_eq!(std::fs::read(&binary).unwrap(), original);
        }
    }
}

/// A verified release binary is replaced by the verified target, which then converges init.
#[test]
fn update_replaces_a_release_binary_and_converges_init() {
    let (root, binary) = installed();
    let claude = root.home().join(".claude");
    std::fs::create_dir(&claude).unwrap();
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    let init = root
        .command(&binary)
        .args(["init", "--json"])
        .output()
        .unwrap();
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
            let init = root
                .command(&binary)
                .args([
                    "init",
                    "--provider",
                    "claude",
                    "--provider",
                    "codex",
                    "--json",
                ])
                .output()
                .unwrap();
            assert!(init.status.success(), "{init:?}");
            let plugins = root.home().join(".claude/plugins/installed_plugins.json");
            std::fs::create_dir_all(plugins.parent().unwrap()).unwrap();
            std::fs::write(
                &plugins,
                r#"{"version":2,"plugins":{"formation@local":[]}}"#,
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
                    text.contains("claude: skipped, the formation@local plugin supplies"),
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
        SpawnedChild::spawn(&mut cmd).wait_within(Duration::from_secs(10))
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
        SpawnedChild::spawn(&mut cmd).wait_within(Duration::from_secs(10))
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
        let output = SpawnedChild::spawn(&mut cmd).wait_within(Duration::from_secs(10));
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
        let output = SpawnedChild::spawn(&mut cmd).wait_within(Duration::from_secs(10));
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

/// A successful npm command that leaves the qualified package unchanged is reported.
#[test]
fn update_reports_an_npm_install_that_missed_this_binary() {
    let root = TempRoot::new("FORMATION").unwrap();
    npm_release_fixture(&root);
    let package = root
        .path()
        .join("global/lib/node_modules/@orbit-tools/formation");
    let binary = package.join("binaries/formation");
    executable(
        &binary,
        &std::fs::read(env!("CARGO_BIN_EXE_formation")).unwrap(),
    );
    std::fs::write(
        package.join("package.json"),
        format!("{{\"version\":\"{}\"}}", env!("CARGO_PKG_VERSION")),
    )
    .unwrap();
    let npm = format!(
        "#!/bin/sh\n[ \"$1\" = root ] && echo '{}'\nexit 0\n",
        root.path().join("global/lib/node_modules").display()
    );
    executable(&root.bin().join("npm"), npm.as_bytes());
    let output = update(&root, &binary, &["--version", "9.9.9", "--json"]);
    assert!(output.status.success(), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["owner"], "npm");
    assert_eq!(report["action"], "report");
    assert_eq!(report["changed"], false);
    assert_eq!(
        report["command"],
        "npm install -g @orbit-tools/formation@9.9.9"
    );
}

/// A scripts-disabled npm replacement is materialized through the package wrapper before init.
#[test]
fn update_materializes_deferred_npm_binary_and_converges_providers() {
    let root = TempRoot::new("FORMATION").unwrap();
    npm_release_fixture(&root);
    let global = root.path().join("global/lib/node_modules");
    let package = global.join("@orbit-tools/formation");
    let binary = package.join("binaries/formation");
    let built = std::fs::read(env!("CARGO_BIN_EXE_formation")).unwrap();
    executable(&binary, &built);
    std::fs::write(package.join("package.json"), b"{\"version\":\"1.0.0\"}").unwrap();
    let init = root
        .command(&binary)
        .args([
            "init",
            "--provider",
            "claude",
            "--provider",
            "codex",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(init.status.success(), "{init:?}");
    let target = root.home().join("target-formation");
    executable(
        &target,
        format!(
            "#!/bin/sh\nif [ \"$1\" = --version ]; then echo 'formation 9.9.9'; else exec '{}' \"$@\"; fi\n",
            env!("CARGO_BIN_EXE_formation")
        )
        .as_bytes(),
    );
    // POSIX-sh stand-ins for the package wrapper and its installer: the real ones need Node.js,
    // which the general Rust gate does not provision. The real wrapper's lazy install is checked
    // by `npm test --prefix npm` in the `smoke npm install` workflow.
    executable(
        &package.join("bin/formation.js"),
        concat!(
            "#!/bin/sh\n",
            "here=${0%/*}\n",
            "[ -x \"$here/../binaries/formation\" ] || \"$here/../scripts/install-binary.sh\" || exit 1\n",
            "exec \"$here/../binaries/formation\" \"$@\"\n"
        )
        .as_bytes(),
    );
    executable(
        &package.join("scripts/install-binary.sh"),
        concat!(
            "#!/bin/sh\n",
            "here=${0%/*}\n",
            "cp \"$HOME/target-formation\" \"$here/../binaries/formation\"\n",
            "chmod 755 \"$here/../binaries/formation\"\n"
        )
        .as_bytes(),
    );
    let npm = format!(
        "#!/bin/sh\nif [ \"$1\" = root ]; then echo '{}'; else printf '%s' '{{\"version\":\"9.9.9\"}}' > '{}/package.json'; /bin/unlink '{}/binaries/formation'; fi\n",
        global.display(),
        package.display(),
        package.display()
    );
    executable(&root.bin().join("npm"), npm.as_bytes());
    let output = root
        .command(&binary)
        .args(["update", "--version", "9.9.9", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["action"], "npm_installed", "{report}");
    assert!(binary.exists());
    let providers = report["init"]["providers"].as_array().unwrap();
    let names: Vec<_> = providers
        .iter()
        .filter_map(|provider| provider["provider"].as_str())
        .collect();
    assert!(
        names.contains(&"claude") && names.contains(&"codex"),
        "{report}"
    );
}

/// A different global prefix, including an npx cache, must never be modified.
#[test]
fn update_refuses_an_npm_prefix_that_does_not_own_the_binary() {
    let root = TempRoot::new("FORMATION").unwrap();
    let package = root
        .path()
        .join("cache/_npx/123/node_modules/@orbit-tools/formation");
    let binary = package.join("binaries/formation");
    let built = std::fs::read(env!("CARGO_BIN_EXE_formation")).unwrap();
    executable(&binary, &built);
    let other = root
        .path()
        .join("global/lib/node_modules/@orbit-tools/formation");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("package.json"), b"other prefix").unwrap();
    let npm = format!(
        "#!/bin/sh\nif [ \"$1\" = root ]; then echo '{}'; else echo invoked > \"$HOME/install-ran\"; fi\n",
        root.path().join("global/lib/node_modules").display()
    );
    executable(&root.bin().join("npm"), npm.as_bytes());
    let output = update(&root, &binary, &["--version", "9.9.9", "--json"]);
    assert!(output.status.success(), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["action"], "report");
    assert_eq!(report["changed"], false);
    assert!(report["next"].to_string().contains("nothing was installed"));
    assert!(!root.home().join("install-ran").exists());
    assert_eq!(std::fs::read(&binary).unwrap(), built);
    assert_eq!(
        std::fs::read(other.join("package.json")).unwrap(),
        b"other prefix"
    );
}

/// A matching prefix may be installed and its original package is checked afterward.
#[test]
fn update_installs_and_verifies_the_qualified_npm_package() {
    let root = TempRoot::new("FORMATION").unwrap();
    npm_release_fixture(&root);
    let prefix = root.path().join("global");
    let global = prefix.join("lib/node_modules");
    let package = global.join("@orbit-tools/formation");
    let binary = package.join("binaries/formation");
    executable(
        &binary,
        &std::fs::read(env!("CARGO_BIN_EXE_formation")).unwrap(),
    );
    std::fs::write(package.join("package.json"), b"{\"version\":\"1.0.0\"}").unwrap();
    executable(
        &package.join("bin/formation.js"),
        b"#!/bin/sh\necho 'formation 9.9.9'\n",
    );
    let (user_config, logs_dir) = npm_user_config(&root);
    let npm = format!(
        concat!(
            "#!/bin/sh\n",
            "if [ \"$1\" = root ]; then echo \"$NPM_CONFIG_PREFIX/lib/node_modules\"; else\n",
            "    config=${{NPM_CONFIG_USERCONFIG:-$HOME/.npmrc}}\n",
            "    timing=$(sed -n 's/^timing=//p' \"$config\")\n",
            "    logs_dir=$(sed -n 's/^logs-dir=//p' \"$config\")\n",
            "    if [ \"$timing\" = true ]; then echo timing > \"$logs_dir/install.timing.json\"; fi\n",
            "    printf '%s' '{{\"version\":\"9.9.9\"}}' > '{}/package.json'\n",
            "    echo invoked > \"$HOME/install-ran\"\n",
            "fi\n"
        ),
        package.display()
    );
    executable(&root.bin().join("npm"), npm.as_bytes());
    let output = root
        .command(&binary)
        .env("NPM_CONFIG_PREFIX", &prefix)
        .env("NPM_CONFIG_USERCONFIG", &user_config)
        .args(["update", "--version", "9.9.9", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["action"], "npm_installed");
    assert_eq!(report["changed"], true);
    assert!(root.home().join("install-ran").exists());
    assert_eq!(
        std::fs::read(logs_dir.join("install.timing.json")).unwrap(),
        b"timing\n"
    );
}

/// An npm package fixture whose binary sits at `rel` inside the qualified package.
fn npm_package_at(root: &TempRoot, rel: &str) -> PathBuf {
    let global = root.path().join("global/lib/node_modules");
    let package = global.join("@orbit-tools/formation");
    let binary = package.join(rel);
    executable(
        &binary,
        &std::fs::read(env!("CARGO_BIN_EXE_formation")).unwrap(),
    );
    std::fs::write(package.join("package.json"), b"{\"version\":\"1.0.0\"}").unwrap();
    executable(
        &package.join("bin/formation.js"),
        b"#!/bin/sh\necho 'formation 9.9.9'\n",
    );
    let npm = format!(
        "#!/bin/sh\nif [ \"$1\" = root ]; then echo '{}'; else printf '%s' '{{\"version\":\"9.9.9\"}}' > '{}/package.json'; echo invoked > \"$HOME/install-ran\"; fi\n",
        global.display(),
        package.display()
    );
    executable(&root.bin().join("npm"), npm.as_bytes());
    binary
}

/// `--check` predicts an install for a supported npm layout and changes nothing.
#[test]
fn update_check_predicts_an_npm_install_without_changing_anything() {
    let root = TempRoot::new("FORMATION").unwrap();
    npm_release_fixture(&root);
    let binary = npm_package_at(&root, "binaries/formation");
    let package = binary.parent().unwrap().parent().unwrap().to_path_buf();
    let output = update(&root, &binary, &["--check", "--version", "9.9.9", "--json"]);
    assert!(output.status.success(), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["action"], "would_npm_install", "{report}");
    assert_eq!(report["changed"], false);
    assert!(!root.home().join("install-ran").exists());
    assert_eq!(
        std::fs::read(package.join("package.json")).unwrap(),
        b"{\"version\":\"1.0.0\"}"
    );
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

fn npm_user_config(root: &TempRoot) -> (PathBuf, PathBuf) {
    let logs_dir = root.path().join("npm-logs");
    std::fs::create_dir_all(&logs_dir).unwrap();
    let user_config = root.path().join("npmrc");
    std::fs::write(
        &user_config,
        format!("timing=true\nlogs-dir={}\n", logs_dir.display()),
    )
    .unwrap();
    (user_config, logs_dir)
}

/// `--check` qualifies an npm package with `npm root -g`. That query must write no npm debug or
/// timing log, cache, update-notifier or Node compile-cache file, and it must install nothing.
#[test]
fn update_check_npm_root_query_writes_no_npm_log_or_cache() {
    assert_npm_root_query_writes_nothing(true);
}

/// The same query with `TMPDIR` naming a missing directory. The query must not create that
/// directory.
#[test]
fn update_check_npm_root_query_with_missing_tmpdir_writes_nothing() {
    assert_npm_root_query_writes_nothing(false);
}

fn assert_npm_root_query_writes_nothing(create_tmp: bool) {
    let root = TempRoot::new("FORMATION").unwrap();
    npm_release_fixture(&root);
    let prefix = root.path().join("global");
    let global = prefix.join("lib/node_modules");
    let package = global.join("@orbit-tools/formation");
    let binary = package.join("binaries/formation");
    executable(
        &binary,
        &std::fs::read(env!("CARGO_BIN_EXE_formation")).unwrap(),
    );
    std::fs::write(package.join("package.json"), b"{\"version\":\"1.0.0\"}").unwrap();
    let (user_config, _logs_dir) = npm_user_config(&root);
    // A stand-in for npm 7 or later, which writes on every run. It reads timing from the user
    // config unless the invocation overrides it; the other write switches model npm's log,
    // cache, notifier and Node compile-cache behavior.
    let npm = concat!(
        "#!/bin/sh\n",
        "if [ \"$1\" != root ]; then echo invoked > \"$HOME/install-ran\"; exit 0; fi\n",
        "config=${NPM_CONFIG_USERCONFIG:-$HOME/.npmrc}\n",
        "timing=$(sed -n 's/^timing=//p' \"$config\")\n",
        "logs_dir=$(sed -n 's/^logs-dir=//p' \"$config\")\n",
        "if [ -n \"${npm_config_timing+x}\" ]; then timing=$npm_config_timing; fi\n",
        "cache=${npm_config_cache:-$HOME/.npm}\n",
        "mkdir -p \"$cache\" || exit 1\n",
        "if [ \"${npm_config_logs_max:-10}\" != 0 ]; then\n",
        "    mkdir -p \"$cache/_logs\" && echo debug > \"$cache/_logs/0-debug-0.log\"\n",
        "fi\n",
        "if [ \"${npm_config_update_notifier:-true}\" != false ]; then\n",
        "    echo checked > \"$cache/../_update-notifier-last-checked\"\n",
        "fi\n",
        "if [ -z \"${NODE_DISABLE_COMPILE_CACHE:-}\" ]; then\n",
        "    mkdir -p \"$TMPDIR/node-compile-cache\" && echo compiled > \"$TMPDIR/node-compile-cache/entry\"\n",
        "fi\n",
        "if [ \"$timing\" = true ]; then mkdir -p \"$logs_dir\" && echo timing > \"$logs_dir/0-timing.json\"; fi\n",
        "echo \"$NPM_CONFIG_PREFIX/lib/node_modules\"\n"
    );
    executable(&root.bin().join("npm"), npm.as_bytes());
    // npm's default cache sits under HOME. TMPDIR is a path inside the temp root instead, so a
    // stray write from a regression stays under the root, where the snapshot below sees it.
    let tmp = root.path().join("tmp");
    if create_tmp {
        std::fs::create_dir_all(&tmp).unwrap();
    }
    let before = tree(root.path());
    let output = root
        .command(&binary)
        .env("TMPDIR", &tmp)
        .env("NPM_CONFIG_PREFIX", &prefix)
        .env("NPM_CONFIG_USERCONFIG", &user_config)
        .args(["update", "--check", "--version", "9.9.9", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["action"], "would_npm_install", "{report}");
    assert_eq!(report["owner"], "npm", "{report}");
    assert_eq!(report["changed"], false);
    assert_eq!(
        tree(root.path()),
        before,
        "--check wrote under the temp root"
    );
    assert!(!root.home().join("install-ran").exists());
    assert_eq!(
        std::fs::read(package.join("package.json")).unwrap(),
        b"{\"version\":\"1.0.0\"}"
    );
}

/// An unsupported layout inside the qualified package is ineligible for `--check` and for a
/// real update alike.
#[test]
fn update_check_and_update_agree_on_an_unsupported_npm_layout() {
    let root = TempRoot::new("FORMATION").unwrap();
    let binary = npm_package_at(&root, "dist/formation");
    let mut reports = Vec::new();
    for args in [
        &["--check", "--version", "9.9.9", "--json"][..],
        &["--version", "9.9.9", "--json"][..],
    ] {
        let output = update(&root, &binary, args);
        assert!(output.status.success(), "{output:?}");
        reports.push(serde_json::from_slice::<Value>(&output.stdout).unwrap());
    }
    for report in &reports {
        assert_eq!(report["action"], "report", "{report}");
        assert_eq!(report["changed"], false);
        assert!(
            report["next"]
                .to_string()
                .contains("not at the supported path")
        );
    }
    assert_eq!(reports[0]["next"], reports[1]["next"]);
    assert!(!root.home().join("install-ran").exists());
}

/// A wrapper failure leaves an explicit pending package and hook state.
#[test]
fn update_reports_pending_when_npm_binary_cannot_be_materialized() {
    let root = TempRoot::new("FORMATION").unwrap();
    npm_release_fixture(&root);
    let global = root.path().join("global/lib/node_modules");
    let package = global.join("@orbit-tools/formation");
    let binary = package.join("binaries/formation");
    executable(
        &binary,
        &std::fs::read(env!("CARGO_BIN_EXE_formation")).unwrap(),
    );
    std::fs::write(package.join("package.json"), b"{\"version\":\"1.0.0\"}").unwrap();
    executable(&package.join("bin/formation.js"), b"#!/bin/sh\nexit 1\n");
    let npm = format!(
        "#!/bin/sh\nif [ \"$1\" = root ]; then echo '{}'; else printf '%s' '{{\"version\":\"9.9.9\"}}' > '{}/package.json'; /bin/unlink '{}/binaries/formation'; fi\n",
        global.display(),
        package.display(),
        package.display()
    );
    executable(&root.bin().join("npm"), npm.as_bytes());
    let output = update(&root, &binary, &["--version", "9.9.9", "--json"]);
    assert!(!output.status.success(), "{output:?}");
    assert!(output.stdout.is_empty());
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(error["code"], "update_npm_verify");
    let message = error["error"].as_str().unwrap();
    assert!(message.contains("npm installed package @orbit-tools/formation@9.9.9"));
    assert!(message.contains("binary verification failed"));
    assert!(message.contains("skill and hook convergence is pending"));
    assert!(message.contains("npm install -g @orbit-tools/formation@9.9.9"));
    assert!(message.contains("formation --version"));
    assert!(message.contains("formation update --version 9.9.9"));
    assert!(!binary.exists());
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
        let pids = child.until(Duration::from_secs(10), || {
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
        let output = child.wait_within(Duration::from_secs(5));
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
    for (path, mode) in [(".claude", 0o775), (".claude/skills/formation", 0o777)] {
        let (root, binary) = installed();
        let initial = SpawnedChild::spawn(root.command(&binary).args([
            "init",
            "--provider",
            "claude",
            "--json",
        ]))
        .wait_within(Duration::from_secs(10));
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
