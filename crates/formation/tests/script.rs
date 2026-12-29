//! End-to-end tests for the repository gates.
#![cfg_attr(
    test,
    allow(
        clippy::expect_used,
        clippy::unwrap_used,
        reason = "integration tests assert fixture setup"
    )
)]
#![cfg(unix)]
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a test sets up fixture files and runs the built binary; production code may not"
)]

mod support;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use support::SpawnedChild;

/// Crates that the `demo` architecture-map fixture depends on.
const IMPORT_DEPS: [&str; 5] = ["serde", "serde_json", "thiserror", "time", "tracing"];

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn copy_script(name: &str, dest_root: &Path) -> PathBuf {
    let src = repo_root().join("scripts").join(name);
    let dst = dest_root.join("scripts").join(name);
    fs::create_dir_all(dst.parent().unwrap()).unwrap();
    fs::copy(&src, &dst).unwrap();
    fs::set_permissions(&dst, fs::Permissions::from_mode(0o755)).unwrap();
    dst
}

/// Runs a script the test just wrote. Another test thread may fork while the file is still open
/// for writing, which makes the first `exec` fail with "Text file busy"; the file frees at once.
fn run_script(script: &Path) -> std::process::Output {
    support::retry_busy(|| Command::new(script).output()).unwrap()
}

#[test]
fn deny_uses_a_writable_cache_when_the_cargo_home_is_unusable() {
    // make runs in the kit's temp root and isolated environment.
    let temp = cw_testkit::TempRoot::new("FORMATION").unwrap();
    let root = temp.path();
    for name in ["Makefile", "deny.toml"] {
        fs::copy(repo_root().join(name), root.join(name)).unwrap();
    }
    let cargo = root.join("cargo");
    fs::write(
        &cargo,
        r#"#!/bin/sh
set -eu
test "$1" = deny
if [ "$2" = --version ]; then exit 0; fi
test "$2" = check
test "$3" = --config
grep -Fx 'db-path = "target/cargo-deny/advisory-dbs"' "$4"
grep -Fx 'yanked = "deny"' "$4"
grep -Fx '[licenses]' "$4"
"#,
    )
    .unwrap();
    fs::set_permissions(&cargo, fs::Permissions::from_mode(0o755)).unwrap();
    let cargo_home = root.join("cargo-home");
    fs::write(&cargo_home, b"not a directory").unwrap();
    let out = temp
        .command("make")
        .args(["deny", "CARGO=./cargo"])
        .env("CARGO_HOME", cargo_home)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn check_test_modules_fails_when_parent_lacks_mod_tests() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let script = copy_script("check-test-modules.sh", root);

    // Parent module omits `mod tests;` even though tests/mod.rs declares its child.
    fs::create_dir_all(root.join("crates/demo/src/sub/tests")).unwrap();
    fs::write(root.join("crates/demo/src/sub/mod.rs"), "// no mod tests\n").unwrap();
    fs::write(root.join("crates/demo/src/sub/tests/mod.rs"), "mod unit;\n").unwrap();
    fs::write(
        root.join("crates/demo/src/sub/tests/unit.rs"),
        "#[test] fn t() {}\n",
    )
    .unwrap();

    let out = run_script(&script);
    assert_ne!(
        out.status.code(),
        Some(0),
        "expected failure when parent lacks `mod tests;`, got stdout: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("crates/demo/src/sub/tests"),
        "expected error to name the tests directory, got: {stderr}"
    );
}

#[test]
fn check_test_modules_fails_on_tests_directory_with_no_source_beside_it() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let script = copy_script("check-test-modules.sh", root);

    // `sub/` exists only to hold tests of `sub.rs`; its parent declares `mod tests;`.
    fs::create_dir_all(root.join("crates/demo/src/sub/tests")).unwrap();
    fs::write(
        root.join("crates/demo/src/sub.rs"),
        "#[cfg(test)]\nmod tests;\n",
    )
    .unwrap();
    fs::write(root.join("crates/demo/src/sub/tests/mod.rs"), "mod sub;\n").unwrap();
    fs::write(
        root.join("crates/demo/src/sub/tests/sub.rs"),
        "#[test] fn t() {}\n",
    )
    .unwrap();

    let out = run_script(&script);
    assert_ne!(out.status.code(), Some(0), "expected failure");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("crates/demo/src/sub/tests"),
        "expected error to name the tests directory, got: {stderr}"
    );
}

#[test]
fn check_test_modules_fails_on_test_file_naming_no_source_file() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let script = copy_script("check-test-modules.sh", root);

    fs::create_dir_all(root.join("crates/demo/src/sub/tests")).unwrap();
    fs::write(
        root.join("crates/demo/src/sub/mod.rs"),
        "#[cfg(test)]\nmod tests;\n",
    )
    .unwrap();
    fs::write(
        root.join("crates/demo/src/sub/tests/mod.rs"),
        "mod stray;\n",
    )
    .unwrap();
    fs::write(
        root.join("crates/demo/src/sub/tests/stray.rs"),
        "#[test] fn t() {}\n",
    )
    .unwrap();

    let out = run_script(&script);
    assert_ne!(out.status.code(), Some(0), "expected failure");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("crates/demo/src/sub/tests/stray.rs"),
        "expected error to name the test file, got: {stderr}"
    );
}

#[test]
fn check_test_modules_fails_when_src_test_names_missing_src_module() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let script = copy_script("check-test-modules.sh", root);

    fs::create_dir_all(root.join("crates/demo/src/tests")).unwrap();
    fs::write(
        root.join("crates/demo/src/lib.rs"),
        "#[cfg(test)]\nmod tests;\n",
    )
    .unwrap();
    fs::write(root.join("crates/demo/src/tests/mod.rs"), "mod src;\n").unwrap();
    fs::write(
        root.join("crates/demo/src/tests/src.rs"),
        "#[test] fn t() {}\n",
    )
    .unwrap();

    let out = run_script(&script);
    assert_ne!(out.status.code(), Some(0), "expected failure");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("crates/demo/src/tests/src.rs"),
        "expected error to name the test file, got: {stderr}"
    );
}

#[test]
fn check_test_modules_passes_on_tests_named_after_a_mod_rs_module() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let script = copy_script("check-test-modules.sh", root);

    fs::create_dir_all(root.join("crates/demo/src/app/tests")).unwrap();
    fs::write(
        root.join("crates/demo/src/app/mod.rs"),
        "#[cfg(test)]\nmod tests;\n",
    )
    .unwrap();
    fs::write(root.join("crates/demo/src/app/tests/mod.rs"), "mod app;\n").unwrap();
    fs::write(
        root.join("crates/demo/src/app/tests/app.rs"),
        "#[test] fn t() {}\n",
    )
    .unwrap();

    let out = run_script(&script);
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn check_test_modules_passes_on_tests_named_after_their_source() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let script = copy_script("check-test-modules.sh", root);

    fs::create_dir_all(root.join("crates/demo/src/sub/tests")).unwrap();
    fs::write(
        root.join("crates/demo/src/sub/mod.rs"),
        "mod unit;\n#[cfg(test)]\nmod tests;\n",
    )
    .unwrap();
    fs::write(root.join("crates/demo/src/sub/unit.rs"), "").unwrap();
    fs::write(root.join("crates/demo/src/sub/tests/mod.rs"), "mod unit;\n").unwrap();
    fs::write(
        root.join("crates/demo/src/sub/tests/unit.rs"),
        "#[test] fn t() {}\n",
    )
    .unwrap();

    let out = run_script(&script);
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn check_dependency_direction_catches_grouped_std_net_import() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let script = copy_script("check-dependency-direction.sh", root);

    let core = root.join("crates/formation-core/src");
    fs::create_dir_all(&core).unwrap();
    let cases = [
        ("lib.rs", "use std::{fmt, net};\n"),
        ("glob.rs", "use std::{net::{*}};\n"),
        (
            "block_comment.rs",
            "use std::{/* ok */ net::TcpListener};\n",
        ),
        (
            "multiline_block_comment.rs",
            "use std::{\n    /* multi\n       line */ net::TcpListener\n};\n",
        ),
    ];
    for (name, body) in cases {
        fs::write(core.join(name), body).unwrap();
    }

    let out = run_script(&script);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("no crate of Formation opens a network socket"),
        "{stderr}"
    );
    for (name, _) in cases {
        assert!(
            stderr.contains(&format!("crates/formation-core/src/{name}:")),
            "{name} was accepted: {stderr}"
        );
    }
}

/// Runs `scripts/check-dependency-direction.sh` over a throwaway workspace that passes the whole
/// gate, with `grant` written beside the grant app's entry module.
fn dependency_direction_over_grant(grant: &[(&str, &str)]) -> std::process::Output {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let script = copy_script("check-dependency-direction.sh", root);
    let write = |name: &str, text: &str| {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };

    write(
        "Cargo.toml",
        "[workspace]\nmembers = [\"crates/*\"]\nresolver = \"2\"\n",
    );
    let mut lock = String::from("version = 4\n");
    for name in ["formation", "formation-core", "formation-store"] {
        lock.push_str(&format!(
            "\n[[package]]\nname = \"{name}\"\nversion = \"0.1.0\"\n"
        ));
        write(
            &format!("crates/{name}/Cargo.toml"),
            &format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n"),
        );
        write(&format!("crates/{name}/src/lib.rs"), "");
    }
    write("Cargo.lock", &lock);

    for module in [
        "formation-core/src/composition.rs",
        "formation-core/src/runtime/exec.rs",
        "formation/src/cli.rs",
        "formation/src/command/mod.rs",
        "formation-store/src/store.rs",
        "formation-store/src/repository/mod.rs",
        "formation-store/src/contract/mod.rs",
        "formation-store/src/driver/sqlite/schema/mod.rs",
    ] {
        write(&format!("crates/{module}"), "");
    }
    for app in ["grant", "mail", "roster"] {
        write(
            &format!("crates/formation-core/src/app/{app}/mod.rs"),
            "fn exec() { crate::runtime::exec::<App>() }\n",
        );
    }
    for (name, text) in grant {
        write(&format!("crates/formation-core/src/app/grant/{name}"), text);
    }
    run_script(&script)
}

#[test]
fn check_dependency_direction_catches_each_form_of_a_grant_to_mail_import() {
    let forms = [
        ("direct.rs", "use crate::app::mail::read_only;\n"),
        ("grouped.rs", "use crate::app::{mail::SeatStatus};\n"),
        ("nested.rs", "use crate::{app::{mail::SeatStatus}};\n"),
        (
            "multiline.rs",
            "pub(crate) use crate::{\n    app::{\n        duty, mail as post,\n    },\n};\n",
        ),
        ("relative.rs", "use super::{super::{mail::{self}}};\n"),
        ("grouped_glob.rs", "use crate::app::{mail::{*}};\n"),
        ("nested_glob.rs", "use crate::{app::{mail::{*}}};\n"),
        ("relative_glob.rs", "use super::{mail::{*}};\n"),
        ("block_comment.rs", "use crate::app::{/* note */ mail};\n"),
        (
            "nested_block_comment.rs",
            "use crate::{/* note */ app::{mail}};\n",
        ),
        (
            "multiline_block_comment.rs",
            "use crate::app::{\n    /* multi\n       line */\n    mail\n};\n",
        ),
        (
            "nested_block_comment_in_comment.rs",
            "use crate::app::{/* outer /* inner */ still */ mail};\n",
        ),
        (
            "line_comment_in_block_comment.rs",
            "use crate::app::{/* // */ mail};\n",
        ),
        (
            "block_comment_before_glob.rs",
            "use crate::app::{mail::{/* note */ *}};\n",
        ),
        (
            "after_string_comment_marker.rs",
            "const S: &str = \"/*\";\nuse crate::app::{mail};\n",
        ),
        (
            "after_raw_string_comment_marker.rs",
            "const S: &str = r#\"/*\"#;\nuse crate::app::{mail};\n",
        ),
        (
            "after_char_quote.rs",
            "const C: char = '\"';\nconst S: &str = \"/*\";\nuse crate::app::{mail};\n",
        ),
        (
            "after_escaped_char_quote_block_marker.rs",
            "const C: char = '\\\"';\nconst S: &str = \"/*\";\nuse crate::app::{mail};\n",
        ),
        (
            "after_escaped_byte_quote_block_marker.rs",
            "const B: u8 = b'\\\"';\nconst S: &str = \"/*\";\nuse crate::app::{mail};\n",
        ),
        (
            "after_escaped_char_quote_slashes.rs",
            "const C: char = '\\\"';\nconst URL: &str = \"https://example.com\"; use crate::app::{mail};\n",
        ),
        (
            "after_escaped_byte_quote_slashes.rs",
            "const B: u8 = b'\\\"';\nconst URL: &str = \"https://example.com\"; use crate::app::{mail};\n",
        ),
        (
            "after_escaped_char_quote_block_comment.rs",
            "const C: char = '\\\"';\nuse crate::app::{/* note */ mail};\n",
        ),
        (
            "after_escaped_byte_quote_block_comment.rs",
            "const B: u8 = b'\\\"';\nuse crate::app::{/* note */ mail};\n",
        ),
    ];

    let out = dependency_direction_over_grant(&forms);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("grant must not import mail"), "{stderr}");
    for (name, _) in forms {
        assert!(
            stderr.contains(&format!("app/grant/{name}:")),
            "{name} was accepted: {stderr}"
        );
    }
}

#[test]
fn check_dependency_direction_accepts_the_grant_runtime_legacy_refusal() {
    let out = dependency_direction_over_grant(&[
        ("plain.rs", "use crate::runtime::legacy_read_only;\n"),
        // Neither a longer module name nor a rename to `mail` is the mail app.
        (
            "nested.rs",
            "use crate::{\n    app::mail_log,\n    runtime::{legacy_read_only as mail},\n};\n",
        ),
        (
            "glob_and_comment.rs",
            "use crate::{\n    /* note */\n    runtime::{*},\n};\n\
             /* use crate::app::{mail}; */\n\
             use crate::runtime::{legacy_read_only /* as mail */};\n",
        ),
        (
            "escaped_char_quote_allowed.rs",
            "const C: char = '\\\"';\nconst S: &str = \"/*\";\nuse crate::runtime::{legacy_read_only};\n",
        ),
        (
            "escaped_byte_quote_allowed.rs",
            "const B: u8 = b'\\\"';\nconst URL: &str = \"https://example.com\"; use crate::runtime::{legacy_read_only};\n",
        ),
        (
            "escaped_char_quote_import_text.rs",
            "const C: char = '\\\"';\nconst S: &str = \"use crate::app::{mail};\";\n",
        ),
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn check_dependency_direction_leaves_clippys_file_and_environment_bans_to_clippy() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let script = copy_script("check-dependency-direction.sh", root);

    // Clippy states these; a duplicate grep here would be a second, disagreeing rule.
    let core = root.join("crates/formation-core/src");
    fs::create_dir_all(&core).unwrap();
    fs::write(
        core.join("lib.rs"),
        "use std::{env, fs};\npub fn f() { let _ = env::var(\"X\"); let _ = fs::read(\"y\"); }\n",
    )
    .unwrap();

    let out = run_script(&script);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !stderr.contains("crates/formation-core/src/lib.rs"),
        "{stderr}"
    );
}

#[test]
fn check_terminal_guard_keeps_the_color_and_format_variables_in_the_output_layer() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let script = copy_script("check-terminal-guard.sh", root);

    let output = root.join("crates/formation/src/output");
    fs::create_dir_all(&output).unwrap();
    fs::write(
        output.join("mod.rs"),
        "pub const COLOR: &str = \"NO_COLOR\";\n",
    )
    .unwrap();
    let out = run_script(&script);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let command = root.join("crates/formation/src/command");
    fs::create_dir_all(&command).unwrap();
    fs::write(
        command.join("mod.rs"),
        "pub const COLOR: &str = \"NO_COLOR\";\n",
    )
    .unwrap();
    let out = run_script(&script);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("crates/formation/src/command/mod.rs"),
        "{stderr}"
    );
}

/// Runs `scripts/check-architecture-map.sh` over a throwaway workspace whose only crate is `demo`.
/// `targets` is appended to the crate manifest, `files` are written under the workspace root and
/// non-empty `architecture` becomes `docs/architecture/demo.md` (with a default `ARCHITECTURE.md`
/// unless `files` provides one).
fn architecture_map_over(
    targets: &str,
    files: &[(&str, &str)],
    architecture: &str,
) -> std::process::Output {
    architecture_map_importing(&[], targets, files, architecture)
}

/// Like [`architecture_map_over`], and `demo` also depends on one empty local crate per name in
/// `deps`. The stubs sit beside the workspace so that they are not workspace members.
fn architecture_map_importing(
    deps: &[&str],
    targets: &str,
    files: &[(&str, &str)],
    architecture: &str,
) -> std::process::Output {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("workspace");
    let script = copy_script("check-architecture-map.sh", &root);
    fs::write(
        root.join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/demo\"]\nresolver = \"2\"\n",
    )
    .unwrap();
    // The script runs `cargo metadata --locked`, which needs a lockfile that matches the manifests.
    let mut lock =
        String::from("version = 4\n\n[[package]]\nname = \"demo\"\nversion = \"0.1.0\"\n");
    let mut dependencies = String::new();
    if !deps.is_empty() {
        lock.push_str("dependencies = [\n");
        dependencies.push_str("\n[dependencies]\n");
        for dep in deps {
            lock.push_str(&format!(" \"{dep}\",\n"));
            dependencies.push_str(&format!("{dep} = {{ path = \"../../../deps/{dep}\" }}\n"));
        }
        lock.push_str("]\n");
    }
    for dep in deps {
        lock.push_str(&format!(
            "\n[[package]]\nname = \"{dep}\"\nversion = \"0.1.0\"\n"
        ));
        let stub = dir.path().join("deps").join(dep);
        fs::create_dir_all(stub.join("src")).unwrap();
        fs::write(
            stub.join("Cargo.toml"),
            format!("[package]\nname = \"{dep}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n"),
        )
        .unwrap();
        fs::write(stub.join("src/lib.rs"), "").unwrap();
    }
    fs::write(root.join("Cargo.lock"), lock).unwrap();
    fs::create_dir_all(root.join("crates/demo")).unwrap();
    fs::write(
        root.join("crates/demo/Cargo.toml"),
        format!(
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n{targets}\n{dependencies}"
        ),
    )
    .unwrap();
    for (name, text) in files {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    if !files.iter().any(|(name, _)| *name == "ARCHITECTURE.md") {
        fs::write(
            root.join("ARCHITECTURE.md"),
            "# Architecture\n\n- [demo](docs/architecture/demo.md)\n",
        )
        .unwrap();
    }
    if !architecture.is_empty() {
        let page = root.join("docs/architecture/demo.md");
        fs::create_dir_all(page.parent().unwrap()).unwrap();
        fs::write(page, architecture).unwrap();
    }
    run_script(&script)
}

#[test]
fn check_architecture_map_rejects_a_stale_path_that_only_suffixes_a_real_file() {
    // `store.rs` is a character suffix of `room_store.rs`, not one of its path segments.
    let out = architecture_map_over(
        "",
        &[
            ("crates/demo/src/lib.rs", "//! The demo crate.\n"),
            ("crates/demo/src/room_store.rs", "//! The room store.\n"),
        ],
        "## `demo` - demo crate\n\nSee `room_store.rs` and the stale `store.rs`.\n",
    );
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("crate 'demo' documents path `store.rs` which does not exist"),
        "{stderr}"
    );
}

#[test]
fn check_architecture_map_accepts_documented_paths_on_a_path_segment_boundary() {
    let out = architecture_map_over(
        "",
        &[
            ("crates/demo/src/lib.rs", "//! The demo crate.\n"),
            ("crates/demo/src/room_store.rs", "//! The room store.\n"),
        ],
        "## `demo` - demo crate\n\nSee `room_store.rs` and `demo/src/room_store.rs`.\n",
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn check_architecture_map_excludes_a_custom_bin_root_from_top_level_modules() {
    let out = architecture_map_over(
        "[[bin]]\nname = \"helper\"\npath = \"src/custom_bin.rs\"\n",
        &[
            ("crates/demo/src/lib.rs", "//! The demo crate.\n"),
            (
                "crates/demo/src/custom_bin.rs",
                "//! A custom bin root.\nfn main() {}\n",
            ),
        ],
        "## `demo` - demo crate\n\nNo modules yet.\n",
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn check_architecture_map_still_requires_a_doc_comment_on_a_custom_bin_root() {
    let out = architecture_map_over(
        "[[bin]]\nname = \"helper\"\npath = \"src/custom_bin.rs\"\n",
        &[
            ("crates/demo/src/lib.rs", "//! The demo crate.\n"),
            ("crates/demo/src/custom_bin.rs", "fn main() {}\n"),
        ],
        "## `demo` - demo crate\n\nNo modules yet.\n",
    );
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("crates/demo/src/custom_bin.rs lacks a first-line `//!` doc comment"),
        "{stderr}"
    );
}

#[test]
fn check_architecture_map_keeps_a_src_module_named_like_a_bin_target_outside_src() {
    let files = [
        (
            "crates/demo/src/lib.rs",
            "//! The demo crate.\nmod worker;\n",
        ),
        ("crates/demo/src/worker.rs", "//! The library worker.\n"),
        (
            "crates/demo/tools/worker.rs",
            "//! The worker tool.\nfn main() {}\n",
        ),
    ];
    let targets = "[[bin]]\nname = \"worker-tool\"\npath = \"tools/worker.rs\"\n";
    let out = architecture_map_over(
        targets,
        &files,
        "## `demo` - demo crate\n\nNo modules yet.\n",
    );
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(
            "crate 'demo' top-level module 'worker' is missing from \
             docs/architecture/demo.md"
        ),
        "{stderr}"
    );
    let out = architecture_map_over(
        targets,
        &files,
        "## `demo` - demo crate\n\nThe library worker lives in `worker.rs`.\n",
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// A `demo` crate whose units import crates in production code. Each unit's comment repeats its
/// sentence from [`import_map`] and the crate root names every crate.
fn import_files() -> Vec<(&'static str, &'static str)> {
    vec![
        (
            "crates/demo/src/lib.rs",
            "//! demo owns the demo and may import serde, serde_json, thiserror, time and \
             tracing.\nmod app;\nmod composition;\nmod error;\nmod repository;\n",
        ),
        (
            "crates/demo/src/app/mod.rs",
            "//! Owns the app and may import composition, time and tracing.\n\
             use time::Duration;\nfn run(_: Duration) { tracing::info!(\"run\"); }\n",
        ),
        (
            "crates/demo/src/composition.rs",
            "//! Owns composition and may import serde_json.\n\
             fn load() { let _ = serde_json::Value::Null; }\n",
        ),
        (
            "crates/demo/src/error.rs",
            "//! Owns errors and may import thiserror and serde_json.\n\
             #[derive(Debug, thiserror::Error)]\nenum Failure {\n    #[error(\"encode\")]\n    \
             Encode(#[from] serde_json::Error),\n}\n",
        ),
        (
            "crates/demo/src/repository/mod.rs",
            "//! Owns repositories and may import serde and time.\n\
             use serde::Serialize;\nfn at(_: time::Duration) {}\n",
        ),
    ]
}

/// The architecture map of [`import_files`] with the given sentence tails for `app/` and the
/// other units, each written after the unit's `may import`.
fn import_map(app: &str, composition: &str, error: &str, repository: &str) -> String {
    format!(
        "## `demo` - demo crate\n\n\
         `demo` owns the demo and may import `serde`, `serde_json`, `thiserror`, `time` and \
         `tracing`.\n\n\
         | Unit | Ownership and allowed imports |\n| --- | --- |\n\
         | `app/` | Owns the app and may import {app}. |\n\
         | `composition.rs` | Owns composition and may import {composition}. |\n\
         | `error.rs` | Owns errors and may import {error}. |\n\
         | `repository/` | Owns repositories and may import {repository}. |\n"
    )
}

#[test]
fn check_architecture_map_rejects_a_unit_that_imports_a_crate_its_sentence_omits() {
    let map = import_map("`composition`", "`thiserror`", "`thiserror`", "`serde`");
    let out = architecture_map_importing(&IMPORT_DEPS, "", &import_files(), &map);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    for expected in [
        "unit 'app' imports `time` in",
        "unit 'app' imports `tracing` in",
        "unit 'composition' imports `serde_json` in",
        "unit 'error' imports `serde_json` in",
        "unit 'repository' imports `time` in",
    ] {
        assert!(stderr.contains(expected), "{expected}: {stderr}");
    }
}

#[test]
fn check_architecture_map_accepts_units_whose_sentences_name_every_import() {
    let map = import_map(
        "`composition`, `time` and `tracing`",
        "`serde_json`",
        "`thiserror` and `serde_json`",
        "`serde` and `time`",
    );
    let out = architecture_map_importing(&IMPORT_DEPS, "", &import_files(), &map);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn check_architecture_map_rejects_a_comment_that_differs_from_its_sentence() {
    let map = import_map(
        "`composition`, `tracing` and `time`",
        "`serde_json`",
        "`thiserror` and `serde_json`",
        "`serde` and `time`",
    );
    let out = architecture_map_importing(&IMPORT_DEPS, "", &import_files(), &map);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(
            "crates/demo/src/app/mod.rs first-line `//!` comment differs from the \
             docs/architecture/demo.md sentence of crate 'demo' unit 'app'"
        ),
        "{stderr}"
    );
}

#[test]
fn check_architecture_map_rejects_a_unit_that_imports_a_unit_its_sentence_omits() {
    let map = "## `demo` - demo crate\n\n\
               | Unit | Ownership and allowed imports |\n| --- | --- |\n\
               | `driver/` | Owns the driver and may import nothing. |\n\
               | `store.rs` | Owns the store and may import `driver`. |\n";
    // Each row is what `driver/` adds below its comment, and whether that reaches `store`.
    for (body, rejected) in [
        ("use crate::store::Store;\n", true),
        (
            "use crate::{\n    store::{self, Store as Other},\n};\n",
            true,
        ),
        ("fn open(_: crate::store::Store) {}\n", true),
        ("fn open(_: super::store::Store) {}\n", true),
        // The crate root takes `Store` from `store`.
        ("use crate::Store;\n", true),
        ("#[cfg(test)]\nuse crate::store::Store;\n", false),
        ("// crate::store::Store is only mentioned here.\n", false),
    ] {
        let driver = format!("//! Owns the driver and may import nothing.\n{body}");
        let out = architecture_map_over(
            "",
            &[
                (
                    "crates/demo/src/lib.rs",
                    "//! The demo crate.\nmod driver;\nmod store;\npub use store::Store;\n",
                ),
                ("crates/demo/src/driver/mod.rs", &driver),
                (
                    "crates/demo/src/store.rs",
                    "//! Owns the store and may import driver.\nuse crate::driver;\n\
                     pub struct Store;\n",
                ),
            ],
            map,
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.success(), !rejected, "{body}: {stderr}");
        assert_eq!(
            stderr.contains("unit 'driver' imports unit `store` in"),
            rejected,
            "{body}: {stderr}"
        );
    }
}

#[test]
fn check_architecture_map_ignores_std_time_comments_and_test_only_imports() {
    let files = [
        (
            "crates/demo/src/lib.rs",
            "//! demo owns the demo and may import nothing.\nmod app;\n",
        ),
        (
            "crates/demo/src/app/mod.rs",
            "//! Owns the app and may import nothing.\n\
             // time::Duration is only mentioned here.\n\
             use std::{io, time::Duration};\n\
             fn run(_: Duration) { let _ = std::time::Instant::now(); }\n\
             #[cfg(test)]\nmod tests {\n    use serde_json::Value;\n    fn v(_: Value) {}\n}\n",
        ),
    ];
    let map = "## `demo` - demo crate\n\n\
               `demo` owns the demo and may import nothing.\n\n\
               | Unit | Ownership and allowed imports |\n| --- | --- |\n\
               | `app/` | Owns the app and may import nothing. |\n";
    let out = architecture_map_importing(&["serde_json", "time"], "", &files, map);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn check_architecture_map_rejects_missing_crate_page_and_missing_root_link() {
    let files = [("crates/demo/src/lib.rs", "//! The demo crate.\n")];
    let out = architecture_map_over("", &files, "");
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("crate 'demo' has no architecture page at docs/architecture/demo.md"),
        "{stderr}"
    );

    let files_without_link = [
        ("crates/demo/src/lib.rs", "//! The demo crate.\n"),
        ("ARCHITECTURE.md", "# Architecture\n\nNo component links.\n"),
    ];
    let out = architecture_map_over("", &files_without_link, "# demo\n\nNo modules.\n");
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(
            "ARCHITECTURE.md does not link `docs/architecture/demo.md` for \
             crate 'demo'"
        ),
        "{stderr}"
    );
}

#[test]
fn check_architecture_map_rejects_stale_paths_in_overview_and_readme() {
    let files = [
        ("crates/demo/src/lib.rs", "//! The demo crate.\n"),
        (
            "ARCHITECTURE.md",
            "# Architecture\n\n- [demo](docs/architecture/demo.md)\nSee `missing/file.rs`.\n",
        ),
        (
            "docs/architecture/README.md",
            "# Overview\n\n- [demo](demo.md)\nSee `stale.rs`.\n",
        ),
    ];
    let out = architecture_map_over("", &files, "# demo\n\nNo modules.\n");
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("ARCHITECTURE.md documents path `missing/file.rs` which does not exist"),
        "{stderr}"
    );
    assert!(
        stderr
            .contains("docs/architecture/README.md documents path `stale.rs` which does not exist"),
        "{stderr}"
    );
}

#[test]
fn check_architecture_map_requires_readme_linking_every_crate_when_multiple_exist() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("workspace");
    let script = copy_script("check-architecture-map.sh", &root);
    fs::write(
        root.join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/alpha\", \"crates/beta\"]\nresolver = \"2\"\n",
    )
    .unwrap();
    fs::write(
        root.join("Cargo.lock"),
        "version = 4\n\n[[package]]\nname = \"alpha\"\nversion = \"0.1.0\"\n\n\
         [[package]]\nname = \"beta\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    for name in ["alpha", "beta"] {
        let crate_dir = root.join("crates").join(name);
        fs::create_dir_all(crate_dir.join("src")).unwrap();
        fs::write(
            crate_dir.join("Cargo.toml"),
            format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n"),
        )
        .unwrap();
        fs::write(crate_dir.join("src/lib.rs"), format!("//! {name} crate.\n")).unwrap();
        let page = root.join(format!("docs/architecture/{name}.md"));
        fs::create_dir_all(page.parent().unwrap()).unwrap();
        fs::write(page, format!("# {name}\n")).unwrap();
    }
    fs::write(
        root.join("ARCHITECTURE.md"),
        "# Architecture\n\n- [alpha](docs/architecture/alpha.md)\n\
         - [beta](docs/architecture/beta.md)\n",
    )
    .unwrap();

    let out = run_script(&script);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("docs/architecture/README.md is missing"),
        "{stderr}"
    );

    fs::write(
        root.join("docs/architecture/README.md"),
        "# Overview\n\n- [alpha](alpha.md)\n",
    )
    .unwrap();
    let out = run_script(&script);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("docs/architecture/README.md does not link `beta.md` for crate 'beta'"),
        "{stderr}"
    );

    fs::write(
        root.join("docs/architecture/README.md"),
        "# Overview\n\n- [alpha](alpha.md)\n- [beta](beta.md)\n",
    )
    .unwrap();
    let out = run_script(&script);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// Runs `cargo clippy` over a throwaway library whose only configuration is this repository's
/// `clippy.toml` and the print-macro denials of its workspace lint table.
fn clippy_over(files: &[(&str, &str)]) -> std::process::Output {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::copy(repo_root().join("clippy.toml"), root.join("clippy.toml")).unwrap();
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.0.0\"\nedition = \"2024\"\n\n\
         [lints.clippy]\nprint_stdout = \"deny\"\nprint_stderr = \"deny\"\n",
    )
    .unwrap();
    for (name, text) in files {
        let path = root.join("src").join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
        .args(["clippy", "--offline", "--quiet", "--", "-D", "warnings"])
        .current_dir(root)
        .output()
        .unwrap()
}

#[test]
fn clippy_rejects_a_stream_file_or_environment_access_outside_the_output_layer() {
    let out = clippy_over(&[
        ("lib.rs", "pub mod output;\npub mod report;\n"),
        ("output/mod.rs", "//! The output layer.\n"),
        (
            "report.rs",
            r#"use std::io::{self, IsTerminal, Write};

pub fn report() {
    let _ = writeln!(io::stdout().lock(), "result");
    let _ = writeln!(std::io::stderr(), "diagnostic");
    let _ = io::stdin().is_terminal();
    let _ = std::fs::read_to_string("record");
    let _ = std::env::var("HOME");
    println!("direct");
}
"#,
        ),
    ]);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    for expected in [
        "std::io::stdout",
        "std::io::stderr",
        "std::io::IsTerminal::is_terminal",
        "std::fs::read_to_string",
        "std::env::var",
        "print_stdout",
    ] {
        assert!(stderr.contains(expected), "no {expected} in: {stderr}");
    }
}

#[test]
fn clippy_accepts_streams_in_the_output_layer_and_its_log_subscriber() {
    let out = clippy_over(&[
        ("lib.rs", "pub mod output;\n"),
        (
            "output/mod.rs",
            r#"//! The output layer.
#![expect(
    clippy::disallowed_methods,
    reason = "the one output layer owns the standard streams"
)]

pub mod logging;

use std::io::{self, IsTerminal, Write};

pub fn render() -> bool {
    let _ = writeln!(io::stdout().lock(), "result");
    let _ = writeln!(io::stderr().lock(), "diagnostic");
    io::stdout().is_terminal()
}
"#,
        ),
        (
            "output/logging.rs",
            "pub fn writer() -> fn() -> std::io::Stderr {\n    std::io::stderr\n}\n",
        ),
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn clippy_fails_an_exemption_the_module_no_longer_uses() {
    let out = clippy_over(&[
        ("lib.rs", "pub mod output;\n"),
        (
            "output/mod.rs",
            r#"#![expect(
    clippy::disallowed_methods,
    reason = "the one output layer owns the standard streams"
)]

pub fn render() {}
"#,
        ),
    ]);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("unfulfilled"), "{stderr}");
}

#[test]
fn attention_read_formats_items_and_reports_a_failed_read_in_one_line() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    fs::create_dir_all(&bin).unwrap();
    let mode_file = dir.path().join("mode");
    fs::write(&mode_file, "ok").unwrap();

    let orbit = bin.join("orbit");
    let mode_display = mode_file.display();
    let fixture = format!(
        r#"#!/usr/bin/env python3
import json
import sys
from pathlib import Path

mode = Path("{mode_display}").read_text().strip()
flipped = mode == "flipped"
if mode == "fail":
    sys.stderr.write("owner unreachable\nsecond diagnostic line\n")
    sys.exit(1)

args = sys.argv[1:]
assert args[:5] == ["--workspace", "hm_host/ws_demo", "tool", "run", "orbit.attention"], args
assert args[5] == "--input", args
query = json.loads(args[6])

if query.get("severity") == "critical":
    items = [
        {{
            "id": "att_review_1",
            "fingerprint": "fp_crit_1",
            "kind": "review_waiting",
            "severity": "critical",
            "refs": {{"task_id": "TASK-7"}},
            "reason": "critical\u202ereview\u001bwaiting",
            "next": {{"command": "orbit task\u2066 show TASK-7"}},
        }},
    ]
else:
    items = [
        {{
            "id": "att_warn_1",
            "fingerprint": "fp_med_2" if flipped else "fp_med_1",
            "kind": "pilot_warning",
            "severity": "medium",
            "refs": {{"task_id": "TASK-12"}},
            "reason": "another reason" if flipped else "criterion lacks an observable check",
            "next": {{"command": "orbit --workspace ws_demo task repilot TASK-12"}},
        }},
        {{
            "id": "att_ci_1",
            "fingerprint": "fp_high_2" if flipped else "fp_high_1",
            "kind": "ci_red",
            "severity": "critical" if flipped else "high",
            "refs": {{"run_id": "98765"}},
            "reason": "ci failure with a very long reason " + ("x" * 120),
            "next": {{"command": "orbit tool run github.run.view --input '{{\"run\":\"98765\"}}'"}},
        }},
    ]

print(json.dumps({{"items": items}}))
"#
    );
    fs::write(&orbit, fixture).unwrap();
    fs::set_permissions(&orbit, fs::Permissions::from_mode(0o755)).unwrap();

    let path_env = match std::env::var_os("PATH") {
        Some(existing) => {
            let mut joined = std::ffi::OsString::from(bin.as_os_str());
            joined.push(":");
            joined.push(existing);
            joined
        }
        None => bin.as_os_str().to_os_string(),
    };
    let script = repo_root().join("plugin/skills/formation/scripts/attention-read.sh");

    let read = || {
        Command::new(&script)
            .arg("hm_host/ws_demo")
            .env("PATH", &path_env)
            .output()
            .unwrap()
    };

    let ok_out = read();
    assert!(
        ok_out.status.success(),
        "{}",
        String::from_utf8_lossy(&ok_out.stderr)
    );
    let stdout = String::from_utf8(ok_out.stdout).unwrap();
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 3, "expected 3 lines, got: {stdout}");
    for line in &lines {
        let (fingerprint, report) = line
            .split_once('\t')
            .unwrap_or_else(|| panic!("expected tab in line: {line}"));
        assert!(!fingerprint.is_empty(), "empty fingerprint in line: {line}");
        let parts: Vec<&str> = report.split(" | ").collect();
        assert_eq!(parts.len(), 5, "expected 5 report parts in line: {line}");
        assert!(parts.iter().all(|part| !part.is_empty()));
        assert!(
            parts[3].chars().count() <= 120,
            "reason exceeded 120 chars: {}",
            parts[3]
        );
    }
    assert_eq!(
        lines[0],
        "att_review_1:critical\treview_waiting | critical | TASK-7 | critical review waiting \
         | orbit task show TASK-7"
    );
    assert!(lines[1].starts_with("att_ci_1:high\tci_red | high | 98765 | "));
    assert!(lines[2].starts_with("att_warn_1:medium\tpilot_warning | medium | TASK-12 | "));

    // Another reason keeps an item's fingerprint; another severity changes it.
    fs::write(&mode_file, "flipped").unwrap();
    let flipped_out = read();
    let flipped = String::from_utf8(flipped_out.stdout).unwrap();
    assert!(flipped.contains("att_warn_1:medium\tpilot_warning | medium | TASK-12 | another"));
    assert!(flipped.contains("att_ci_1:critical\tci_red | critical | "));

    fs::write(&mode_file, "fail").unwrap();
    let fail_out = read();
    assert!(!fail_out.status.success());
    assert!(fail_out.stdout.is_empty());
    let fail_err = String::from_utf8(fail_out.stderr).unwrap();
    assert_eq!(
        fail_err.lines().count(),
        1,
        "expected one stderr line, got: {fail_err}"
    );
    assert!(fail_err.contains("owner unreachable"));
}

fn prepend_path(bin: &Path) -> std::ffi::OsString {
    match std::env::var_os("PATH") {
        Some(existing) => {
            let mut joined = std::ffi::OsString::from(bin.as_os_str());
            joined.push(":");
            joined.push(existing);
            joined
        }
        None => bin.as_os_str().to_os_string(),
    }
}

#[test]
fn attention_read_returns_more_than_20_items_preserving_filters_and_severity_order() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    fs::create_dir_all(&bin).unwrap();
    let queries_file = dir.path().join("queries.jsonl");

    let orbit = bin.join("orbit");
    let fixture = format!(
        r#"#!/usr/bin/env python3
import json
import sys
from pathlib import Path

args = sys.argv[1:]
assert args[:5] == ["--workspace", "hm_host/ws_demo", "tool", "run", "orbit.attention"], args
assert args[5] == "--input", args
query = json.loads(args[6])
with Path("{queries}").open("a") as fh:
    fh.write(json.dumps(query) + "\n")

if query.get("severity") == "critical":
    items = [
        {{
            "id": "att_crit_1",
            "fingerprint": "fp_crit_1",
            "kind": "friction_untriaged",
            "severity": "critical",
            "refs": {{"friction_id": "F-7"}},
            "reason": "critical friction waiting triage",
            "next": {{"command": "orbit friction list"}},
        }},
        {{
            "id": "att_crit_2",
            "fingerprint": "fp_crit_2",
            "kind": "review_waiting",
            "severity": "critical",
            "refs": {{"task_id": "TASK-99"}},
            "reason": "critical review waiting",
            "next": {{"command": "orbit task show TASK-99"}},
        }},
        {{
            "id": "att_03",
            "fingerprint": "fp_item_03",
            "kind": "notice_open",
            "severity": "critical",
            "refs": {{"notice_id": "N-1"}},
            "reason": "duplicate item should be deduplicated",
            "next": {{"command": "orbit notice list"}},
        }},
    ]
else:
    severities = ["low", "medium", "high", "critical"]
    items = []
    for idx in range(1, 26):
        sev = severities[idx % len(severities)]
        items.append({{
            "id": f"att_{{idx:02d}}",
            "fingerprint": f"fp_item_{{idx:02d}}",
            "kind": "blocked",
            "severity": sev,
            "refs": {{"task_id": f"TASK-{{idx:02d}}"}},
            "reason": f"item {{idx:02d}} waiting",
            "next": {{"command": f"orbit task show TASK-{{idx:02d}}"}},
        }})

print(json.dumps({{
    "items": items,
    "counts": {{
        "matching": len(items),
        "returned": len(items),
        "truncated": False,
    }},
    "degraded": [],
}}))
"#,
        queries = queries_file.display(),
    );
    fs::write(&orbit, fixture).unwrap();
    fs::set_permissions(&orbit, fs::Permissions::from_mode(0o755)).unwrap();

    let script = repo_root().join("plugin/skills/formation/scripts/attention-read.sh");
    let out = Command::new(&script)
        .arg("hm_host/ws_demo")
        .env("PATH", prepend_path(&bin))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let queries: Vec<serde_json::Value> = fs::read_to_string(&queries_file)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(queries.len(), 2);
    assert_eq!(queries[0]["limit"], 500);
    assert_eq!(queries[0]["host"], serde_json::json!(["hm_host"]));
    assert_eq!(
        queries[0]["exclude_kind"],
        serde_json::json!([
            "friction_untriaged",
            "notice_open",
            "review_waiting",
            "run_failed",
            "run_stuck",
            "claim_stale",
            "host_unhealthy",
            "delivery_stale_base",
        ])
    );
    assert_eq!(queries[1]["limit"], 500);
    assert_eq!(queries[1]["host"], serde_json::json!(["hm_host"]));
    assert_eq!(queries[1]["severity"], "critical");
    assert_eq!(
        queries[1]["kind"],
        serde_json::json!(["friction_untriaged", "notice_open", "review_waiting"])
    );

    let stdout = String::from_utf8(out.stdout).unwrap();
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 27, "expected 25 + 2 unique items: {stdout}");

    let rank = |sev: &str| match sev {
        "critical" => 0,
        "high" => 1,
        "medium" => 2,
        "low" => 3,
        other => panic!("unexpected severity {other}"),
    };
    let severities: Vec<u8> = lines
        .iter()
        .map(|line| {
            let (_, body) = line.split_once('\t').unwrap();
            let parts: Vec<&str> = body.split(" | ").collect();
            assert_eq!(parts.len(), 5);
            rank(parts[1])
        })
        .collect();
    assert!(
        severities.windows(2).all(|pair| pair[0] <= pair[1]),
        "items not sorted by severity: {severities:?}"
    );
}

#[test]
fn attention_read_rejects_partial_or_truncated_snapshots_and_preserves_watch_state() {
    let temp = cw_testkit::TempRoot::new("FORMATION").unwrap();
    let bin = temp.path().join("bin");
    fs::create_dir_all(&bin).unwrap();
    let mode_file = temp.path().join("mode");
    let orbit = bin.join("orbit");
    let fixture = format!(
        r#"#!/usr/bin/env python3
import json
import sys
from pathlib import Path

mode = Path("{mode}").read_text().strip()
args = sys.argv[1:]
query = json.loads(args[6])
is_crit = query.get("severity") == "critical"

if mode == "owner_unreachable":
    print(json.dumps({{
        "items": [],
        "counts": {{"matching": 0, "returned": 0, "truncated": False}},
        "degraded": [{{
            "scope": "host:hm_host",
            "kind": "host_unhealthy",
            "code": "unreachable_destination",
            "message": "owner host did not answer",
        }}],
    }}))
    sys.exit(0)
if mode == "malformed_counts":
    print(json.dumps({{"items": [], "counts": "none", "degraded": []}}))
    sys.exit(0)

def make_items(count):
    return [
        {{
            "id": f"att_{{idx:02d}}",
            "fingerprint": f"fp_item_{{idx:02d}}",
            "kind": "blocked",
            "severity": "high",
            "refs": {{"task_id": f"TASK-{{idx:02d}}"}},
            "reason": f"blocked item {{idx:02d}}",
            "next": {{"command": f"orbit task show TASK-{{idx:02d}}"}},
        }}
        for idx in range(1, count + 1)
    ]

def ci_item(suffix):
    return {{
        "fingerprint": f"fp_ci_{{suffix}}",
        "kind": "ci_red",
        "severity": "high",
        "reason": f"failed run {{suffix}}",
    }}

def snapshot(items, degraded=(), truncated=False):
    print(json.dumps({{
        "items": items,
        "counts": {{
            "matching": len(items),
            "returned": len(items),
            "truncated": truncated,
        }},
        "degraded": list(degraded),
    }}))

ci_outage = {{
    "scope": "workspace:ws_demo",
    "kind": "ci_red",
    "code": "source_unavailable",
    "message": "CI provider timed out",
}}


if is_crit:
    if mode == "degraded_crit":
        print(json.dumps({{
            "items": [],
            "counts": {{"matching": 0, "returned": 0, "truncated": False}},
            "degraded": [{{
                "scope": "host:build-box",
                "kind": "host_unhealthy",
                "code": "unreachable",
                "message": "host unreachable",
            }}],
        }}))
    elif mode == "malformed_crit_partial":
        print(json.dumps({{
            "items": [],
            "counts": {{"matching": "12", "returned": "0", "truncated": False}},
            "degraded": [],
        }}))
    elif mode == "missing_crit_partial":
        print(json.dumps({{"items": [], "degraded": []}}))
    elif mode == "truncated_crit":
        print(json.dumps({{
            "items": [],
            "counts": {{"matching": 2, "returned": 0, "truncated": True}},
            "degraded": [],
        }}))
    else:
        print(json.dumps({{
            "items": [],
            "counts": {{"matching": 0, "returned": 0, "truncated": False}},
            "degraded": [],
        }}))
    sys.exit(0)

if mode in ("degraded_crit", "truncated_crit"):
    # Only the critical read fails in these modes; the fast read must succeed first.
    print(json.dumps({{
        "items": [],
        "counts": {{"matching": 0, "returned": 0, "truncated": False}},
        "degraded": [],
    }}))
elif mode == "complete_25":
    items = make_items(25)
    print(json.dumps({{
        "items": items,
        "counts": {{"matching": 25, "returned": 25, "truncated": False}},
        "degraded": [],
    }}))
elif mode == "complete_24":
    items = make_items(24)
    print(json.dumps({{
        "items": items,
        "counts": {{"matching": 24, "returned": 24, "truncated": False}},
        "degraded": [],
    }}))
elif mode == "truncated_flag":
    items = make_items(10)
    print(json.dumps({{
        "items": items,
        "counts": {{"matching": 25, "returned": 10, "truncated": True}},
        "degraded": [],
    }}))
elif mode == "matching_gt_returned":
    items = make_items(10)
    print(json.dumps({{
        "items": items,
        "counts": {{"matching": 25, "returned": 10, "truncated": False}},
        "degraded": [],
    }}))
elif mode == "returned_mismatch":
    items = make_items(2)
    print(json.dumps({{
        "items": items,
        "counts": {{"matching": 2, "returned": 3, "truncated": False}},
        "degraded": [],
    }}))
elif mode == "complete_seed_ci":
    snapshot([*make_items(25), ci_item("old")])
elif mode == "recovered_ci":
    snapshot([*make_items(26), ci_item("old"), ci_item("new")])
elif mode in ("partial_ci", "malformed_crit_partial", "missing_crit_partial"):
    snapshot([make_items(26)[-1], ci_item("old")], [ci_outage])
elif mode == "ci_only_empty":
    snapshot([], [ci_outage])
elif mode == "ci_with_truncation":
    snapshot(make_items(1), [ci_outage], truncated=True)
elif mode == "ci_and_owner_degraded":
    snapshot(make_items(1), [ci_outage, {{
        "kind": "host_unhealthy", "code": "unreachable_destination",
    }}])
elif mode == "degraded_fast":
    print(json.dumps({{
        "items": [],
        "counts": {{"matching": 0, "returned": 0, "truncated": False}},
        "degraded": [{{
            "scope": "workspace:ws_demo",
            "kind": "ci_red",
            "code": "capped",
            "message": "per-workspace item cap reached",
        }}],
    }}))
else:
    sys.stderr.write(f"unknown mode {{mode}}\n")
    sys.exit(2)
"#,
        mode = mode_file.display(),
    );
    fs::write(&orbit, fixture).unwrap();
    fs::set_permissions(&orbit, fs::Permissions::from_mode(0o755)).unwrap();

    let path_env = prepend_path(&bin);
    let script = repo_root().join("plugin/skills/formation/scripts/attention-read.sh");

    for (mode, expected) in [
        ("truncated_flag", "truncated"),
        ("matching_gt_returned", "truncated"),
        ("returned_mismatch", "incomplete"),
        ("degraded_fast", "degraded"),
        ("degraded_crit", "degraded"),
        ("truncated_crit", "truncated"),
        ("owner_unreachable", "host_unhealthy"),
        ("malformed_counts", "unexpected counts"),
        ("ci_only_empty", "incomplete CI"),
        ("ci_with_truncation", "truncated"),
        ("ci_and_owner_degraded", "host_unhealthy"),
        ("malformed_crit_partial", "unexpected counts"),
        ("missing_crit_partial", "missing counts"),
    ] {
        fs::write(&mode_file, mode).unwrap();
        let out = Command::new(&script)
            .arg("hm_host/ws_demo")
            .env("PATH", &path_env)
            .output()
            .unwrap();
        assert!(!out.status.success(), "{mode} unexpectedly succeeded");
        assert!(out.stdout.is_empty(), "{mode} wrote stdout");
        let stderr = String::from_utf8(out.stderr).unwrap();
        assert_eq!(stderr.lines().count(), 1, "{mode}: {stderr}");
        assert!(stderr.contains(expected), "{mode}: {stderr}");
    }

    // End-to-end: truncated/degraded responses must not mark unlisted items cleared.
    support::bare_group::open(&temp.home().join(".formation"), "trial");
    let formation = || {
        let mut command = temp.command(env!("CARGO_BIN_EXE_formation"));
        command
            .env("PATH", &path_env)
            .env("CLAUDE_CODE_SESSION_ID", "sess-sentry");
        command
    };
    let join = formation()
        .args(["mail", "join", "sentry", "--group", "trial"])
        .output()
        .unwrap();
    assert!(join.status.success());

    fs::write(&mode_file, "partial_ci").unwrap();
    let mut run_partial = Command::new(&script);
    run_partial.arg("hm_host/ws_demo").env("PATH", &path_env);
    let partial = support::output_with_input(&mut run_partial, temp.path(), b"");
    assert!(partial.status.success(), "{partial:?}");
    let stdout = String::from_utf8(partial.stdout).unwrap();
    let mut lines = stdout.lines();
    assert_eq!(
        lines.next(),
        Some("!formation-watch-partial incomplete CI read: Orbit CI source unavailable")
    );
    assert!(lines.next().unwrap().starts_with("att_26:high\tblocked | "));
    assert_eq!(lines.next(), None);

    let mut check = formation();
    check
        .args(["watch", "check", "--"])
        .arg(&script)
        .arg("hm_host/ws_demo");
    let checked = support::output_with_input(&mut check, temp.path(), b"");
    assert!(checked.status.success(), "{checked:?}");
    let checked: serde_json::Value = serde_json::from_slice(&checked.stdout).unwrap();
    assert_eq!(checked["items"][0]["fingerprint"], "att_26:high");
    assert_eq!(
        checked["warning"],
        "incomplete CI read: Orbit CI source unavailable"
    );

    let probe = format!("attention={} hm_host/ws_demo", script.display());
    let wait_once = || -> serde_json::Value {
        let out = formation()
            .args(["watch", "wait", "--probe", &probe, "--timeout", "0"])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    };

    fs::write(&mode_file, "complete_25").unwrap();
    let first = wait_once();
    assert_eq!(first["items"].as_array().unwrap().len(), 20);
    assert_eq!(first["remaining"], 5);
    let second = wait_once();
    assert_eq!(second["items"].as_array().unwrap().len(), 5);
    assert_eq!(second["remaining"], 0);

    // Two truncated reads, a degraded read and an unreachable owner omit items 11..=25
    // but must fail closed.
    fs::write(&mode_file, "truncated_flag").unwrap();
    let fail_one = wait_once();
    assert_eq!(fail_one["failed"].as_array().unwrap().len(), 1);
    assert_eq!(fail_one["items"], serde_json::json!([]));
    let fail_two = wait_once();
    assert_eq!(fail_two["expired"], true);
    assert_eq!(fail_two["failed"], serde_json::json!([]));

    fs::write(&mode_file, "degraded_fast").unwrap();
    let fail_three = wait_once();
    assert_eq!(fail_three["expired"], true);
    assert_eq!(fail_three["failed"], serde_json::json!([]));

    // An unreachable owner fails closed on the same path and forgets nothing either.
    fs::write(&mode_file, "owner_unreachable").unwrap();
    let fail_four = wait_once();
    assert_eq!(fail_four["expired"], true);
    assert_eq!(fail_four["failed"], serde_json::json!([]));

    // Returning to the complete 25-item snapshot must not re-report any unlisted item.
    fs::write(&mode_file, "complete_25").unwrap();
    let recovered = wait_once();
    assert_eq!(recovered["expired"], true);
    assert_eq!(recovered["items"], serde_json::json!([]));

    // Only two consecutive complete reads omitting item 25 forget item 25.
    fs::write(&mode_file, "complete_24").unwrap();
    assert_eq!(wait_once()["expired"], true);
    assert_eq!(wait_once()["expired"], true);

    fs::write(&mode_file, "complete_25").unwrap();
    let returned = wait_once();
    assert_eq!(returned["expired"], false);
    let items = returned["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["fingerprint"], "att_25:high");

    fs::write(&mode_file, "complete_seed_ci").unwrap();
    let seed = wait_once();
    assert_eq!(seed["items"].as_array().unwrap().len(), 1);
    assert_eq!(seed["items"][0]["fingerprint"], "fp_ci_old");

    // Malformed critical counts must discard the fast rows before handing them over.
    fs::write(&mode_file, "malformed_crit_partial").unwrap();
    let malformed = wait_once();
    assert_eq!(malformed["items"], serde_json::json!([]));
    assert_eq!(malformed["failed"].as_array().unwrap().len(), 1);
    assert!(
        malformed["failed"][0]["error"]
            .as_str()
            .unwrap()
            .contains("unexpected counts")
    );
    fs::write(&mode_file, "complete_seed_ci").unwrap();
    assert_eq!(wait_once()["expired"], true);

    // A partial read delivers a healthy new item and an explicit notice once.
    // Neither repeated partial polls nor the dry run age unseen fingerprints.
    fs::write(&mode_file, "partial_ci").unwrap();
    let partial = wait_once();
    assert_eq!(partial["items"].as_array().unwrap().len(), 1);
    assert_eq!(partial["items"][0]["fingerprint"], "att_26:high");
    assert_eq!(partial["failed"].as_array().unwrap().len(), 1);
    assert_eq!(partial["failed"][0]["error"], checked["warning"]);
    for _ in 0..2 {
        let repeated = wait_once();
        assert_eq!(repeated["expired"], true);
        assert_eq!(repeated["items"], serde_json::json!([]));
        assert_eq!(repeated["failed"], serde_json::json!([]));
    }
    fs::write(&mode_file, "recovered_ci").unwrap();
    let recovered = wait_once();
    assert_eq!(recovered["items"].as_array().unwrap().len(), 1);
    assert_eq!(recovered["items"][0]["fingerprint"], "fp_ci_new");
    assert_eq!(recovered["failed"], serde_json::json!([]));

    // A complete read clears the outage episode, even if the next partial read
    // only contains a healthy item the sentry has already handed over.
    fs::write(&mode_file, "partial_ci").unwrap();
    let failed_again = wait_once();
    assert_eq!(failed_again["items"], serde_json::json!([]));
    assert_eq!(failed_again["failed"][0]["error"], checked["warning"]);
}

fn read_queries(path: &Path) -> Vec<serde_json::Value> {
    fs::read_to_string(path)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[test]
fn attention_read_pins_the_owner_so_an_unrelated_follower_is_never_read() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    fs::create_dir_all(&bin).unwrap();
    let queries_file = dir.path().join("queries.jsonl");

    // Any read without the owner pin fans out to an offline follower and degrades.
    let orbit = bin.join("orbit");
    let fixture = format!(
        r#"#!/usr/bin/env python3
import json
import sys
from pathlib import Path

args = sys.argv[1:]
assert args[:5] == ["--workspace", "hm_host/ws_demo", "tool", "run", "orbit.attention"], args
assert args[5] == "--input", args
query = json.loads(args[6])
with Path("{queries}").open("a") as fh:
    fh.write(json.dumps(query) + "\n")

if query.get("host") != ["hm_host"]:
    print(json.dumps({{
        "items": [],
        "counts": {{"matching": 0, "returned": 0, "truncated": False}},
        "degraded": [{{
            "scope": "host:hm_follower",
            "kind": "host_unhealthy",
            "code": "unreachable_destination",
            "message": "follower did not answer",
        }}],
    }}))
    sys.exit(0)

if query.get("severity") == "critical":
    items = [{{
        "id": "att_review_1",
        "fingerprint": "fp_review_1",
        "kind": "review_waiting",
        "severity": "critical",
        "refs": {{"task_id": "TASK-7"}},
        "reason": "critical review waiting",
        "next": {{"command": "orbit task show TASK-7"}},
    }}]
else:
    items = [{{
        "id": "att_blocked_1",
        "fingerprint": "fp_blocked_1",
        "kind": "blocked",
        "severity": "high",
        "refs": {{"task_id": "TASK-3"}},
        "reason": "waiting on a dependency",
        "next": {{"command": "orbit task show TASK-3"}},
    }}]

print(json.dumps({{
    "items": items,
    "counts": {{"matching": len(items), "returned": len(items), "truncated": False}},
    "degraded": [],
}}))
"#,
        queries = queries_file.display(),
    );
    fs::write(&orbit, fixture).unwrap();
    fs::set_permissions(&orbit, fs::Permissions::from_mode(0o755)).unwrap();

    let script = repo_root().join("plugin/skills/formation/scripts/attention-read.sh");
    let out = Command::new(&script)
        .arg("hm_host/ws_demo")
        .env("PATH", prepend_path(&bin))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8(out.stdout).unwrap();
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 2, "expected the owner's two items: {stdout}");
    assert!(lines[0].starts_with("att_review_1:critical\treview_waiting | critical | TASK-7 | "));
    assert!(lines[1].starts_with("att_blocked_1:high\tblocked | high | TASK-3 | "));

    let queries = read_queries(&queries_file);
    assert_eq!(queries.len(), 2);
    for query in &queries {
        assert_eq!(query["host"], serde_json::json!(["hm_host"]));
    }
    // The fast read names no kind, so every agent-readable kind it does not exclude is read.
    assert!(queries[0].get("kind").is_none());
    assert_eq!(
        queries[0]["exclude_kind"],
        serde_json::json!([
            "friction_untriaged",
            "notice_open",
            "review_waiting",
            "run_failed",
            "run_stuck",
            "claim_stale",
            "host_unhealthy",
            "delivery_stale_base",
        ])
    );
    // The critical read asks for the digest kinds only, never an Operator-only kind.
    assert_eq!(queries[1]["severity"], "critical");
    assert_eq!(
        queries[1]["kind"],
        serde_json::json!(["friction_untriaged", "notice_open", "review_waiting"])
    );
}

#[test]
fn attention_read_keeps_owner_findings_when_orbit_would_degrade_delivery_stale_base() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    fs::create_dir_all(&bin).unwrap();
    let queries_file = dir.path().join("queries.jsonl");

    // Regression fixture: Orbit answers a read that includes the Operator-only
    // `delivery_stale_base` source with a `capability` degradation.
    let orbit = bin.join("orbit");
    let fixture = format!(
        r#"#!/usr/bin/env python3
import json
import sys
from pathlib import Path

OPERATOR_SOURCE = "delivery_stale_base"
args = sys.argv[1:]
assert args[:5] == ["--workspace", "hm_host/ws_demo", "tool", "run", "orbit.attention"], args
assert args[5] == "--input", args
query = json.loads(args[6])
with Path("{queries}").open("a") as fh:
    fh.write(json.dumps(query) + "\n")

if query.get("kind") is None:
    reads_operator_source = OPERATOR_SOURCE not in query.get("exclude_kind", [])
else:
    reads_operator_source = OPERATOR_SOURCE in query["kind"]
if reads_operator_source:
    print(json.dumps({{
        "items": [],
        "counts": {{"matching": 0, "returned": 0, "truncated": False}},
        "degraded": [{{
            "scope": "workspace:ws_demo",
            "kind": OPERATOR_SOURCE,
            "code": "capability",
            "message": "This runtime source requires the Operator capability",
        }}],
    }}))
    sys.exit(0)

if query.get("severity") == "critical":
    items = []
else:
    items = [{{
        "id": "att_blocked_1",
        "fingerprint": "fp_blocked_1",
        "kind": "blocked",
        "severity": "high",
        "refs": {{"task_id": "TASK-3"}},
        "reason": "waiting on a dependency",
        "next": {{"command": "orbit task show TASK-3"}},
    }}]

print(json.dumps({{
    "items": items,
    "counts": {{"matching": len(items), "returned": len(items), "truncated": False}},
    "degraded": [],
}}))
"#,
        queries = queries_file.display(),
    );
    fs::write(&orbit, fixture).unwrap();
    fs::set_permissions(&orbit, fs::Permissions::from_mode(0o755)).unwrap();

    let script = repo_root().join("plugin/skills/formation/scripts/attention-read.sh");
    let out = Command::new(&script)
        .arg("hm_host/ws_demo")
        .env("PATH", prepend_path(&bin))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8(out.stdout).unwrap();
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 1, "expected the owner's finding: {stdout}");
    assert!(
        lines[0].starts_with("att_blocked_1:high\tblocked | high | TASK-3 | "),
        "{stdout}"
    );

    let queries = read_queries(&queries_file);
    assert_eq!(queries.len(), 2);
    for query in &queries {
        assert_eq!(query["host"], serde_json::json!(["hm_host"]));
    }
    assert!(
        queries[0]["exclude_kind"]
            .as_array()
            .unwrap()
            .contains(&serde_json::json!("delivery_stale_base")),
        "fast read must exclude delivery_stale_base: {}",
        queries[0]
    );
    assert_eq!(queries[1]["kind"].as_array().unwrap().len(), 3);
    assert!(
        !queries[1]["kind"]
            .as_array()
            .unwrap()
            .contains(&serde_json::json!("delivery_stale_base")),
        "critical read must not request delivery_stale_base: {}",
        queries[1]
    );

    // The fixture degrades a request that includes the Operator source, so the
    // exclusion above is what keeps the probe's read complete.
    let pre_fix = Command::new(&orbit)
        .args([
            "--workspace",
            "hm_host/ws_demo",
            "tool",
            "run",
            "orbit.attention",
            "--input",
        ])
        .arg(r#"{"host":["hm_host"],"kind":["delivery_stale_base"]}"#)
        .output()
        .unwrap();
    assert!(pre_fix.status.success());
    let degraded: serde_json::Value = serde_json::from_slice(&pre_fix.stdout).unwrap();
    assert_eq!(degraded["degraded"][0]["kind"], "delivery_stale_base");
    assert_eq!(degraded["degraded"][0]["code"], "capability");
}

#[test]
fn attention_read_refuses_a_selector_that_names_no_owner_before_any_read() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    fs::create_dir_all(&bin).unwrap();
    let calls = dir.path().join("calls.log");

    let orbit = bin.join("orbit");
    let fixture = format!(
        r#"#!/usr/bin/env python3
from pathlib import Path

Path("{calls}").write_text("called\n")
"#,
        calls = calls.display(),
    );
    fs::write(&orbit, fixture).unwrap();
    fs::set_permissions(&orbit, fs::Permissions::from_mode(0o755)).unwrap();

    let script = repo_root().join("plugin/skills/formation/scripts/attention-read.sh");
    let out = Command::new(&script)
        .arg("ws_demo")
        .env("PATH", prepend_path(&bin))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert_eq!(stderr.lines().count(), 1, "{stderr}");
    assert!(stderr.contains("host-qualified"), "{stderr}");
    assert!(
        !calls.exists(),
        "orbit was called for a selector with no owner"
    );
}

/// Writes a `gh` stand-in that appends each call's arguments to `$CALLS` and answers the three
/// reads `ci-read.sh` makes: workflows, runs and pull requests.
fn write_ci_read_gh(bin: &Path) {
    let gh = bin.join("gh");
    fs::write(
        &gh,
        r##"#!/usr/bin/env python3
import json, os, sys
with open(os.environ['CALLS'], 'a') as f:
    f.write(json.dumps(sys.argv[1:]) + '\n')
assert '--jq' not in sys.argv
if sys.argv[1] == 'api':
    print(json.dumps({'total_count': 1, 'workflows': [{'id': 70, 'state': 'active'}]}))
elif sys.argv[1] == 'run':
    print(json.dumps([{'databaseId': 7, 'workflowDatabaseId': 70, 'workflowName': 'CI',
                       'status': 'completed', 'conclusion': 'failure',
                       'headSha': 'abcdef123456'},
                      {'databaseId': 8, 'workflowDatabaseId': 71, 'workflowName': 'gone',
                       'status': 'completed', 'conclusion': 'failure',
                       'headSha': 'abcdef123456'}]))
else:
    print(json.dumps([{'number': 3, 'headRefOid': 'fedcba987654', 'baseRefName': 'main',
                       'mergeable': 'CONFLICTING', 'statusCheckRollup': [
                           {'name': 'test', 'conclusion': 'FAILURE',
                            'completedAt': '2000-01-01T00:00:00Z'}]}]))
"##,
    )
    .unwrap();
    fs::set_permissions(&gh, fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn ci_read_passes_caller_values_as_data_and_validates_grace() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    fs::create_dir_all(&bin).unwrap();
    let calls = dir.path().join("calls.jsonl");
    let filters = dir.path().join("filters.jsonl");
    write_ci_read_gh(&bin);
    let jq = bin.join("jq");
    fs::write(
        &jq,
        r##"#!/usr/bin/env python3
import json, os, shutil, sys
with open(os.environ['FILTERS'], 'a') as f:
    f.write(json.dumps(sys.argv[1:]) + '\n')
os.execv(shutil.which('jq', path=os.environ['ORIGINAL_PATH']), ['jq'] + sys.argv[1:])
"##,
    )
    .unwrap();
    fs::set_permissions(&jq, fs::Permissions::from_mode(0o755)).unwrap();
    let script = repo_root().join("plugin/skills/formation/scripts/ci-read.sh");
    let run = |repo: &str, branch: &str, grace: &str| {
        Command::new(&script)
            .args([repo, branch, grace])
            .env("PATH", prepend_path(&bin))
            .env("ORIGINAL_PATH", std::env::var_os("PATH").unwrap())
            .env("CALLS", &calls)
            .env("FILTERS", &filters)
            .output()
            .unwrap()
    };
    let out = run("org/repo", "release/it's-fine", "00015");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        concat!(
            "ci:CI:abcdef123\tci_red | high | run 7 | CI failure on release/it's-fine at abcdef123 | gh run view 7 -R org/repo --log-failed\n",
            "pr:3:fedcba987\tci_red | medium | PR #3 | test failed at fedcba987 | gh pr checks 3 -R org/repo\n",
            "conflict:3:fedcba987\tpr_conflict | medium | PR #3 | conflicts with main at fedcba987 | gh pr view 3 -R org/repo --json mergeable,headRefName,baseRefName\n",
        )
    );
    assert!(run("other/repo", "main", "0").status.success());
    let filters = read_queries(&filters);
    assert_eq!(filters.len(), 4);
    assert_eq!(filters[0].as_array().unwrap().len(), 11);
    assert_eq!(filters[2].as_array().unwrap().len(), 11);
    assert_eq!(filters[0][10], filters[2][10]);
    let base_filter = filters[0][10].as_str().unwrap();
    assert!(
        base_filter.contains("$workflows.total_count"),
        "compared element is not the base-branch jq filter: {base_filter}"
    );
    assert!(
        !base_filter.contains("org/repo")
            && !base_filter.contains("release/it's-fine")
            && !filters[2][10].as_str().unwrap().contains("other/repo"),
        "caller values interpolated into the base-branch jq filter: {base_filter}"
    );
    assert_eq!(filters[1][7], filters[3][7]);
    assert_eq!(filters[0][3], "release/it's-fine");
    assert_eq!(filters[0][6], "org/repo");
    assert_eq!(filters[1][6], "900");
    let before = fs::read(&calls).unwrap();
    for invalid in ["", "-1", "1+1", "10081", "999999999999999999999", " 1"] {
        let out = run("org/repo", "main", invalid);
        assert_eq!(out.status.code(), Some(2), "{invalid:?}");
        assert!(out.stdout.is_empty());
    }
    assert_eq!(fs::read(&calls).unwrap(), before);
    assert!(run("org/repo", "main", "10080").status.success());
}

#[test]
fn ci_read_validates_repository_segments_before_any_gh_call() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    fs::create_dir_all(&bin).unwrap();
    write_ci_read_gh(&bin);
    let calls = dir.path().join("calls.jsonl");
    let script = repo_root().join("plugin/skills/formation/scripts/ci-read.sh");
    let run = |repo: &str| {
        let mut cmd = Command::new(&script);
        cmd.args([repo, "main"])
            .env("PATH", prepend_path(&bin))
            .env("CALLS", &calls);
        SpawnedChild::spawn(&mut cmd).wait_within(Duration::from_secs(10))
    };
    for repo in [
        "../..", "../orgs", "owner/..", "./repo", "owner/.", "owner", "a/b/c", "owner/",
    ] {
        let out = run(repo);
        assert_eq!(out.status.code(), Some(2), "{repo:?}");
        assert!(out.stdout.is_empty(), "{repo:?}");
        assert!(!out.stderr.is_empty(), "{repo:?}");
    }
    assert!(!calls.exists(), "gh ran for an invalid repository");
    for repo in ["owner/.github", "owner/foo.bar"] {
        let out = run(repo);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8(out.stdout).unwrap();
        assert!(
            stdout.contains(&format!("-R {repo} --log-failed")),
            "{stdout}"
        );
    }
}
