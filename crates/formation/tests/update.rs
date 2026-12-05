//! `formation update` exercised through the built CLI against a fake `curl` that serves release
//! files from the temp home, so no test reaches the network.
#![expect(clippy::unwrap_used, reason = "fixture failures should panic")]
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a test sets up fixture files and runs the built binary; production code may not"
)]

use cw_testkit::{Goldens, TempRoot};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

const ASSET: &str = if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
    "formation-aarch64-apple-darwin"
} else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
    "formation-x86_64-apple-darwin"
} else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
    "formation-aarch64-unknown-linux-gnu"
} else {
    "formation-x86_64-unknown-linux-gnu"
};

/// Serves `<url after /download/>` from `$HOME/releases/`; fails like `curl --fail` otherwise.
const FAKE_CURL: &str = r#"#!/bin/sh
out=
while [ "$#" -gt 1 ]; do
    [ "$1" = "--output" ] && out=$2
    shift
done
file="$HOME/releases/${1#*/download/}"
[ -f "$file" ] || { echo "The requested URL returned error: 404" >&2; exit 22; }
cp "$file" "$out"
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

fn release(home: &Path, version: &str, asset: &[u8], digest: &str) {
    let dir = home.join("releases").join(format!("v{version}"));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(ASSET), asset).unwrap();
    std::fs::write(dir.join(format!("{ASSET}.sha256")), format!("{digest}\n")).unwrap();
}

/// A temp root with the fake curl on `PATH` and a copy of the built binary published as the
/// current release.
fn installed() -> (TempRoot, PathBuf) {
    let root = TempRoot::new("FORMATION").unwrap();
    executable(&root.bin().join("curl"), FAKE_CURL.as_bytes());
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
    assert!(!root.home().join(".formation").exists());
    assert_eq!(
        std::fs::read(&binary).unwrap(),
        std::fs::read(env!("CARGO_BIN_EXE_formation")).unwrap()
    );
}

/// A verified release binary is replaced by the verified target, which then converges init.
#[test]
fn update_replaces_a_release_binary_and_converges_init() {
    let (root, binary) = installed();
    std::fs::create_dir_all(root.home().join(".claude")).unwrap();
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
    assert_eq!(std::fs::read(&binary).unwrap(), built);
}
