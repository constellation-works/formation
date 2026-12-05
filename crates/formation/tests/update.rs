//! `formation update --check` exercised through the built CLI, without the network.
#![expect(clippy::unwrap_used, reason = "fixture failures should panic")]
#![expect(
    clippy::disallowed_methods,
    reason = "a test runs the built binary; production code may not"
)]

use cw_testkit::{Goldens, TempRoot};

/// `--check` with an exact version reports without resolving, downloading or replacing.
#[test]
fn update_check_reports_without_changing_anything() {
    let root = TempRoot::new("FORMATION").unwrap();
    let exe = env!("CARGO_BIN_EXE_formation");
    let output = root
        .command(exe)
        .args(["update", "--check", "--version", "0.0.1", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let binary = std::path::Path::new(exe).canonicalize().unwrap();
    let text = std::str::from_utf8(&output.stdout)
        .unwrap()
        .replace(binary.to_str().unwrap(), "<binary>")
        .replace(env!("CARGO_PKG_VERSION"), "<version>");
    Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"))
        .check("output/update-check.json", &text)
        .unwrap();
    assert!(!root.home().join(".formation").exists());
}
