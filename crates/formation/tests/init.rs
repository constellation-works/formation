//! Installation and removal of client integrations through the built CLI.
#![expect(clippy::unwrap_used, reason = "fixture failures should panic")]
#![expect(
    clippy::disallowed_methods,
    reason = "a test sets up fixture files and runs the built binary; production code may not"
)]

mod support;

use cw_testkit::{Goldens, TempRoot};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Output;
use std::time::Duration;

use support::SpawnedChild;

const PLUGIN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../plugin");

/// The Formation home follows the scaffold root rule, including linked directory targets.
#[test]
fn init_checks_formation_home_root_kinds() {
    for (kind, succeeds) in [
        ("missing", true),
        ("private", true),
        ("readable", true),
        ("group_writable", false),
        ("other_writable", false),
        ("linked_private", true),
        ("linked_group_writable", false),
        ("linked_other_writable", false),
        ("dangling", false),
        ("file", false),
        ("linked_file", false),
    ] {
        let root = TempRoot::new("FORMATION").unwrap();
        let home = root.home();
        let formation = home.join(".formation");
        let target = home.join("target");
        match kind {
            "private" => make_dir(&formation, 0o700),
            "readable" => make_dir(&formation, 0o755),
            "group_writable" => make_dir(&formation, 0o770),
            "other_writable" => make_dir(&formation, 0o707),
            "linked_private" | "linked_group_writable" | "linked_other_writable" => {
                let mode = match kind {
                    "linked_group_writable" => 0o770,
                    "linked_other_writable" => 0o707,
                    _ => 0o700,
                };
                make_dir(&target, mode);
                std::os::unix::fs::symlink(&target, &formation).unwrap();
            }
            "dangling" => std::os::unix::fs::symlink(&target, &formation).unwrap(),
            "file" => std::fs::write(&formation, "keep").unwrap(),
            "linked_file" => {
                std::fs::write(&target, "keep").unwrap();
                std::os::unix::fs::symlink(&target, &formation).unwrap();
            }
            _ => {}
        }
        let output = SpawnedChild::spawn(
            root.command(env!("CARGO_BIN_EXE_formation"))
                .env("HOME", &home)
                .env("FORMATION_HOME", &formation)
                .args(["init", "--provider", "claude", "--json"]),
        )
        .wait_within(Duration::from_secs(10));
        assert_eq!(output.status.success(), succeeds, "{kind}: {output:?}");
        if succeeds {
            assert!(formation.join("duty.toml").is_file(), "{kind}");
            assert!(formation.join("init.json").is_file(), "{kind}");
        } else {
            if kind.contains("writable") {
                assert!(
                    String::from_utf8_lossy(&output.stderr)
                        .contains("writable by group or other users"),
                    "{kind}: {output:?}"
                );
            }
            assert!(!formation.join("duty.toml").exists(), "{kind}");
            assert!(!home.join(".claude/skills").exists(), "{kind}");
        }
    }
}

/// A `.` segment in a provider directory must follow an existing real directory: resolution
/// refuses a missing component, a regular file or a symlink there by `lstat`, before any write.
#[test]
fn init_refuses_provider_dir_with_dot_after_missing_file_or_link() {
    for (kind, fragment) in [
        ("missing", "does not exist"),
        ("ordinary-file", "is not a directory"),
        ("claude-link", "is a symbolic link"),
    ] {
        let root = TempRoot::new("FORMATION").unwrap();
        let home = root.home();
        let base = root.path();
        let dir = match kind {
            "missing" => base.join("missing").join(".").join("claude"),
            "ordinary-file" => {
                std::fs::write(base.join("ordinary-file"), "keep").unwrap();
                base.join("ordinary-file").join(".")
            }
            _ => {
                let target = base.join("claude-target");
                make_dir(&target, 0o755);
                let link = base.join("claude-link");
                std::os::unix::fs::symlink(&target, &link).unwrap();
                link.join(".")
            }
        };
        let output = SpawnedChild::spawn(
            root.command(env!("CARGO_BIN_EXE_formation"))
                .env("HOME", &home)
                .env("FORMATION_HOME", home.join(".formation"))
                .env("CLAUDE_CONFIG_DIR", &dir)
                .args(["init", "--provider", "claude", "--json"]),
        )
        .wait_within(Duration::from_secs(10));
        assert!(!output.status.success(), "{kind}: {output:?}");
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(text.contains(fragment), "{kind}: {text}");
        assert!(!base.join("missing").exists(), "{kind}");
    }

    // A `.` after an existing directory still installs under the resolved root.
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.home();
    let existing = root.path().join("existing");
    make_dir(&existing, 0o755);
    let dir = existing.join(".").join("claude-alt");
    let output = SpawnedChild::spawn(
        root.command(env!("CARGO_BIN_EXE_formation"))
            .env("HOME", &home)
            .env("FORMATION_HOME", home.join(".formation"))
            .env("CLAUDE_CONFIG_DIR", &dir)
            .args(["init", "--provider", "claude", "--json"]),
    )
    .wait_within(Duration::from_secs(10));
    assert!(output.status.success(), "existing: {output:?}");
    assert!(dir.join("skills/formation").is_dir());
}

fn init(root: &TempRoot, args: &[&str]) -> Value {
    init_at_home(root, &root.home(), args)
}

fn redact_home(text: &str, home: &Path) -> String {
    let mut out = text.to_owned();
    if let Ok(physical) = home.canonicalize()
        && physical != home
    {
        out = out.replace(physical.to_str().unwrap(), "<home>");
    }
    out.replace(home.to_str().unwrap(), "<home>")
}

/// Resolve the deepest existing ancestor to its physical path and append missing components.
fn physical_path(path: &Path) -> PathBuf {
    let mut missing = Vec::new();
    let mut cursor = path;
    loop {
        if let Ok(real) = cursor.canonicalize() {
            let mut out = real;
            for part in missing.into_iter().rev() {
                out.push(part);
            }
            return out;
        }
        missing.push(cursor.file_name().unwrap().to_os_string());
        cursor = cursor.parent().unwrap();
    }
}

fn init_at_home(root: &TempRoot, home: &Path, args: &[&str]) -> Value {
    let output: Output = root
        .command(env!("CARGO_BIN_EXE_formation"))
        .env("HOME", home)
        .env("FORMATION_HOME", root.home().join(".formation"))
        .arg("init")
        .args(args)
        .arg("--json")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let text = std::str::from_utf8(&output.stdout).unwrap();
    let home = root.home();
    serde_json::from_str(&redact_home(text, &home)).unwrap()
}

fn uninstall(root: &TempRoot, home: &Path, args: &[&str]) -> Value {
    let output = run_uninstall(root, home, args);
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

fn run_uninstall(root: &TempRoot, home: &Path, args: &[&str]) -> Output {
    SpawnedChild::spawn(
        root.command(env!("CARGO_BIN_EXE_formation"))
            .env("HOME", home)
            .env("FORMATION_HOME", root.home().join(".formation"))
            .args(["uninstall", "--json"])
            .args(args),
    )
    .wait_within(Duration::from_secs(10))
}

/// Privileged runners may be able to write even when the directory is read-only.
fn confirm_with_read_only_dir(root: &TempRoot, dir: &Path) -> Option<Value> {
    let permissions = std::fs::metadata(dir).unwrap().permissions();
    set_mode(dir, 0o555);
    let probe = dir.join("probe");
    if std::fs::write(&probe, b"").is_ok() {
        std::fs::set_permissions(dir, permissions).unwrap();
        std::fs::remove_file(probe).unwrap();
        return None;
    }
    let output = run_uninstall(root, &root.home(), &["--confirm"]);
    std::fs::set_permissions(dir, permissions).unwrap();
    assert!(!output.status.success(), "{output:?}");
    Some(serde_json::from_slice(&output.stderr).unwrap())
}

#[test]
fn uninstall_cleans_empty_plugin_directories_even_when_files_are_gone() {
    for interrupted in [false, true] {
        let root = TempRoot::new("FORMATION").unwrap();
        let home = root.home();
        make_dir(&home.join(".gemini"), 0o755);
        init(&root, &[]);
        let plugins = home.join(".gemini/config/plugins");
        let plugin = plugins.join("formation");
        let receipt = home.join(".formation/init.json");
        let before = read_json(&receipt);
        if interrupted {
            let Some(error) = confirm_with_read_only_dir(&root, &plugins) else {
                continue;
            };
            assert_eq!(error["code"], "init_file");
            assert!(files(&plugin).is_empty());
            assert_eq!(read_json(&receipt), before);
        } else {
            for file in files(&plugin) {
                std::fs::remove_file(plugin.join(file)).unwrap();
            }
        }
        uninstall(&root, &home, &[]);
        assert!(plugin.is_dir());
        assert_eq!(read_json(&receipt), before);
        uninstall(&root, &home, &["--confirm"]);
        assert!(!plugin.exists());
        assert_eq!(read_json(&receipt)["providers"], json!({}));
        assert_eq!(
            provider(&init(&root, &[]), "antigravity")["status"],
            "installed"
        );
    }
}

#[test]
fn uninstall_reports_both_a_provider_refusal_and_an_unsaved_receipt() {
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.home();
    for dir in [".claude", ".codex"] {
        make_dir(&home.join(dir), 0o755);
    }
    init(&root, &[]);
    let formation = home.join(".formation");
    let receipt = formation.join("init.json");
    let before = std::fs::read(&receipt).unwrap();
    // Claude can be removed, but the next provider's directory has been replaced.
    std::fs::rename(home.join(".agents"), home.join("original")).unwrap();
    std::fs::write(home.join(".agents"), b"keep").unwrap();
    set_mode(&home.join(".agents"), 0o644);
    let Some(error) = confirm_with_read_only_dir(&root, &formation) else {
        return;
    };
    assert_eq!(error["code"], "init_conflict", "{error}");
    let message = error["error"].as_str().unwrap();
    assert!(
        message.contains(".agents: it is not a directory"),
        "{message}"
    );
    assert!(
        message.contains("init.json could not be saved"),
        "{message}"
    );
    assert!(
        message.contains("formation uninstall --confirm"),
        "{message}"
    );
    assert!(!home.join(".claude/skills/formation").exists());
    assert_eq!(std::fs::read(&receipt).unwrap(), before);
}

/// Every file under `dir`, relative to it.
fn files(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        for entry in std::fs::read_dir(next).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else {
                found.push(path.strip_prefix(dir).unwrap().to_path_buf());
            }
        }
    }
    found.sort();
    found
}

fn statuses(report: &Value) -> Vec<String> {
    let mut all = Vec::new();
    for item in report["home"].as_array().unwrap() {
        all.push(item["status"].as_str().unwrap().to_owned());
    }
    for provider in report["providers"].as_array().unwrap() {
        for item in provider["items"].as_array().unwrap() {
            all.push(item["status"].as_str().unwrap().to_owned());
        }
    }
    all
}

/// Equivalent HOME spellings retain all installed files and their receipt ownership.
#[test]
fn init_keeps_files_when_home_is_aliased() {
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.home();
    for dir in [".claude", ".codex", ".gemini"] {
        make_dir(&home.join(dir), 0o755);
    }
    let alias = root.path().join("home-link");
    std::os::unix::fs::symlink(&home, &alias).unwrap();
    init(&root, &[]);
    let dirs = [
        home.join(".claude/skills/formation"),
        home.join(".agents/skills/formation"),
        home.join(".gemini/config/plugins/formation"),
    ];
    let snapshots: Vec<_> = dirs
        .iter()
        .map(|dir| {
            files(dir)
                .into_iter()
                .map(|path| (path.clone(), std::fs::read(dir.join(path)).unwrap()))
                .collect::<Vec<_>>()
        })
        .collect();
    let hooks = [
        home.join(".claude/settings.json"),
        home.join(".codex/hooks.json"),
    ];
    let hook_bytes: Vec<_> = hooks
        .iter()
        .map(|path| std::fs::read(path).unwrap())
        .collect();

    for spelling in [&alias, &home, &alias] {
        let report = init_at_home(&root, spelling, &[]);
        assert_eq!(report["changed"], json!(false));
        assert!(
            statuses(&report).iter().all(|status| status != "removed"),
            "{report}"
        );
        for (dir, snapshot) in dirs.iter().zip(&snapshots) {
            assert_eq!(
                files(dir),
                snapshot
                    .iter()
                    .map(|(path, _)| path.clone())
                    .collect::<Vec<_>>()
            );
            for (path, bytes) in snapshot {
                assert_eq!(&std::fs::read(dir.join(path)).unwrap(), bytes);
            }
        }
        for (path, bytes) in hooks.iter().zip(&hook_bytes) {
            assert_eq!(&std::fs::read(path).unwrap(), bytes);
        }
    }

    // Preview through one spelling, then confirm through the other.
    let receipt = home.join(".formation/init.json");
    let before = std::fs::read(&receipt).unwrap();
    let preview = uninstall(&root, &alias, &[]);
    assert_eq!(preview["preview"], true);
    assert_eq!(preview["changed"], false);
    assert!(
        preview["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["status"] == "would_remove")
    );
    assert_eq!(std::fs::read(&receipt).unwrap(), before);
    for (dir, snapshot) in dirs.iter().zip(&snapshots) {
        assert_eq!(files(dir).len(), snapshot.len());
    }
    for (path, bytes) in hooks.iter().zip(&hook_bytes) {
        assert_eq!(&std::fs::read(path).unwrap(), bytes);
    }
    let applied = uninstall(&root, &home, &["--confirm"]);
    assert_eq!(applied["preview"], false);
    assert_eq!(applied["changed"], true);
    for dir in &dirs {
        assert!(!dir.exists(), "{dir:?}");
    }
    for path in &hooks {
        assert_eq!(read_json(path), json!({"hooks": {}}));
    }
    assert_eq!(read_json(&receipt)["providers"], json!({}));
    assert_eq!(uninstall(&root, &home, &["--confirm"])["changed"], false);
    assert_eq!(init(&root, &[])["providers"][2]["status"], "installed");
}

/// Relative `CLAUDE_CONFIG_DIR` and `CODEX_HOME` resolve against the invocation directory to a
/// physical path so `init.json` holds clean absolute keys and `uninstall` matches both skills and
/// hooks from the original relative path or the equivalent absolute path in another directory.
#[test]
fn init_and_uninstall_resolve_relative_provider_dirs() {
    for (provider_name, env_var, rel, confirm_via_absolute, use_link) in [
        ("claude", "CLAUDE_CONFIG_DIR", ".claude-alt", false, false),
        ("claude", "CLAUDE_CONFIG_DIR", "./.claude-alt", true, false),
        (
            "claude",
            "CLAUDE_CONFIG_DIR",
            "../.claude-alt",
            false,
            false,
        ),
        ("claude", "CLAUDE_CONFIG_DIR", "../.claude-alt", true, false),
        (
            "claude",
            "CLAUDE_CONFIG_DIR",
            "link/../.claude-alt",
            true,
            true,
        ),
        ("codex", "CODEX_HOME", ".codex-alt", false, false),
        ("codex", "CODEX_HOME", "../.codex-alt", true, false),
    ] {
        let label = format!("{provider_name} {env_var}={rel} abs={confirm_via_absolute}");
        let root = TempRoot::new("FORMATION").unwrap();
        let home = root.home();
        let work = root.path().join("work");
        let init_cwd = work.join("sub");
        let other_cwd = root.path().join("other");
        for dir in [&init_cwd, &other_cwd] {
            make_dir(dir, 0o755);
        }
        let expected_root = physical_path(&if use_link {
            let target = root.path().join("real");
            let nested = target.join("nested");
            make_dir(&nested, 0o755);
            std::os::unix::fs::symlink(&nested, init_cwd.join("link")).unwrap();
            target.join(".claude-alt")
        } else if let Some(rest) = rel.strip_prefix("../") {
            work.join(rest)
        } else {
            init_cwd.join(rel.trim_start_matches("./"))
        });
        let formation = home.join(".formation");
        let receipt_path = formation.join("init.json");

        let init_output = SpawnedChild::spawn(
            root.command(env!("CARGO_BIN_EXE_formation"))
                .current_dir(&init_cwd)
                .env("HOME", &home)
                .env("FORMATION_HOME", &formation)
                .env(env_var, rel)
                .args(["init", "--provider", provider_name, "--json"]),
        )
        .wait_within(Duration::from_secs(10));
        assert!(init_output.status.success(), "{label}: {init_output:?}");

        let receipt = read_json(&receipt_path);
        let owned = &receipt["providers"][provider_name];
        let skill_dir = if provider_name == "claude" {
            expected_root.join("skills/formation")
        } else {
            physical_path(&home).join(".agents/skills/formation")
        };
        let hook_path = expected_root.join(if provider_name == "claude" {
            "settings.json"
        } else {
            "hooks.json"
        });
        let files_map = owned["files"].as_object().unwrap();
        assert!(!files_map.is_empty(), "{label}: {receipt}");
        for key in files_map.keys() {
            let path = Path::new(key);
            assert!(path.is_absolute(), "{label}: non-absolute file key {key}");
            assert!(
                !path.components().any(|part| matches!(
                    part,
                    std::path::Component::ParentDir | std::path::Component::CurDir
                )),
                "{label}: unnormalized file key {key}"
            );
            assert!(
                path.starts_with(&skill_dir),
                "{label}: {key} not under {}",
                skill_dir.display()
            );
        }
        let hooks_map = owned["hooks"].as_object().unwrap();
        assert_eq!(hooks_map.len(), 1, "{label}: {receipt}");
        assert!(
            hooks_map.contains_key(hook_path.to_str().unwrap()),
            "{label}: expected hook key {} in {hooks_map:?}",
            hook_path.display()
        );
        let receipt_before = std::fs::read(&receipt_path).unwrap();

        let run_at = |cwd: &Path, value: &Path, extra: &[&str]| -> Value {
            let output = SpawnedChild::spawn(
                root.command(env!("CARGO_BIN_EXE_formation"))
                    .current_dir(cwd)
                    .env("HOME", &home)
                    .env("FORMATION_HOME", &formation)
                    .env(env_var, value)
                    .args(["uninstall", "--json"])
                    .args(extra),
            )
            .wait_within(Duration::from_secs(10));
            assert!(output.status.success(), "{label}: {output:?}");
            serde_json::from_slice(&output.stdout).unwrap()
        };

        for (cwd, value) in [
            (init_cwd.as_path(), Path::new(rel)),
            (other_cwd.as_path(), expected_root.as_path()),
        ] {
            let preview = run_at(cwd, value, &[]);
            assert_eq!(preview["preview"], true, "{label}: {preview}");
            assert_eq!(preview["changed"], false, "{label}: {preview}");
            let items = preview["items"].as_array().unwrap();
            assert!(
                items.iter().any(|item| item["status"] == "would_remove"),
                "{label}: {preview}"
            );
            assert!(
                items.iter().any(|item| {
                    item["path"] == hook_path.to_str().unwrap() && item["status"] == "would_update"
                }),
                "{label}: {preview}"
            );
            assert!(
                items.iter().all(|item| item["status"] != "preserved"),
                "{label}: {preview}"
            );
            assert_eq!(std::fs::read(&receipt_path).unwrap(), receipt_before);
        }

        let (confirm_cwd, confirm_value) = if confirm_via_absolute {
            (other_cwd.as_path(), expected_root.as_path())
        } else {
            (init_cwd.as_path(), Path::new(rel))
        };
        let applied = run_at(confirm_cwd, confirm_value, &["--confirm"]);
        assert_eq!(applied["preview"], false, "{label}: {applied}");
        assert_eq!(applied["changed"], true, "{label}: {applied}");
        assert!(
            applied["items"]
                .as_array()
                .unwrap()
                .iter()
                .all(|item| item["status"] != "preserved"),
            "{label}: {applied}"
        );
        assert!(!skill_dir.exists(), "{label}: {skill_dir:?} still exists");
        assert_eq!(read_json(&hook_path), json!({"hooks": {}}), "{label}");
        assert_eq!(read_json(&receipt_path)["providers"], json!({}), "{label}");
    }
}

/// Repointing an ancestor alias to a distinct profile never lets the first receipt remove or
/// edit the second profile's Claude skills/hooks or Codex hooks, while preserving the shared
/// Codex skill rule under the original HOME and refusing to rebind legacy relative receipt keys.
#[test]
fn uninstall_preserves_distinct_profile_when_parent_alias_repoints() {
    for via_relative in [false, true] {
        let label = format!("via_relative={via_relative}");
        let root = TempRoot::new("FORMATION").unwrap();
        let home1 = root.path().join("home1");
        let home2 = root.path().join("home2");
        let profile1 = root.path().join("profile1");
        let profile2 = root.path().join("profile2");
        for dir in [&home1, &home2, &profile1, &profile2] {
            make_dir(dir, 0o755);
        }
        let active_parent = root.path().join("active");
        std::os::unix::fs::symlink(&profile1, &active_parent).unwrap();
        let formation1 = home1.join(".formation");
        let formation2 = home2.join(".formation");

        let claude_arg: PathBuf = if via_relative {
            PathBuf::from(".claude-alt")
        } else {
            active_parent.join(".claude-alt")
        };
        let codex_arg: PathBuf = if via_relative {
            PathBuf::from(".codex-alt")
        } else {
            active_parent.join(".codex-alt")
        };

        let init1 = SpawnedChild::spawn(
            root.command(env!("CARGO_BIN_EXE_formation"))
                .current_dir(&active_parent)
                .env("HOME", &home1)
                .env("FORMATION_HOME", &formation1)
                .env("CLAUDE_CONFIG_DIR", &claude_arg)
                .env("CODEX_HOME", &codex_arg)
                .args([
                    "init",
                    "--provider",
                    "claude",
                    "--provider",
                    "codex",
                    "--json",
                ]),
        )
        .wait_within(Duration::from_secs(10));
        assert!(init1.status.success(), "{label}: {init1:?}");

        let init2 = SpawnedChild::spawn(
            root.command(env!("CARGO_BIN_EXE_formation"))
                .current_dir(&profile2)
                .env("HOME", &home2)
                .env("FORMATION_HOME", &formation2)
                .env("CLAUDE_CONFIG_DIR", profile2.join(".claude-alt"))
                .env("CODEX_HOME", profile2.join(".codex-alt"))
                .args([
                    "init",
                    "--provider",
                    "claude",
                    "--provider",
                    "codex",
                    "--json",
                ]),
        )
        .wait_within(Duration::from_secs(10));
        assert!(init2.status.success(), "{label}: {init2:?}");

        let p2_claude_skill = profile2.join(".claude-alt/skills/formation");
        let p2_claude_hooks = profile2.join(".claude-alt/settings.json");
        let p2_codex_hooks = profile2.join(".codex-alt/hooks.json");
        let p2_skill_snapshot: Vec<_> = files(&p2_claude_skill)
            .into_iter()
            .map(|rel| {
                (
                    rel.clone(),
                    std::fs::read(p2_claude_skill.join(&rel)).unwrap(),
                )
            })
            .collect();
        let p2_claude_hooks_before = std::fs::read(&p2_claude_hooks).unwrap();
        let p2_codex_hooks_before = std::fs::read(&p2_codex_hooks).unwrap();

        // Repoint the parent alias from profile1 to profile2.
        std::fs::remove_file(&active_parent).unwrap();
        std::os::unix::fs::symlink(&profile2, &active_parent).unwrap();

        let receipt1_path = formation1.join("init.json");
        let receipt1_before = read_json(&receipt1_path);
        let p1_claude_keys = receipt1_before["providers"]["claude"]["files"]
            .as_object()
            .unwrap()
            .len();
        assert!(p1_claude_keys > 0, "{label}: {receipt1_before}");

        let run_uninstall1 = |extra: &[&str]| -> Value {
            let output = SpawnedChild::spawn(
                root.command(env!("CARGO_BIN_EXE_formation"))
                    .current_dir(&active_parent)
                    .env("HOME", &home1)
                    .env("FORMATION_HOME", &formation1)
                    .env("CLAUDE_CONFIG_DIR", &claude_arg)
                    .env("CODEX_HOME", &codex_arg)
                    .args(["uninstall", "--json"])
                    .args(extra),
            )
            .wait_within(Duration::from_secs(10));
            assert!(output.status.success(), "{label}: {output:?}");
            serde_json::from_slice(&output.stdout).unwrap()
        };

        let preview = run_uninstall1(&[]);
        let preview_items = preview["items"].as_array().unwrap();
        // Every Claude skill file, Claude hook, and Codex hook from profile1 is preserved outside.
        let p1_physical = physical_path(&profile1);
        let p1_prefix = p1_physical.to_str().unwrap();
        let preserved_p1: Vec<&Value> = preview_items
            .iter()
            .filter(|item| {
                item["path"]
                    .as_str()
                    .is_some_and(|path| path.starts_with(p1_prefix))
            })
            .collect();
        assert_eq!(preserved_p1.len(), p1_claude_keys + 2, "{label}: {preview}");
        assert!(
            preserved_p1.iter().all(|item| {
                item["status"] == "preserved"
                    && item["detail"] == "outside the current installation"
            }),
            "{label}: {preview}"
        );
        // Codex skill under original HOME (home1) is still selected for removal.
        let home1_codex_skill = physical_path(&home1).join(".agents/skills/formation");
        let home1_prefix = home1_codex_skill.to_str().unwrap();
        assert!(
            preview_items.iter().any(|item| {
                item["path"]
                    .as_str()
                    .is_some_and(|path| path.starts_with(home1_prefix))
                    && item["status"] == "would_remove"
            }),
            "{label}: {preview}"
        );

        let confirmed = run_uninstall1(&["--confirm"]);
        assert_eq!(confirmed["changed"], true, "{label}: {confirmed}");
        assert!(!home1.join(".agents/skills/formation").exists(), "{label}");
        // Profile 2 is completely untouched.
        for (rel, bytes) in &p2_skill_snapshot {
            assert_eq!(
                &std::fs::read(p2_claude_skill.join(rel)).unwrap(),
                bytes,
                "{label}: {rel:?}"
            );
        }
        assert_eq!(
            std::fs::read(&p2_claude_hooks).unwrap(),
            p2_claude_hooks_before,
            "{label}"
        );
        assert_eq!(
            std::fs::read(&p2_codex_hooks).unwrap(),
            p2_codex_hooks_before,
            "{label}"
        );
        // Profile 1's Claude entries and Codex hook entry stay on its receipt.
        let receipt1_after = read_json(&receipt1_path);
        assert_eq!(
            receipt1_after["providers"]["claude"], receipt1_before["providers"]["claude"],
            "{label}"
        );
        assert_eq!(
            receipt1_after["providers"]["codex"]["hooks"],
            receipt1_before["providers"]["codex"]["hooks"],
            "{label}"
        );
        assert_eq!(
            receipt1_after["providers"]["codex"]["files"],
            json!({}),
            "{label}"
        );
    }

    // Legacy relative keys (files and hooks) must never be rebound against the current CWD.
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.home();
    let work = root.path().join("work");
    let claude = work.join(".claude-alt");
    make_dir(&claude, 0o755);
    let formation = home.join(".formation");
    let init_out = SpawnedChild::spawn(
        root.command(env!("CARGO_BIN_EXE_formation"))
            .current_dir(&work)
            .env("HOME", &home)
            .env("FORMATION_HOME", &formation)
            .env("CLAUDE_CONFIG_DIR", ".claude-alt")
            .args(["init", "--provider", "claude", "--json"]),
    )
    .wait_within(Duration::from_secs(10));
    assert!(init_out.status.success(), "{init_out:?}");

    let receipt_path = formation.join("init.json");
    let receipt = read_json(&receipt_path);
    let p_claude = physical_path(&claude);
    let skill_digest = receipt["providers"]["claude"]["files"]
        [p_claude.join("skills/formation/SKILL.md").to_str().unwrap()]
    .clone();
    let hook_groups = receipt["providers"]["claude"]["hooks"]
        [p_claude.join("settings.json").to_str().unwrap()]
    .clone();
    let legacy_receipt = json!({
        "format": 1,
        "version": "0.8.0",
        "providers": {
            "claude": {
                "files": {
                    ".claude-alt/skills/formation/SKILL.md": skill_digest
                },
                "hooks": {
                    ".claude-alt/settings.json": hook_groups
                }
            }
        }
    });
    std::fs::write(
        &receipt_path,
        serde_json::to_vec_pretty(&legacy_receipt).unwrap(),
    )
    .unwrap();
    set_mode(&receipt_path, 0o600);
    let settings_before = std::fs::read(claude.join("settings.json")).unwrap();

    let uninstall_out = SpawnedChild::spawn(
        root.command(env!("CARGO_BIN_EXE_formation"))
            .current_dir(&work)
            .env("HOME", &home)
            .env("FORMATION_HOME", &formation)
            .env("CLAUDE_CONFIG_DIR", ".claude-alt")
            .args(["uninstall", "--confirm", "--json"]),
    )
    .wait_within(Duration::from_secs(10));
    assert!(uninstall_out.status.success(), "{uninstall_out:?}");
    let report: Value = serde_json::from_slice(&uninstall_out.stdout).unwrap();
    assert_eq!(report["changed"], false, "{report}");
    assert!(
        report["items"].as_array().unwrap().iter().all(|item| {
            item["status"] == "preserved"
                && item["detail"]
                    == "recorded with a relative path by an older release; remove this path by hand"
        }),
        "{report}"
    );
    assert!(
        report["next"].as_array().unwrap().iter().any(|line| {
            line.as_str().is_some_and(|text| {
                text.contains("recorded with a relative path by an older release")
                    && text.contains("by hand")
            })
        }),
        "{report}"
    );
    assert!(claude.join("skills/formation/SKILL.md").is_file());
    assert_eq!(
        std::fs::read(claude.join("settings.json")).unwrap(),
        settings_before
    );
    assert_eq!(read_json(&receipt_path), legacy_receipt);
}

/// Uninstall accepts a recorded path only when it literally matches the current physical path:
/// (A) legacy alias receipts across both changed and unchanged parent aliases, (B) a real parent
/// directory later replaced by a symlink to another profile, and (C) `~/.agents` replaced by a
/// symlink to another home's `.agents`.
#[test]
fn uninstall_blocks_alias_swap_real_parent_swap_and_agents_link_swap() {
    // Case A (old alias record, e.g. from an older release): both changed and unchanged aliases.
    {
        let root = TempRoot::new("FORMATION").unwrap();
        let home1 = root.path().join("home1");
        let home2 = root.path().join("home2");
        let profile1 = root.path().join("profile1");
        let profile2 = root.path().join("profile2");
        for dir in [&home1, &home2, &profile1, &profile2] {
            make_dir(dir, 0o755);
        }
        let active = root.path().join("active");
        std::os::unix::fs::symlink(&profile1, &active).unwrap();
        let formation1 = home1.join(".formation");
        let formation2 = home2.join(".formation");

        for (home, formation, base) in [
            (&home1, &formation1, &active),
            (&home2, &formation2, &profile2),
        ] {
            let out = SpawnedChild::spawn(
                root.command(env!("CARGO_BIN_EXE_formation"))
                    .env("HOME", home)
                    .env("FORMATION_HOME", formation)
                    .env("CLAUDE_CONFIG_DIR", base.join(".claude-alt"))
                    .env("CODEX_HOME", base.join(".codex-alt"))
                    .args([
                        "init",
                        "--provider",
                        "claude",
                        "--provider",
                        "codex",
                        "--json",
                    ]),
            )
            .wait_within(Duration::from_secs(10));
            assert!(out.status.success(), "{out:?}");
        }

        // Rewrite profile1's receipt keys to the alias spelling an older release recorded.
        let receipt1_path = formation1.join("init.json");
        let p1_phys = physical_path(&profile1);
        let p1_text = p1_phys.to_str().unwrap();
        let alias_text = active.to_str().unwrap();
        let aliased_receipt_bytes = std::fs::read_to_string(&receipt1_path)
            .unwrap()
            .replace(p1_text, alias_text);
        std::fs::write(&receipt1_path, &aliased_receipt_bytes).unwrap();
        set_mode(&receipt1_path, 0o600);
        let aliased_receipt = read_json(&receipt1_path);

        // Snapshot profile2 before repointing `active -> profile2`.
        let p2_skill = profile2.join(".claude-alt/skills/formation");
        let p2_snap: Vec<_> = files(&p2_skill)
            .into_iter()
            .map(|rel| (rel.clone(), std::fs::read(p2_skill.join(&rel)).unwrap()))
            .collect();
        let p2_claude_hooks = std::fs::read(profile2.join(".claude-alt/settings.json")).unwrap();
        let p2_codex_hooks = std::fs::read(profile2.join(".codex-alt/hooks.json")).unwrap();

        std::fs::remove_file(&active).unwrap();
        std::os::unix::fs::symlink(&profile2, &active).unwrap();

        let p2_phys = physical_path(&profile2);
        let p2_phys_str = p2_phys.to_str().unwrap();
        for extra in [&[][..], &["--confirm"][..]] {
            let out = SpawnedChild::spawn(
                root.command(env!("CARGO_BIN_EXE_formation"))
                    .env("HOME", &home1)
                    .env("FORMATION_HOME", &formation1)
                    .env("CLAUDE_CONFIG_DIR", active.join(".claude-alt"))
                    .env("CODEX_HOME", active.join(".codex-alt"))
                    .args(["uninstall", "--json"])
                    .args(extra),
            )
            .wait_within(Duration::from_secs(10));
            assert!(out.status.success(), "{extra:?}: {out:?}");
            let report: Value = serde_json::from_slice(&out.stdout).unwrap();
            let preserved: Vec<&Value> = report["items"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|item| {
                    item["path"]
                        .as_str()
                        .is_some_and(|path| path.starts_with(alias_text))
                })
                .collect();
            let expected_count = aliased_receipt["providers"]["claude"]["files"]
                .as_object()
                .unwrap()
                .len()
                + 2;
            assert_eq!(preserved.len(), expected_count, "{extra:?}: {report}");
            assert!(
                preserved.iter().all(|item| {
                    item["status"] == "preserved"
                        && item["detail"].as_str().is_some_and(|detail| {
                            detail.contains(p2_phys_str)
                                && detail.contains("run `formation init` with it first")
                        })
                }),
                "{extra:?}: {report}"
            );
        }
        for (rel, bytes) in &p2_snap {
            assert_eq!(&std::fs::read(p2_skill.join(rel)).unwrap(), bytes);
        }
        assert_eq!(
            std::fs::read(profile2.join(".claude-alt/settings.json")).unwrap(),
            p2_claude_hooks
        );
        assert_eq!(
            std::fs::read(profile2.join(".codex-alt/hooks.json")).unwrap(),
            p2_codex_hooks
        );
        assert_eq!(
            read_json(&receipt1_path)["providers"]["claude"],
            aliased_receipt["providers"]["claude"]
        );
        assert_eq!(
            read_json(&receipt1_path)["providers"]["codex"]["hooks"],
            aliased_receipt["providers"]["codex"]["hooks"]
        );

        // Unchanged alias: point back to profile1, run `init` once to rewrite physical keys, then
        // `uninstall --confirm` removes everything cleanly.
        std::fs::remove_file(&active).unwrap();
        std::os::unix::fs::symlink(&profile1, &active).unwrap();
        let refresh = SpawnedChild::spawn(
            root.command(env!("CARGO_BIN_EXE_formation"))
                .env("HOME", &home1)
                .env("FORMATION_HOME", &formation1)
                .env("CLAUDE_CONFIG_DIR", active.join(".claude-alt"))
                .env("CODEX_HOME", active.join(".codex-alt"))
                .args([
                    "init",
                    "--provider",
                    "claude",
                    "--provider",
                    "codex",
                    "--json",
                ]),
        )
        .wait_within(Duration::from_secs(10));
        assert!(refresh.status.success(), "{refresh:?}");
        let cleanup = SpawnedChild::spawn(
            root.command(env!("CARGO_BIN_EXE_formation"))
                .env("HOME", &home1)
                .env("FORMATION_HOME", &formation1)
                .env("CLAUDE_CONFIG_DIR", active.join(".claude-alt"))
                .env("CODEX_HOME", active.join(".codex-alt"))
                .args(["uninstall", "--confirm", "--json"]),
        )
        .wait_within(Duration::from_secs(10));
        assert!(cleanup.status.success(), "{cleanup:?}");
        assert_eq!(read_json(&receipt1_path)["providers"], json!({}));
        assert!(!profile1.join(".claude-alt/skills/formation").exists());
    }

    // Case B: parent was a real folder at install time, later replaced by a symlink to profile 2.
    {
        let root = TempRoot::new("FORMATION").unwrap();
        let home1 = root.path().join("home1");
        let home2 = root.path().join("home2");
        let parent1 = root.path().join("parent1");
        let parent2 = root.path().join("parent2");
        for dir in [&home1, &home2, &parent1, &parent2] {
            make_dir(dir, 0o755);
        }
        let formation1 = home1.join(".formation");
        let formation2 = home2.join(".formation");

        for (home, formation, parent) in [
            (&home1, &formation1, &parent1),
            (&home2, &formation2, &parent2),
        ] {
            let out = SpawnedChild::spawn(
                root.command(env!("CARGO_BIN_EXE_formation"))
                    .env("HOME", home)
                    .env("FORMATION_HOME", formation)
                    .env("CLAUDE_CONFIG_DIR", parent.join("claude"))
                    .env("CODEX_HOME", parent.join("codex"))
                    .args([
                        "init",
                        "--provider",
                        "claude",
                        "--provider",
                        "codex",
                        "--json",
                    ]),
            )
            .wait_within(Duration::from_secs(10));
            assert!(out.status.success(), "{out:?}");
        }

        let receipt1_path = formation1.join("init.json");
        let receipt1_before = read_json(&receipt1_path);
        let p2_skill = parent2.join("claude/skills/formation");
        let p2_snap: Vec<_> = files(&p2_skill)
            .into_iter()
            .map(|rel| (rel.clone(), std::fs::read(p2_skill.join(&rel)).unwrap()))
            .collect();
        let p2_claude_hooks = std::fs::read(parent2.join("claude/settings.json")).unwrap();
        let p2_codex_hooks = std::fs::read(parent2.join("codex/hooks.json")).unwrap();

        // Replace real `parent1` with a symlink to `parent2`.
        let p1_phys = physical_path(&parent1);
        let p2_phys = physical_path(&parent2);
        std::fs::rename(&parent1, root.path().join("parent1.orig")).unwrap();
        std::os::unix::fs::symlink(&parent2, &parent1).unwrap();

        for extra in [&[][..], &["--confirm"][..]] {
            let out = SpawnedChild::spawn(
                root.command(env!("CARGO_BIN_EXE_formation"))
                    .env("HOME", &home1)
                    .env("FORMATION_HOME", &formation1)
                    .env("CLAUDE_CONFIG_DIR", parent1.join("claude"))
                    .env("CODEX_HOME", parent1.join("codex"))
                    .args(["uninstall", "--json"])
                    .args(extra),
            )
            .wait_within(Duration::from_secs(10));
            assert!(out.status.success(), "{extra:?}: {out:?}");
            let report: Value = serde_json::from_slice(&out.stdout).unwrap();
            let p1_prefix = p1_phys.to_str().unwrap();
            let p2_prefix = p2_phys.to_str().unwrap();
            let preserved: Vec<&Value> = report["items"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|item| {
                    item["path"]
                        .as_str()
                        .is_some_and(|path| path.starts_with(p1_prefix))
                })
                .collect();
            let expected_count = receipt1_before["providers"]["claude"]["files"]
                .as_object()
                .unwrap()
                .len()
                + 2;
            assert_eq!(preserved.len(), expected_count, "{extra:?}: {report}");
            assert!(
                preserved.iter().all(|item| {
                    item["status"] == "preserved"
                        && item["detail"].as_str().is_some_and(|detail| {
                            detail.contains(p2_prefix)
                                && detail.contains("run `formation init` with it first")
                        })
                }),
                "{extra:?}: {report}"
            );
        }
        for (rel, bytes) in &p2_snap {
            assert_eq!(&std::fs::read(p2_skill.join(rel)).unwrap(), bytes);
        }
        assert_eq!(
            std::fs::read(parent2.join("claude/settings.json")).unwrap(),
            p2_claude_hooks
        );
        assert_eq!(
            std::fs::read(parent2.join("codex/hooks.json")).unwrap(),
            p2_codex_hooks
        );
        assert_eq!(
            read_json(&receipt1_path)["providers"]["claude"],
            receipt1_before["providers"]["claude"]
        );
        assert_eq!(
            read_json(&receipt1_path)["providers"]["codex"]["hooks"],
            receipt1_before["providers"]["codex"]["hooks"]
        );
    }

    // Case C: `~/.agents` replaced by a symlink to another home's `.agents`.
    {
        let root = TempRoot::new("FORMATION").unwrap();
        let home1 = root.path().join("home1");
        let home2 = root.path().join("home2");
        for dir in [&home1, &home2] {
            make_dir(dir, 0o755);
        }
        let formation1 = home1.join(".formation");
        let formation2 = home2.join(".formation");
        for (home, formation) in [(&home1, &formation1), (&home2, &formation2)] {
            let out = SpawnedChild::spawn(
                root.command(env!("CARGO_BIN_EXE_formation"))
                    .env("HOME", home)
                    .env("FORMATION_HOME", formation)
                    .args(["init", "--provider", "codex", "--json"]),
            )
            .wait_within(Duration::from_secs(10));
            assert!(out.status.success(), "{out:?}");
        }

        let h2_skill = home2.join(".agents/skills/formation");
        let h2_snap: Vec<_> = files(&h2_skill)
            .into_iter()
            .map(|rel| (rel.clone(), std::fs::read(h2_skill.join(&rel)).unwrap()))
            .collect();
        let receipt1_path = formation1.join("init.json");
        let receipt1_before = std::fs::read(&receipt1_path).unwrap();

        std::fs::rename(home1.join(".agents"), root.path().join("agents1.orig")).unwrap();
        std::os::unix::fs::symlink(home2.join(".agents"), home1.join(".agents")).unwrap();

        for extra in [&[][..], &["--confirm"][..]] {
            let out = SpawnedChild::spawn(
                root.command(env!("CARGO_BIN_EXE_formation"))
                    .env("HOME", &home1)
                    .env("FORMATION_HOME", &formation1)
                    .args(["uninstall", "--json"])
                    .args(extra),
            )
            .wait_within(Duration::from_secs(10));
            assert!(!out.status.success(), "{extra:?}: {out:?}");
            let error: Value = serde_json::from_slice(&out.stderr).unwrap();
            assert_eq!(error["code"], "init_conflict", "{extra:?}: {error}");
            assert!(
                error["error"]
                    .as_str()
                    .unwrap()
                    .contains(".agents: it is a symbolic link"),
                "{extra:?}: {error}"
            );
        }

        // `init --provider codex` also refuses a symlinked `.agents`.
        let reinit = SpawnedChild::spawn(
            root.command(env!("CARGO_BIN_EXE_formation"))
                .env("HOME", &home1)
                .env("FORMATION_HOME", &formation1)
                .args(["init", "--provider", "codex", "--json"]),
        )
        .wait_within(Duration::from_secs(10));
        assert!(!reinit.status.success(), "{reinit:?}");
        let reinit_error: Value = serde_json::from_slice(&reinit.stderr).unwrap();
        assert_eq!(reinit_error["code"], "init_conflict", "{reinit_error}");
        assert!(
            reinit_error["error"]
                .as_str()
                .unwrap()
                .contains(".agents: it is a symbolic link"),
            "{reinit_error}"
        );

        for (rel, bytes) in &h2_snap {
            assert_eq!(&std::fs::read(h2_skill.join(rel)).unwrap(), bytes);
        }
        assert_eq!(std::fs::read(&receipt1_path).unwrap(), receipt1_before);
    }
}

/// Invalid parent traversals and direct symlink roots are refused before writes, and an invalid
/// setting on an unused provider never blocks another provider's `init`, `uninstall`, or `update`.
#[test]
fn init_and_uninstall_refuse_invalid_provider_roots_and_isolate_unused_providers() {
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.home();
    let work = root.path().join("work");
    make_dir(&work, 0o755);
    let ordinary = work.join("ordinary-file");
    std::fs::write(&ordinary, b"not a directory").unwrap();
    std::os::unix::fs::symlink(&ordinary, work.join("file-link")).unwrap();
    std::os::unix::fs::symlink(work.join("no-such-target"), work.join("dangling")).unwrap();
    let real_claude = work.join("real-claude");
    make_dir(&real_claude, 0o755);
    std::os::unix::fs::symlink(&real_claude, work.join("claude-link")).unwrap();

    for invalid in [
        "ordinary-file/../claude",
        "file-link/../claude",
        "missing/../claude",
        "dangling/../claude",
        "ordinary-file/claude",
        "claude-link",
    ] {
        let formation = root
            .path()
            .join(format!("home-{}", invalid.replace('/', "_")));
        let output = SpawnedChild::spawn(
            root.command(env!("CARGO_BIN_EXE_formation"))
                .current_dir(&work)
                .env("HOME", &home)
                .env("FORMATION_HOME", &formation)
                .env("CLAUDE_CONFIG_DIR", invalid)
                .args(["init", "--provider", "claude", "--json"]),
        )
        .wait_within(Duration::from_secs(10));
        assert!(!output.status.success(), "{invalid}: {output:?}");
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["code"], "init_conflict", "{invalid}: {error}");
        assert!(!formation.exists(), "{invalid}: formation home created");
        assert!(!work.join("claude").exists(), "{invalid}: target created");
        assert!(
            !real_claude.join("settings.json").exists(),
            "{invalid}: followed link"
        );
    }

    // Broken CODEX_HOME must not block `init --provider claude`, Claude-only `uninstall`,
    // or `update`.
    let formation = home.join(".formation");
    for bad_codex in ["missing/../codex", "ordinary-file/../codex"] {
        let init_out = SpawnedChild::spawn(
            root.command(env!("CARGO_BIN_EXE_formation"))
                .current_dir(&work)
                .env("HOME", &home)
                .env("FORMATION_HOME", &formation)
                .env("CODEX_HOME", bad_codex)
                .args(["init", "--provider", "claude", "--json"]),
        )
        .wait_within(Duration::from_secs(10));
        assert!(init_out.status.success(), "{bad_codex}: {init_out:?}");

        let update_out = SpawnedChild::spawn(
            root.command(env!("CARGO_BIN_EXE_formation"))
                .current_dir(&work)
                .env("HOME", &home)
                .env("FORMATION_HOME", &formation)
                .env("CODEX_HOME", bad_codex)
                .args([
                    "update",
                    "--version",
                    env!("CARGO_PKG_VERSION"),
                    "--check",
                    "--json",
                ]),
        )
        .wait_within(Duration::from_secs(10));
        assert!(update_out.status.success(), "{bad_codex}: {update_out:?}");

        let uninstall_out = SpawnedChild::spawn(
            root.command(env!("CARGO_BIN_EXE_formation"))
                .current_dir(&work)
                .env("HOME", &home)
                .env("FORMATION_HOME", &formation)
                .env("CODEX_HOME", bad_codex)
                .args(["uninstall", "--confirm", "--json"]),
        )
        .wait_within(Duration::from_secs(10));
        assert!(
            uninstall_out.status.success(),
            "{bad_codex}: {uninstall_out:?}"
        );
        assert_eq!(
            read_json(&formation.join("init.json"))["providers"],
            json!({})
        );
    }

    // Auto-detect skips the invalid CODEX_HOME and still installs Claude.
    make_dir(&home.join(".claude"), 0o755);
    let auto_out = SpawnedChild::spawn(
        root.command(env!("CARGO_BIN_EXE_formation"))
            .current_dir(&work)
            .env("HOME", &home)
            .env("FORMATION_HOME", &formation)
            .env("CODEX_HOME", "missing/../codex")
            .args(["init", "--json"]),
    )
    .wait_within(Duration::from_secs(10));
    assert!(auto_out.status.success(), "{auto_out:?}");
    let auto_report: Value = serde_json::from_slice(&auto_out.stdout).unwrap();
    assert_eq!(provider(&auto_report, "claude")["status"], "installed");
    assert_eq!(provider(&auto_report, "codex")["status"], "skipped");
}

/// A second provider profile shares the receipt but owns its own files.
#[test]
fn init_keeps_other_profiles_and_retires_only_active_files() {
    let root = TempRoot::new("FORMATION").unwrap();
    let first = root.home();
    let second = root.path().join("second");
    for home in [&first, &second] {
        make_dir(&home.join(".gemini"), 0o755);
        make_dir(&home.join(".claude"), 0o755);
    }
    let receipt = first.join(".formation/init.json");
    let read = || -> Value { serde_json::from_slice(&std::fs::read(&receipt).unwrap()).unwrap() };
    init(&root, &[]);
    let before = read();
    let skill = ".claude/skills/formation/SKILL.md";
    let bytes = std::fs::read(first.join(skill)).unwrap();
    init_at_home(&root, &second, &[]);
    let mut after = read();
    for group in ["files", "hooks"] {
        for (key, value) in before["providers"]["claude"][group].as_object().unwrap() {
            assert_eq!(&after["providers"]["claude"][group][key], value);
        }
    }
    assert_eq!(std::fs::read(first.join(skill)).unwrap(), bytes);
    assert_eq!(std::fs::read(second.join(skill)).unwrap(), bytes);
    let obsolete = second.join(".claude/skills/formation/old.md");
    std::fs::write(&obsolete, bytes).unwrap();
    // Pin the modes init itself writes, so the host umask cannot make the fixture look edited.
    set_mode(&obsolete, 0o644);
    let physical_second = physical_path(&second);
    let physical_obsolete = physical_path(&obsolete);
    let entries = &mut after["providers"]["claude"]["files"];
    entries[physical_obsolete.to_str().unwrap()] =
        entries[physical_second.join(skill).to_str().unwrap()].clone();
    let gone = physical_second.join(".claude/skills/formation/gone/file.md");
    entries[gone.to_str().unwrap()] = entries[physical_obsolete.to_str().unwrap()].clone();
    let plugin = ".gemini/config/plugins/formation";
    let extra = second.join(plugin).join("old.json");
    let shipped = second.join(plugin).join("plugin.json");
    std::fs::copy(&shipped, &extra).unwrap();
    set_mode(&extra, 0o644);
    let physical_extra = physical_path(&extra);
    let entries = &mut after["providers"]["antigravity"]["files"];
    entries[physical_extra.to_str().unwrap()] = entries[physical_second
        .join(plugin)
        .join("plugin.json")
        .to_str()
        .unwrap()]
    .clone();
    std::fs::write(&receipt, serde_json::to_vec(&after).unwrap()).unwrap();
    init_at_home(&root, &second, &[]);
    assert!(!obsolete.exists());
    assert!(!extra.exists());
    assert!(
        read()["providers"]["claude"]["files"]
            .get(gone.to_str().unwrap())
            .is_none()
    );
    assert!(first.join(plugin).join("plugin.json").exists());
    assert!(
        read()["providers"]["antigravity"]["files"]
            .get(physical_extra.to_str().unwrap())
            .is_none()
    );
    assert!(first.join(skill).exists());

    uninstall(&root, &second, &["--confirm"]);
    assert!(!second.join(skill).exists());
    assert_eq!(
        read_json(&second.join(".claude/settings.json")),
        json!({"hooks": {}})
    );
    assert!(first.join(skill).exists());
    assert!(first.join(plugin).join("plugin.json").exists());
    assert_eq!(read()["providers"], before["providers"]);
}

/// The binary alone installs the plugin's skill and hooks for every provider found, a rerun
/// changes nothing, and edits and unrelated settings survive a rerun.
#[test]
fn init_scaffolds_each_provider_and_preserves_edits() {
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.home();
    for dir in [".claude", ".codex", ".gemini"] {
        make_dir(&home.join(dir), 0o755);
    }
    std::fs::write(
        home.join(".claude/settings.json"),
        r#"{"model":"opus","hooks":{"Stop":[{"hooks":[{"type":"command","command":"mine"}]}]}}"#,
    )
    .unwrap();
    set_mode(&home.join(".claude/settings.json"), 0o644);
    make_dir(&home.join(".formation"), 0o700);
    make_dir(&home.join(".formation/rooms"), 0o700);
    make_dir(&home.join(".formation/rooms/g-1"), 0o700);
    std::fs::write(home.join(".formation/rooms/g-1/keep"), "room").unwrap();

    let first = init(&root, &[]);
    Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"))
        .check(
            "output/init.json",
            &format!("{}\n", serde_json::to_string_pretty(&first).unwrap()),
        )
        .unwrap();

    let skill = Path::new(PLUGIN).join("skills/formation");
    for installed in [
        home.join(".claude/skills/formation"),
        home.join(".agents/skills/formation"),
        home.join(".gemini/config/plugins/formation/skills/formation"),
    ] {
        assert_eq!(files(&installed), files(&skill));
        for file in files(&skill) {
            assert_eq!(
                std::fs::read(installed.join(&file)).unwrap(),
                std::fs::read(skill.join(&file)).unwrap()
            );
        }
    }
    let settings: Value =
        serde_json::from_slice(&std::fs::read(home.join(".claude/settings.json")).unwrap())
            .unwrap();
    let plugin_hooks: Value = serde_json::from_slice(
        &std::fs::read(Path::new(PLUGIN).join("hooks/claude.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(settings["model"], "opus");
    let stop = settings["hooks"]["Stop"].as_array().unwrap();
    assert_eq!(stop[0]["hooks"][0]["command"], "mine");
    assert_eq!(stop[1], plugin_hooks["hooks"]["Stop"][0]);
    assert_eq!(
        std::fs::read_to_string(home.join(".formation/rooms/g-1/keep")).unwrap(),
        "room"
    );

    let second = init(&root, &[]);
    assert_eq!(second["changed"], json!(false));
    assert!(statuses(&second).iter().all(|status| status == "unchanged"));

    let edited = home.join(".claude/skills/formation/references/seat.md");
    std::fs::write(&edited, "my notes\n").unwrap();
    let mut codex: Value =
        serde_json::from_slice(&std::fs::read(home.join(".codex/hooks.json")).unwrap()).unwrap();
    codex["hooks"]["Stop"] = json!([]);
    std::fs::write(home.join(".codex/hooks.json"), codex.to_string()).unwrap();
    let third = init(&root, &["--provider", "claude", "--provider", "codex"]);
    assert_eq!(std::fs::read_to_string(&edited).unwrap(), "my notes\n");
    let preserved: Vec<&Value> = third["providers"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|provider| provider["items"].as_array().unwrap())
        .filter(|item| item["status"] == "preserved")
        .collect();
    assert_eq!(preserved.len(), 2, "{third}");
    assert_eq!(
        preserved[0]["path"],
        "<home>/.claude/skills/formation/references/seat.md"
    );
    assert_eq!(preserved[1]["path"], "<home>/.codex/hooks.json");
}

/// Uninstall must distinguish matching user content from items added by init.
#[test]
fn uninstall_preserves_edits_preexisting_groups_settings_and_mail() {
    let group = support::hook::Group::new();
    let home = group.root.home();
    let settings = home.join(".claude/settings.json");
    let skill = home.join(".claude/skills/formation");
    for dir in [
        ".claude",
        ".claude/skills",
        ".claude/skills/formation",
        ".codex",
    ] {
        make_dir(&home.join(dir), 0o755);
    }
    let hooks = read_json(&Path::new(PLUGIN).join("hooks/claude.json"));
    let original = json!({"model":"opus", "hooks":{"Stop":hooks["hooks"]["Stop"]}});
    std::fs::write(&settings, original.to_string()).unwrap();
    set_mode(&settings, 0o644);
    let existing = skill.join("SKILL.md");
    std::fs::copy(
        Path::new(PLUGIN).join("skills/formation/SKILL.md"),
        &existing,
    )
    .unwrap();
    set_mode(&existing, 0o644);
    let run = |args: &[&str]| -> Value {
        let output =
            SpawnedChild::spawn(group.command().env("HOME", &home).args(args).arg("--json"))
                .wait_within(Duration::from_secs(10));
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice(&output.stdout).unwrap()
    };
    run(&["init"]);
    let duty = group.root.path().join("duty.toml");
    let duties = std::fs::read(&duty).unwrap();
    let sent = group.send("saved", "Remember this.");
    let edited = home.join(".agents/skills/formation/SKILL.md");
    std::fs::write(&edited, "my notes").unwrap();
    let linked = skill.join("references/start.md");
    std::fs::remove_file(&linked).unwrap();
    std::os::unix::fs::symlink(&edited, &linked).unwrap();
    let codex = home.join(".codex/hooks.json");
    let mut document = read_json(&codex);
    document["hooks"]["Stop"][0]["hooks"][0]["timeout"] = json!(42);
    // A second copy belongs to the user. The receipt accounts for only one.
    let copy = document["hooks"]["UserPromptSubmit"][0].clone();
    document["hooks"]["UserPromptSubmit"]
        .as_array_mut()
        .unwrap()
        .push(copy.clone());
    std::fs::write(&codex, document.to_string()).unwrap();
    let applied = run(&["uninstall", "--confirm"]);
    let physical_edited = physical_path(&edited);
    assert!(applied["items"].as_array().unwrap().iter().any(|item| {
        item["path"] == physical_edited.to_str().unwrap() && item["status"] == "preserved"
    }));
    assert_eq!(run(&["uninstall", "--confirm"])["changed"], false);
    assert_eq!(std::fs::read_to_string(edited).unwrap(), "my notes");
    assert!(linked.is_symlink());
    assert!(existing.is_file());
    assert!(!skill.join("scripts").exists());
    assert_eq!(read_json(&settings), original);
    assert_eq!(mode(&settings), 0o644);
    assert_eq!(
        read_json(&codex),
        json!({"hooks":{"Stop":document["hooks"]["Stop"], "UserPromptSubmit":[copy]}})
    );
    assert_eq!(std::fs::read(duty).unwrap(), duties);
    let inbox = group.mail("receiver", &["inbox"]);
    assert_eq!(inbox["messages"][0]["receipt"], sent["receipt"]);
}

/// Matching bytes are not evidence of ownership.
#[test]
fn uninstall_requires_a_readable_receipt() {
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.home();
    let formation = home.join(".formation");
    let skill = home.join(".claude/skills/formation");
    make_dir(&skill, 0o755);
    let file = skill.join("SKILL.md");
    let settings = home.join(".claude/settings.json");
    std::fs::copy(Path::new(PLUGIN).join("skills/formation/SKILL.md"), &file).unwrap();
    std::fs::copy(Path::new(PLUGIN).join("hooks/claude.json"), &settings).unwrap();
    let before = std::fs::read(&settings).unwrap();
    assert_eq!(uninstall(&root, &home, &["--confirm"])["changed"], false);
    assert!(!formation.exists());
    make_dir(&formation, 0o700);
    std::fs::write(formation.join("init.json"), "{").unwrap();
    set_mode(&formation.join("init.json"), 0o600);
    let output = SpawnedChild::spawn(
        root.command(env!("CARGO_BIN_EXE_formation"))
            .env("HOME", &home)
            .env("FORMATION_HOME", &formation)
            .args(["uninstall", "--confirm", "--json"]),
    )
    .wait_within(Duration::from_secs(10));
    assert!(!output.status.success());
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(error["code"], "init_receipt");
    assert!(file.is_file());
    assert_eq!(std::fs::read(&settings).unwrap(), before);
}

/// Installed Claude Code and Codex hooks treat a missing Formation binary as a silent success.
#[test]
fn init_installs_silent_hooks_when_formation_is_missing() {
    let root = TempRoot::new("FORMATION").unwrap();
    init(&root, &["--provider", "claude", "--provider", "codex"]);

    let home = root.home();
    let claude: Value =
        serde_json::from_slice(&std::fs::read(home.join(".claude/settings.json")).unwrap())
            .unwrap();
    let codex: Value =
        serde_json::from_slice(&std::fs::read(home.join(".codex/hooks.json")).unwrap()).unwrap();
    let empty_path = root.path().join("empty-bin");
    make_dir(&empty_path, 0o700);

    for (provider, hooks) in [("Claude Code", &claude), ("Codex", &codex)] {
        for event in ["UserPromptSubmit", "Stop"] {
            let command = hooks["hooks"][event][0]["hooks"][0]["command"]
                .as_str()
                .unwrap();
            let output = SpawnedChild::spawn(
                std::process::Command::new("/bin/sh")
                    .current_dir(root.path())
                    .env("PATH", &empty_path)
                    .args(["-c", command]),
            )
            .wait_within(Duration::from_secs(10));
            assert!(output.status.success(), "{provider} {event}: {output:?}");
            assert!(
                output.stdout.is_empty(),
                "{provider} {event} should be a silent success: {output:?}"
            );
            assert!(output.stderr.is_empty(), "{provider} {event}: {output:?}");
        }
    }
}

/// The receipt's digest of a file `init` wrote: 64-bit FNV-1a, as setup design §3 records it.
fn receipt_digest(bytes: &[u8]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("fnv1a64:{hash:016x}")
}

fn mode(path: &Path) -> u32 {
    std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(path).unwrap().permissions()) & 0o777
}

fn read_json(path: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

/// Refreshing an earlier release's hooks replaces Formation's groups in place. After two
/// refreshes each event runs exactly one contract-neutral `formation hook` (one start, one
/// registration), the user's own group and every file mode stay as they were, and the
/// Formation home records no session, room or database.
#[test]
fn init_refreshes_an_earlier_hook_template_twice_without_duplicates_or_mode_changes() {
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.home();
    for dir in [".claude", ".codex", ".gemini"] {
        make_dir(&home.join(dir), 0o755);
    }
    let settings = home.join(".claude/settings.json");
    std::fs::write(
        &settings,
        r#"{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"mine"}]}]}}"#,
    )
    .unwrap();
    set_mode(&settings, 0o644);
    init(&root, &[]);

    // Stand in for an earlier release: other Stop groups and Antigravity handlers, recorded in
    // the receipt as Formation's own.
    let codex = home.join(".codex/hooks.json");
    let antigravity = home.join(".gemini/config/plugins/formation/hooks.json");
    let receipt_path = home.join(".formation/init.json");
    let mut receipt = read_json(&receipt_path);
    for (provider, path) in [("claude", &settings), ("codex", &codex)] {
        let older = json!({"hooks": [{
            "type": "command",
            "command": format!(
                "command -v formation >/dev/null 2>&1 || exit 0; \
                 exec formation hook --provider {provider} --event stop --hold 1800"
            ),
            "timeout": 1900,
        }]});
        let mut document = read_json(path);
        let stop = document["hooks"]["Stop"].as_array_mut().unwrap();
        let ours = stop
            .iter()
            .position(|group| group != &json!({"hooks": [{"type": "command", "command": "mine"}]}))
            .unwrap();
        stop[ours] = older.clone();
        std::fs::write(path, document.to_string()).unwrap();
        let physical = physical_path(path);
        receipt["providers"][provider]["hooks"][physical.to_str().unwrap()]["Stop"] =
            json!([older]);
    }
    let shipped_antigravity = std::fs::read(Path::new(PLUGIN).join("hooks.json")).unwrap();
    let older_antigravity = String::from_utf8(shipped_antigravity.clone())
        .unwrap()
        .replace("\"timeout\": 60", "\"timeout\": 30");
    assert_ne!(older_antigravity.as_bytes(), shipped_antigravity.as_slice());
    std::fs::write(&antigravity, &older_antigravity).unwrap();
    let physical_antigravity = physical_path(&antigravity);
    receipt["providers"]["antigravity"]["files"][physical_antigravity.to_str().unwrap()] =
        json!(receipt_digest(older_antigravity.as_bytes()));
    std::fs::write(&receipt_path, receipt.to_string()).unwrap();
    let modes: Vec<u32> = [&settings, &codex, &antigravity, &receipt_path]
        .iter()
        .map(|path| mode(path))
        .collect();

    let first = init(&root, &[]);
    assert_eq!(first["changed"], json!(true));
    for (name, path) in [
        ("claude", &settings),
        ("codex", &codex),
        ("antigravity", &antigravity),
    ] {
        let item = provider(&first, name)["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| {
                item["path"]
                    == path
                        .to_str()
                        .unwrap()
                        .replace(home.to_str().unwrap(), "<home>")
            })
            .unwrap();
        assert_eq!(item["status"], "updated", "{first}");
    }
    let refreshed: Vec<Vec<u8>> = [&settings, &codex, &antigravity, &receipt_path]
        .iter()
        .map(|path| std::fs::read(path).unwrap())
        .collect();

    let second = init(&root, &[]);
    assert_eq!(second["changed"], json!(false));
    assert!(
        statuses(&second).iter().all(|status| status == "unchanged"),
        "{second}"
    );
    for (path, bytes) in [&settings, &codex, &antigravity, &receipt_path]
        .iter()
        .zip(&refreshed)
    {
        assert_eq!(&std::fs::read(path).unwrap(), bytes);
    }
    assert_eq!(
        [&settings, &codex, &antigravity, &receipt_path]
            .iter()
            .map(|path| mode(path))
            .collect::<Vec<_>>(),
        modes
    );

    for (path, template) in [
        (&settings, "hooks/claude.json"),
        (&codex, "hooks/codex.json"),
    ] {
        let document = read_json(path);
        let shipped = read_json(&Path::new(PLUGIN).join(template));
        for (event, groups) in shipped["hooks"].as_object().unwrap() {
            let ours: Vec<&Value> = document["hooks"][event]
                .as_array()
                .unwrap()
                .iter()
                .filter(|group| group.to_string().contains("formation hook"))
                .collect();
            assert_eq!(ours, [&groups[0]], "{path:?} {event}");
        }
        let text = document.to_string();
        assert_eq!(text.matches("formation hook").count(), 2, "{text}");
        assert!(!text.contains("--group"), "{text}");
    }
    assert_eq!(
        read_json(&settings)["hooks"]["Stop"][0],
        json!({"hooks": [{"type": "command", "command": "mine"}]})
    );
    assert_eq!(std::fs::read(&antigravity).unwrap(), shipped_antigravity);

    let formation = home.join(".formation");
    assert!(!formation.join("formation.sqlite3").exists());
    for dir in ["rooms", "sessions"] {
        assert!(!formation.join(dir).exists(), "{dir}");
    }
}

/// A provider whose Formation plugin is installed is left to the plugin.
#[test]
fn init_skips_a_provider_with_the_plugin_installed() {
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.home();
    make_dir(&home.join(".claude"), 0o755);
    std::fs::create_dir_all(home.join(".claude/plugins")).unwrap();
    std::fs::write(
        home.join(".claude/plugins/installed_plugins.json"),
        r#"{"version":2,"plugins":{"formation@formation-local":[{"scope":"user"}]}}"#,
    )
    .unwrap();
    set_mode(&home.join(".claude/plugins/installed_plugins.json"), 0o644);
    let report = init(&root, &[]);
    assert_eq!(report["providers"][0]["status"], "skipped");
    assert!(!home.join(".claude/settings.json").exists());
    assert!(!home.join(".claude/skills").exists());
}

/// A Formation plugin listed in a group-writable registry still skips its provider, and the
/// provider beside it installs. The fixture sets `installed_plugins.json` to 0664 itself; the
/// mode Claude Code creates it with is not established here. `init` only reads it, so the
/// registry is left alone.
#[test]
fn init_skips_claude_plugin_listed_in_a_group_writable_registry() {
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.home();
    make_dir(&home.join(".claude"), 0o755);
    make_dir(&home.join(".claude/plugins"), 0o755);
    let registry = home.join(".claude/plugins/installed_plugins.json");
    let contents = r#"{"version":2,"plugins":{"formation@formation-local":[{"scope":"user"}]}}"#;
    std::fs::write(&registry, contents).unwrap();
    set_mode(&registry, 0o664);
    make_dir(&home.join(".codex"), 0o755);

    let report = init(&root, &[]);
    let claude = provider(&report, "claude");
    assert_eq!(claude["status"], "skipped", "{report}");
    assert_eq!(
        claude["reason"],
        "the formation@formation-local plugin entry makes this provider plugin-managed; \
         `formation init` does not verify that the client has loaded its hooks or skill. Uninstall \
         it (`claude plugin uninstall formation@formation-local`) to let formation init manage \
         this provider"
    );
    assert_eq!(
        provider(&report, "codex")["status"],
        "installed",
        "{report}"
    );
    assert!(home.join(".codex/hooks.json").exists());
    assert!(!home.join(".claude/skills").exists());
    assert!(!home.join(".claude/settings.json").exists());
    assert_eq!(std::fs::read_to_string(&registry).unwrap(), contents);
}

/// A group-writable registry that does not list Formation skips nothing: it is read only to
/// detect the plugin, so Claude installs beside it.
#[test]
fn init_installs_claude_beside_a_group_writable_registry_without_formation() {
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.home();
    make_dir(&home.join(".claude"), 0o755);
    make_dir(&home.join(".claude/plugins"), 0o755);
    let registry = home.join(".claude/plugins/installed_plugins.json");
    let contents = r#"{"version":2,"plugins":{"other@marketplace":[]}}"#;
    std::fs::write(&registry, contents).unwrap();
    set_mode(&registry, 0o664);

    let report = init(&root, &[]);
    assert_eq!(
        provider(&report, "claude")["status"],
        "installed",
        "{report}"
    );
    assert!(home.join(".claude/skills/formation/SKILL.md").exists());
    assert_eq!(std::fs::read_to_string(&registry).unwrap(), contents);
}

/// Codex's `config.toml` and Antigravity's plugin directory are read the same way: a
/// group-writable one that holds Formation skips its provider with the plugin reason, and Claude
/// installs beside them.
#[test]
fn init_skips_codex_and_antigravity_plugins_in_group_writable_paths() {
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.home();
    make_dir(&home.join(".claude"), 0o755);
    make_dir(&home.join(".codex"), 0o755);
    let config = home.join(".codex/config.toml");
    let contents = "[plugins.\"formation@local\"]\nenabled = true\n";
    std::fs::write(&config, contents).unwrap();
    set_mode(&config, 0o664);
    make_dir(&home.join(".gemini"), 0o755);
    make_dir(&home.join(".gemini/config/plugins"), 0o755);
    make_dir(&home.join(".gemini/config/plugins/formation"), 0o775);

    let report = init(&root, &[]);
    let codex = provider(&report, "codex");
    assert_eq!(codex["status"], "skipped", "{report}");
    assert_eq!(
        codex["reason"],
        "the formation@local plugin entry makes this provider plugin-managed; `formation init` \
         does not verify that the client has loaded its hooks or skill. \
         Uninstall it (`codex plugin \
         remove formation@local`) to let formation init manage this provider"
    );
    let antigravity = provider(&report, "antigravity");
    assert_eq!(antigravity["status"], "skipped", "{report}");
    assert!(
        antigravity["reason"]
            .as_str()
            .unwrap()
            .contains("`agy plugin uninstall formation`"),
        "{report}"
    );
    assert!(
        antigravity["reason"]
            .as_str()
            .unwrap()
            .contains("does not verify that the plugin's hooks or skill are present or loaded"),
        "{report}"
    );
    assert_eq!(
        provider(&report, "claude")["status"],
        "installed",
        "{report}"
    );
    assert!(home.join(".claude/skills/formation/SKILL.md").exists());
    assert!(!home.join(".codex/hooks.json").exists());
    assert_eq!(std::fs::read_to_string(&config).unwrap(), contents);
}

/// Create the directory `path` with exactly `mode`, so a fixture does not depend on the umask.
fn make_dir(path: &Path, mode: u32) {
    std::fs::create_dir_all(path).unwrap();
    set_mode(path, mode);
}

fn set_mode(path: &Path, mode: u32) {
    let permissions = std::os::unix::fs::PermissionsExt::from_mode(mode);
    std::fs::set_permissions(path, permissions).unwrap();
}

/// The report entry for `name`: `claude`, `codex` or `antigravity`.
fn provider<'a>(report: &'a Value, name: &str) -> &'a Value {
    report["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|provider| provider["provider"] == name)
        .unwrap()
}

/// A provider directory writable by group or other users is refused, never read as absent: the
/// auto path reports it as skipped with the refusal and still installs the provider beside it.
#[test]
fn init_reports_a_refused_provider_directory_beside_an_installed_one() {
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.home();
    make_dir(&home.join(".claude"), 0o775);
    make_dir(&home.join(".codex"), 0o755);

    let report = init(&root, &[]);
    let claude = provider(&report, "claude");
    assert_eq!(claude["status"], "skipped", "{report}");
    assert_eq!(
        claude["reason"],
        "refusing <home>/.claude: it is writable by group or other users"
    );
    assert_eq!(provider(&report, "codex")["status"], "installed");
    assert!(!home.join(".claude/skills").exists());
    assert!(!home.join(".claude/settings.json").exists());
    assert!(home.join(".codex/hooks.json").exists());
}

/// A group-writable hook file refuses only its provider: the provider beside it installs,
/// the refused file is left alone, and fixing its mode lets a rerun install and own it.
#[test]
fn init_skips_provider_with_group_writable_hook_file() {
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.home();
    make_dir(&home.join(".claude"), 0o755);
    make_dir(&home.join(".codex"), 0o755);
    let hooks = home.join(".codex/hooks.json");
    std::fs::write(&hooks, "{}").unwrap();
    set_mode(&hooks, 0o664);

    let report = init(&root, &[]);
    let codex = provider(&report, "codex");
    assert_eq!(codex["status"], "skipped", "{report}");
    assert_eq!(
        codex["reason"],
        "refusing <home>/.codex/hooks.json: it is writable by group or other users"
    );
    assert_eq!(provider(&report, "claude")["status"], "installed");
    assert!(home.join(".claude/skills/formation/SKILL.md").exists());
    assert!(!home.join(".agents/skills").exists());
    assert_eq!(std::fs::read_to_string(&hooks).unwrap(), "{}");
    let receipt: Value =
        serde_json::from_slice(&std::fs::read(home.join(".formation/init.json")).unwrap()).unwrap();
    assert!(receipt["providers"]["claude"].is_object(), "{receipt}");
    assert!(receipt["providers"].get("codex").is_none(), "{receipt}");

    set_mode(&hooks, 0o600);
    let second = init(&root, &[]);
    assert_eq!(provider(&second, "codex")["status"], "installed");
    assert!(home.join(".agents/skills/formation/SKILL.md").exists());
    let receipt: Value =
        serde_json::from_slice(&std::fs::read(home.join(".formation/init.json")).unwrap()).unwrap();
    let files = receipt["providers"]["codex"]["files"].as_object().unwrap();
    assert!(
        files.keys().any(|key| key.ends_with("SKILL.md")),
        "{receipt}"
    );
    let third = init(&root, &[]);
    assert_eq!(third["changed"], json!(false));
}

/// When the only provider's hook file is group-writable, init fails naming it and writes
/// nothing: no Formation home, no skill files and the hook file untouched.
#[test]
fn init_fails_without_writing_when_hook_file_is_group_writable() {
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.home();
    make_dir(&home.join(".codex"), 0o755);
    let hooks = home.join(".codex/hooks.json");
    std::fs::write(&hooks, "{}").unwrap();
    set_mode(&hooks, 0o664);

    let output = SpawnedChild::spawn(
        root.command(env!("CARGO_BIN_EXE_formation"))
            .env("HOME", &home)
            .args(["init", "--json"]),
    )
    .wait_within(Duration::from_secs(10));
    assert!(!output.status.success(), "{output:?}");
    let stderr = std::str::from_utf8(&output.stderr).unwrap();
    let error: Value = serde_json::from_str(&redact_home(stderr.trim_end(), &home)).unwrap();
    assert_eq!(error["code"], "init_conflict");
    assert_eq!(
        error["error"],
        "refusing <home>/.codex/hooks.json: it is writable by group or other users"
    );
    assert!(!home.join(".formation").exists());
    assert!(!home.join(".agents/skills").exists());
    assert_eq!(std::fs::read_to_string(&hooks).unwrap(), "{}");
}

/// When two targets of one provider are refused, init names both and writes nothing:
/// the single-provider error joins the skill refusal with the hook refusal, distinct
/// from the across-provider join covered by
/// `init_fails_with_each_refusal_when_no_provider_can_install`.
#[test]
fn init_fails_naming_both_refused_targets_of_one_provider() {
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.home();
    make_dir(&home.join(".codex"), 0o755);
    let hooks = home.join(".codex/hooks.json");
    std::fs::write(&hooks, "{}").unwrap();
    set_mode(&hooks, 0o664);
    make_dir(&home.join(".agents"), 0o755);
    make_dir(&home.join(".agents/skills"), 0o755);
    let skill_dir = home.join(".agents/skills/formation");
    make_dir(&skill_dir, 0o755);
    let skill = skill_dir.join("SKILL.md");
    std::fs::write(&skill, "skill\n").unwrap();
    set_mode(&skill, 0o664);

    let output = SpawnedChild::spawn(
        root.command(env!("CARGO_BIN_EXE_formation"))
            .env("HOME", &home)
            .args(["init", "--json"]),
    )
    .wait_within(Duration::from_secs(10));
    assert!(!output.status.success(), "{output:?}");
    let stderr = std::str::from_utf8(&output.stderr).unwrap();
    let error: Value = serde_json::from_str(&redact_home(stderr.trim_end(), &home)).unwrap();
    assert_eq!(error["code"], "init_conflict");
    assert_eq!(
        error["error"],
        "refusing <home>/.agents/skills/formation/SKILL.md: \
         it is writable by group or other users; \
         refusing <home>/.codex/hooks.json: it is writable by group or other users"
    );
    assert!(!home.join(".formation").exists());
    assert_eq!(files(&skill_dir), vec![PathBuf::from("SKILL.md")]);
    assert_eq!(std::fs::read_to_string(&hooks).unwrap(), "{}");
    assert_eq!(std::fs::read_to_string(&skill).unwrap(), "skill\n");
}

/// Codex TOML plugin detection parses equivalent key spellings and ignores disabled entries
/// (`enabled = false`), malformed TOML and non-table values while keeping `config.toml` untouched.
#[test]
fn init_parses_codex_toml_plugin_spellings_and_enabled_state() {
    struct CodexCase<'a> {
        name: &'a str,
        config: &'a str,
        expect_skipped: bool,
        expect_command: Option<&'a str>,
        expect_invalid_id: bool,
    }

    let cases = [
        CodexCase {
            name: "double-quoted enabled plugin skips Codex",
            config: "[plugins.\"formation@formation-local\"]\nenabled = true\n",
            expect_skipped: true,
            expect_command: Some("`codex plugin remove formation@formation-local`"),
            expect_invalid_id: false,
        },
        CodexCase {
            name: "single-quoted literal key enabled plugin skips Codex",
            config: "[plugins.'formation@formation-local']\nenabled = true\n",
            expect_skipped: true,
            expect_command: Some("`codex plugin remove formation@formation-local`"),
            expect_invalid_id: false,
        },
        CodexCase {
            name: "inline plugin table skips Codex",
            config: "[plugins]\n'formation@inline-market' = { enabled = true }\n",
            expect_skipped: true,
            expect_command: Some("`codex plugin remove formation@inline-market`"),
            expect_invalid_id: false,
        },
        CodexCase {
            name: "plugin table omitting enabled defaults to active and skips Codex",
            config: "[plugins.'formation@default-on']\n",
            expect_skipped: true,
            expect_command: Some("`codex plugin remove formation@default-on`"),
            expect_invalid_id: false,
        },
        CodexCase {
            name: "disabled double-quoted plugin lets init install Codex",
            config: "[plugins.\"formation@formation-local\"]\nenabled = false\n",
            expect_skipped: false,
            expect_command: None,
            expect_invalid_id: false,
        },
        CodexCase {
            name: "disabled single-quoted plugin lets init install Codex",
            config: "[plugins.'formation@formation-local']\nenabled = false\n",
            expect_skipped: false,
            expect_command: None,
            expect_invalid_id: false,
        },
        CodexCase {
            name: "string true enabled is not boolean true and lets init install Codex",
            config: "[plugins.\"formation@formation-local\"]\nenabled = \"true\"\n",
            expect_skipped: false,
            expect_command: None,
            expect_invalid_id: false,
        },
        CodexCase {
            name: "string false enabled is not boolean true and lets init install Codex",
            config: "[plugins.\"formation@formation-local\"]\nenabled = \"false\"\n",
            expect_skipped: false,
            expect_command: None,
            expect_invalid_id: false,
        },
        CodexCase {
            name: "integer enabled is not boolean true and lets init install Codex",
            config: "[plugins.'formation@formation-local']\nenabled = 1\n",
            expect_skipped: false,
            expect_command: None,
            expect_invalid_id: false,
        },
        CodexCase {
            name: "disabled entry beside enabled entry still skips Codex with enabled ID",
            config: "[plugins.\"formation@a-disabled\"]\nenabled = false\n\n\
                     [plugins.'formation@b-enabled']\nenabled = true\n",
            expect_skipped: true,
            expect_command: Some("`codex plugin remove formation@b-enabled`"),
            expect_invalid_id: false,
        },
        CodexCase {
            name: "empty plugins table lets init install Codex",
            config: "[plugins]\n",
            expect_skipped: false,
            expect_command: None,
            expect_invalid_id: false,
        },
        CodexCase {
            name: "non-table plugin entry is ignored",
            config: "[plugins]\n'formation@formation-local' = \"unexpected\"\n",
            expect_skipped: false,
            expect_command: None,
            expect_invalid_id: false,
        },
        CodexCase {
            name: "malformed TOML leaves Codex installable and preserves config.toml",
            config: "[plugins.\"formation@formation-local\"\nenabled = true\n",
            expect_skipped: false,
            expect_command: None,
            expect_invalid_id: false,
        },
        CodexCase {
            name: "single-quoted invalid ID skips Codex without printing an uninstall command",
            config: "[plugins.'formation@bad\"id']\nenabled = true\n",
            expect_skipped: true,
            expect_command: None,
            expect_invalid_id: true,
        },
    ];

    for case in cases {
        let root = TempRoot::new("FORMATION").unwrap();
        let home = root.home();
        make_dir(&home.join(".codex"), 0o755);
        let config = home.join(".codex/config.toml");
        std::fs::write(&config, case.config).unwrap();
        set_mode(&config, 0o644);

        let report = init(&root, &["--provider", "codex"]);
        let codex = provider(&report, "codex");
        if case.expect_skipped {
            assert_eq!(codex["status"], "skipped", "{}: {report}", case.name);
            let reason = codex["reason"].as_str().unwrap();
            if let Some(command) = case.expect_command {
                assert!(reason.contains(command), "{}: {reason}", case.name);
            }
            if case.expect_invalid_id {
                assert!(!reason.contains('`'), "{}: {reason}", case.name);
                assert!(
                    reason.contains("<home>/.codex/config.toml"),
                    "{}: {reason}",
                    case.name
                );
            }
            assert!(!home.join(".codex/hooks.json").exists(), "{}", case.name);
            assert!(
                !home.join(".agents/skills/formation/SKILL.md").exists(),
                "{}",
                case.name
            );
        } else {
            assert_eq!(codex["status"], "installed", "{}: {report}", case.name);
            assert!(home.join(".codex/hooks.json").exists(), "{}", case.name);
            assert!(
                home.join(".agents/skills/formation/SKILL.md").exists(),
                "{}",
                case.name
            );
        }
        assert_eq!(
            std::fs::read_to_string(&config).unwrap(),
            case.config,
            "{}: config.toml preserved",
            case.name
        );
    }
}

/// Claude plugin detection requires a non-empty user-scope installation that is not disabled in
/// `settings.json`, so empty lists, project/local scopes, disabled entries and malformed JSON
/// never skip user-scope `init` or emit an inapplicable user-scope uninstall command.
#[test]
fn init_checks_claude_plugin_scope_non_empty_entries_and_disabled_state() {
    struct ClaudeCase<'a> {
        name: &'a str,
        registry: &'a str,
        settings: Option<&'a str>,
        expect_skipped: bool,
        expect_command: Option<&'a str>,
    }

    let cases = [
        ClaudeCase {
            name: "user-scoped installation skips Claude with user uninstall command",
            registry: concat!(
                r#"{"version":2,"plugins":{"formation@formation-local":"#,
                r#"[{"scope":"user","version":"0.8.0"}]}}"#
            ),
            settings: None,
            expect_skipped: true,
            expect_command: Some("`claude plugin uninstall formation@formation-local`"),
        },
        ClaudeCase {
            name: "empty installation list lets init install Claude",
            registry: r#"{"version":2,"plugins":{"formation@formation-local":[]}}"#,
            settings: None,
            expect_skipped: false,
            expect_command: None,
        },
        ClaudeCase {
            name: "project-scoped only installation lets init install user-scope Claude",
            registry: concat!(
                r#"{"version":2,"plugins":{"formation@formation-local":"#,
                r#"[{"scope":"project","projectPath":"/tmp/other-repo"}]}}"#
            ),
            settings: None,
            expect_skipped: false,
            expect_command: None,
        },
        ClaudeCase {
            name: "local-scoped only installation lets init install user-scope Claude",
            registry: concat!(
                r#"{"version":2,"plugins":{"formation@formation-local":"#,
                r#"[{"scope":"local","projectPath":"/tmp/other-repo"}]}}"#
            ),
            settings: None,
            expect_skipped: false,
            expect_command: None,
        },
        ClaudeCase {
            name: "mixed project and user scopes skips Claude with user uninstall command",
            registry: concat!(
                r#"{"version":2,"plugins":{"formation@formation-local":"#,
                r#"[{"scope":"project","projectPath":"/tmp/other-repo"},{"scope":"user"}]}}"#
            ),
            settings: None,
            expect_skipped: true,
            expect_command: Some("`claude plugin uninstall formation@formation-local`"),
        },
        ClaudeCase {
            name: "user-scoped entry disabled in settings.json lets init install Claude",
            registry: r#"{"version":2,"plugins":{"formation@formation-local":[{"scope":"user"}]}}"#,
            settings: Some(r#"{"enabledPlugins":{"formation@formation-local":false}}"#),
            expect_skipped: false,
            expect_command: None,
        },
        ClaudeCase {
            name: "user-scoped entry explicitly enabled in settings.json skips Claude",
            registry: r#"{"version":2,"plugins":{"formation@formation-local":[{"scope":"user"}]}}"#,
            settings: Some(r#"{"enabledPlugins":{"formation@formation-local":true}}"#),
            expect_skipped: true,
            expect_command: Some("`claude plugin uninstall formation@formation-local`"),
        },
        ClaudeCase {
            name: "disabled user plugin beside enabled user plugin skips with enabled ID",
            registry: concat!(
                r#"{"version":2,"plugins":{"formation@a-off":[{"scope":"user"}],"#,
                r#""formation@b-on":[{"scope":"user"}]}}"#
            ),
            settings: Some(r#"{"enabledPlugins":{"formation@a-off":false,"formation@b-on":true}}"#),
            expect_skipped: true,
            expect_command: Some("`claude plugin uninstall formation@b-on`"),
        },
        ClaudeCase {
            name: "malformed installed_plugins.json leaves Claude installable and preserves file",
            registry: "{not json",
            settings: None,
            expect_skipped: false,
            expect_command: None,
        },
        ClaudeCase {
            name: "non-array or missing-scope entry leaves Claude installable",
            registry: r#"{"version":2,"plugins":{"formation@a":"bad","formation@b":[{}]}}"#,
            settings: None,
            expect_skipped: false,
            expect_command: None,
        },
        ClaudeCase {
            name: "malformed settings.json does not disable a user-scoped plugin",
            registry: r#"{"version":2,"plugins":{"formation@formation-local":[{"scope":"user"}]}}"#,
            settings: Some("{not json"),
            expect_skipped: true,
            expect_command: Some("`claude plugin uninstall formation@formation-local`"),
        },
    ];

    for case in cases {
        let root = TempRoot::new("FORMATION").unwrap();
        let home = root.home();
        make_dir(&home.join(".claude"), 0o755);
        make_dir(&home.join(".claude/plugins"), 0o755);
        let registry = home.join(".claude/plugins/installed_plugins.json");
        std::fs::write(&registry, case.registry).unwrap();
        set_mode(&registry, 0o644);
        let settings_path = home.join(".claude/settings.json");
        if let Some(settings) = case.settings {
            std::fs::write(&settings_path, settings).unwrap();
            set_mode(&settings_path, 0o600);
        }

        let report = init(&root, &["--provider", "claude"]);
        let claude = provider(&report, "claude");
        if case.expect_skipped {
            assert_eq!(claude["status"], "skipped", "{}: {report}", case.name);
            let reason = claude["reason"].as_str().unwrap();
            if let Some(command) = case.expect_command {
                assert!(reason.contains(command), "{}: {reason}", case.name);
            }
            assert!(!home.join(".claude/skills").exists(), "{}", case.name);
            if let Some(settings) = case.settings {
                assert_eq!(
                    std::fs::read_to_string(&settings_path).unwrap(),
                    settings,
                    "{}: settings.json preserved on skip",
                    case.name
                );
            } else {
                assert!(!settings_path.exists(), "{}", case.name);
            }
        } else {
            assert_eq!(claude["status"], "installed", "{}: {report}", case.name);
            assert!(
                home.join(".claude/skills/formation/SKILL.md").exists(),
                "{}",
                case.name
            );
            assert!(settings_path.exists(), "{}", case.name);
            if case.settings.is_some() {
                assert_eq!(
                    read_json(&settings_path)["enabledPlugins"]["formation@formation-local"],
                    false,
                    "{}: enabledPlugins preserved during merge",
                    case.name
                );
            }
        }
        assert_eq!(
            std::fs::read_to_string(&registry).unwrap(),
            case.registry,
            "{}: installed_plugins.json preserved",
            case.name
        );
    }
}

/// Only an entry that is wholly a plugin ID is named with a removal command. Any other entry
/// skips its provider with a message that points at the file, in JSON and in text.
#[test]
fn init_suggests_a_removal_command_only_for_a_valid_plugin_id() {
    for (marketplace, valid) in [
        ("Local_1.x-y", true),
        ("", false),
        ("two words", false),
        ("local;true", false),
        ("local$x", false),
        ("local`x`", false),
        ("local\u{202e}", false),
        ("lokál", false),
    ] {
        let root = TempRoot::new("FORMATION").unwrap();
        let id = format!("formation@{marketplace}");
        let claude = root.home().join("claude\u{202e}config");
        make_dir(&claude, 0o755);
        make_dir(&claude.join("plugins"), 0o755);
        let registry = claude.join("plugins/installed_plugins.json");
        let contents = serde_json::json!({
            "version": 2,
            "plugins": {(id.as_str()): [{"scope": "user"}]}
        });
        std::fs::write(&registry, contents.to_string()).unwrap();
        set_mode(&registry, 0o664);
        let codex = root.home().join(".codex");
        make_dir(&codex, 0o755);
        let config = codex.join("config.toml");
        std::fs::write(&config, format!("[plugins.\"{id}\"]\nenabled = true\n")).unwrap();
        set_mode(&config, 0o664);

        let run = |format: &str| {
            let mut command = root.command(env!("CARGO_BIN_EXE_formation"));
            command
                .arg("init")
                .env("CLAUDE_CONFIG_DIR", &claude)
                .env("FORMATION_FORMAT", format);
            let output = SpawnedChild::spawn(&mut command).wait_within(Duration::from_secs(10));
            assert!(output.status.success(), "{id:?}: {output:?}");
            String::from_utf8(output.stdout).unwrap()
        };
        let report: Value = serde_json::from_str(&run("json")).unwrap();
        let text = run("human");
        assert!(!text.contains('\u{202e}'), "{id:?}: {text}");
        for (name, remove, file) in [
            ("claude", "claude plugin uninstall", &registry),
            ("codex", "codex plugin remove", &config),
        ] {
            let entry = provider(&report, name);
            assert_eq!(entry["status"], "skipped", "{id:?}: {report}");
            let reason = entry["reason"].as_str().unwrap();
            let command = format!("`{remove} {id}`");
            assert_eq!(reason.contains(&command), valid, "{id:?}: {reason}");
            assert_eq!(text.contains(&command), valid, "{id:?}: {text}");
            if !valid {
                assert!(!reason.contains('`'), "{id:?}: {reason}");
                assert!(!reason.contains(&id) || marketplace.is_empty(), "{reason}");
                assert!(reason.contains(file.to_str().unwrap()), "{id:?}: {reason}");
            }
        }
    }
}

/// A plugin-managed provider cannot mask a refusal or cause home creation.
#[test]
fn init_refuses_when_other_providers_are_plugin_managed() {
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.home();
    make_dir(&home.join(".claude"), 0o775);
    make_dir(&home.join(".codex"), 0o755);
    let config = home.join(".codex/config.toml");
    let contents = "[plugins.\"formation@local\"]\nenabled = true\n";
    std::fs::write(&config, contents).unwrap();
    set_mode(&config, 0o644);
    make_dir(&home.join(".gemini"), 0o755);
    make_dir(&home.join(".gemini/config/plugins/formation"), 0o755);

    let output = root
        .command(env!("CARGO_BIN_EXE_formation"))
        .args(["init", "--json"])
        .output()
        .unwrap();
    assert!(!output.status.success(), "{output:?}");
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(error["code"], "init_conflict");
    assert!(
        error["error"]
            .as_str()
            .unwrap()
            .contains("writable by group or other users")
    );
    assert!(!home.join(".formation").exists());
    assert_eq!(std::fs::read_to_string(config).unwrap(), contents);
    assert!(!home.join(".codex/hooks.json").exists());
    assert!(!home.join(".claude/skills").exists());
}

/// An Antigravity plugin previously installed by init remains eligible beside a refusal.
#[test]
fn init_reconciles_owned_antigravity_beside_a_refusal() {
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.home();
    make_dir(&home.join(".gemini"), 0o755);
    init(&root, &[]);
    make_dir(&home.join(".claude"), 0o775);

    let report = init(&root, &[]);
    assert_eq!(provider(&report, "claude")["status"], "skipped");
    assert_eq!(provider(&report, "antigravity")["status"], "installed");
}

/// When every provider directory found is refused, the auto path fails with each refusal named
/// and creates nothing, rather than reporting that no provider was found.
#[test]
fn init_fails_with_each_refusal_when_no_provider_can_install() {
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.home();
    make_dir(&home.join(".claude"), 0o775);
    make_dir(&home.join(".codex"), 0o775);

    let output: Output = root
        .command(env!("CARGO_BIN_EXE_formation"))
        .args(["init", "--json"])
        .output()
        .unwrap();
    assert!(!output.status.success(), "{output:?}");
    let stderr = std::str::from_utf8(&output.stderr).unwrap();
    let error: Value = serde_json::from_str(&redact_home(stderr.trim_end(), &home)).unwrap();
    assert_eq!(error["code"], "init_conflict");
    assert_eq!(
        error["error"],
        "refusing <home>/.claude: it is writable by group or other users; \
         refusing <home>/.codex: it is writable by group or other users"
    );
    assert!(!home.join(".formation").exists());
}

/// Explicit selections refuse unsafe roots and skill ancestors before changing any provider.
#[test]
fn init_named_providers_refuse_writable_directories_without_writes() {
    for (provider_name, unsafe_path) in [
        ("claude", ".claude"),
        ("claude", ".claude/skills"),
        ("claude", ".claude/skills/formation"),
        ("codex", ".codex"),
        ("codex", ".agents/skills"),
        ("codex", ".agents/skills/formation"),
        ("antigravity", ".gemini"),
        (
            "antigravity",
            ".gemini/config/plugins/formation/skills/formation",
        ),
    ] {
        for mode in [0o775, 0o777] {
            let root = TempRoot::new("FORMATION").unwrap();
            let home = root.home();
            init(
                &root,
                &["--provider", provider_name, "--provider", "claude"],
            );
            let before: Vec<_> = files(&home)
                .into_iter()
                .map(|path| {
                    let bytes = std::fs::read(home.join(&path)).unwrap();
                    (path, bytes)
                })
                .collect();
            set_mode(&home.join(unsafe_path), mode);
            let output = SpawnedChild::spawn(root.command(env!("CARGO_BIN_EXE_formation")).args([
                "init",
                "--provider",
                provider_name,
                "--provider",
                "claude",
                "--json",
            ]))
            .wait_within(Duration::from_secs(10));
            assert!(
                !output.status.success(),
                "{unsafe_path} {mode:o}: {output:?}"
            );
            let error: Value = serde_json::from_slice(&output.stderr).unwrap();
            assert_eq!(error["code"], "init_conflict", "{error}");
            assert!(
                error["error"].as_str().unwrap().contains(unsafe_path),
                "{error}"
            );
            let after: Vec<_> = files(&home)
                .into_iter()
                .map(|path| {
                    let bytes = std::fs::read(home.join(&path)).unwrap();
                    (path, bytes)
                })
                .collect();
            assert_eq!(before, after, "{unsafe_path}");
            set_mode(&home.join(unsafe_path), 0o755);
            init(
                &root,
                &["--provider", provider_name, "--provider", "claude"],
            );
        }
    }
}

/// Another profile's Codex receipt entries never inspect or refuse the current profile's `.agents`
/// path when previewing or removing the current profile's integrations.
#[test]
fn uninstall_skips_codex_agents_refusal_when_no_codex_file_is_local() {
    for shape in ["file", "symlink", "group-writable"] {
        let root = TempRoot::new("FORMATION").unwrap();
        let first = root.home();
        let second = root.path().join("second");
        make_dir(&first.join(".codex"), 0o755);
        make_dir(&second.join(".gemini"), 0o755);

        init(&root, &["--provider", "codex"]);
        let receipt_path = first.join(".formation/init.json");
        let codex_before = read_json(&receipt_path)["providers"]["codex"].clone();
        let first_skill = first.join(".agents/skills/formation");
        let first_snap: Vec<_> = files(&first_skill)
            .into_iter()
            .map(|rel| (rel.clone(), std::fs::read(first_skill.join(&rel)).unwrap()))
            .collect();

        init_at_home(&root, &second, &["--provider", "antigravity"]);
        let second_plugin = second.join(".gemini/config/plugins/formation");
        assert!(second_plugin.join("plugin.json").exists(), "{shape}");

        let agents = second.join(".agents");
        match shape {
            "file" => {
                std::fs::write(&agents, b"not a directory").unwrap();
                set_mode(&agents, 0o644);
            }
            "symlink" => {
                let target = root.path().join("unrelated-agents");
                make_dir(&target, 0o755);
                std::os::unix::fs::symlink(&target, &agents).unwrap();
            }
            "group-writable" => make_dir(&agents, 0o775),
            _ => unreachable!(),
        }

        let codex_prefix = physical_path(&first_skill).to_string_lossy().into_owned();
        let preview = uninstall(&root, &second, &[]);
        assert_eq!(preview["preview"], true, "{shape}: {preview}");
        assert_eq!(preview["changed"], false, "{shape}: {preview}");
        let preview_items = preview["items"].as_array().unwrap();
        let preview_codex: Vec<_> = preview_items
            .iter()
            .filter(|item| {
                item["path"]
                    .as_str()
                    .is_some_and(|path| path.starts_with(&codex_prefix))
            })
            .collect();
        assert!(!preview_codex.is_empty(), "{shape}: {preview}");
        assert!(
            preview_codex.iter().all(|item| {
                item["status"] == "preserved"
                    && item["detail"] == "outside the current installation"
            }),
            "{shape}: {preview_codex:?}"
        );
        assert!(
            preview_items
                .iter()
                .any(|item| item["status"] == "would_remove"),
            "{shape}: {preview}"
        );
        assert!(second_plugin.join("plugin.json").exists(), "{shape}");

        let confirmed = uninstall(&root, &second, &["--confirm"]);
        assert_eq!(confirmed["preview"], false, "{shape}: {confirmed}");
        assert_eq!(confirmed["changed"], true, "{shape}: {confirmed}");
        let confirmed_items = confirmed["items"].as_array().unwrap();
        let confirmed_codex: Vec<_> = confirmed_items
            .iter()
            .filter(|item| {
                item["path"]
                    .as_str()
                    .is_some_and(|path| path.starts_with(&codex_prefix))
            })
            .collect();
        assert!(!confirmed_codex.is_empty(), "{shape}: {confirmed}");
        assert!(
            confirmed_codex.iter().all(|item| {
                item["status"] == "preserved"
                    && item["detail"] == "outside the current installation"
            }),
            "{shape}: {confirmed_codex:?}"
        );
        assert!(!second_plugin.exists(), "{shape}");

        let receipt_after = read_json(&receipt_path);
        assert_eq!(receipt_after["providers"]["codex"], codex_before, "{shape}");
        assert!(
            receipt_after["providers"].get("antigravity").is_none(),
            "{shape}: {receipt_after}"
        );
        for (rel, bytes) in &first_snap {
            assert_eq!(
                &std::fs::read(first_skill.join(rel)).unwrap(),
                bytes,
                "{shape}: {rel:?}"
            );
        }
    }
}

/// Current-profile Codex ownership still refuses a group-writable `.agents` directory on both
/// uninstall preview and `--confirm`.
#[test]
fn uninstall_refuses_group_writable_codex_agents_when_codex_files_are_local() {
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.home();
    make_dir(&home.join(".codex"), 0o755);
    init(&root, &["--provider", "codex"]);

    let skill_dir = home.join(".agents/skills/formation");
    let skill_snap: Vec<_> = files(&skill_dir)
        .into_iter()
        .map(|rel| (rel.clone(), std::fs::read(skill_dir.join(&rel)).unwrap()))
        .collect();
    let receipt_path = home.join(".formation/init.json");
    let receipt_before = std::fs::read(&receipt_path).unwrap();

    set_mode(&home.join(".agents"), 0o775);

    for extra in [&[][..], &["--confirm"][..]] {
        let output = run_uninstall(&root, &home, extra);
        assert!(!output.status.success(), "{extra:?}: {output:?}");
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["code"], "init_conflict", "{extra:?}: {error}");
        let message = error["error"].as_str().unwrap();
        assert!(
            message.contains(".agents: it is writable by group or other users"),
            "{extra:?}: {message}"
        );
    }

    for (rel, bytes) in &skill_snap {
        assert_eq!(&std::fs::read(skill_dir.join(rel)).unwrap(), bytes);
    }
    assert_eq!(std::fs::read(&receipt_path).unwrap(), receipt_before);
}

fn make_fake_formation(dir: &Path, dir_mode: u32, file_mode: u32) -> PathBuf {
    make_dir(dir, dir_mode);
    let bin = dir.join("formation");
    std::fs::write(&bin, "#!/bin/sh\nexit 0\n").unwrap();
    set_mode(&bin, file_mode);
    bin
}

fn run_init_with_path(
    root: &TempRoot,
    home: &Path,
    path_env: Option<&std::ffi::OsStr>,
    extra_args: &[&str],
) -> Output {
    let mut cmd = root.command(env!("CARGO_BIN_EXE_formation"));
    cmd.env("HOME", home)
        .env("FORMATION_HOME", home.join(".formation"))
        .arg("init")
        .args(extra_args);
    match path_env {
        Some(value) => {
            cmd.env("PATH", value);
        }
        None => {
            cmd.env_remove("PATH");
        }
    }
    SpawnedChild::spawn(&mut cmd).wait_within(Duration::from_secs(10))
}

/// `formation init` diagnoses `PATH` reachability without searching untrusted directories,
/// distinguishes filtered candidates from verified launcher commands, flags preceding untrusted
/// `PATH` entries fail-closed, and escapes control bytes in human output.
#[test]
fn init_diagnoses_hook_executable_path_reachability_and_trust() {
    let cases = [
        (
            "minimal_gui_path_ignores_unlisted_local_bin",
            "missing",
            false,
        ),
        ("unset_path", "missing", false),
        ("shell_only_local_bin", "shell_only", false),
        ("shell_only_cargo_bin", "shell_only", false),
        ("shell_only_nvm_bin", "shell_only", false),
        ("shell_only_fnm_bin", "shell_only", false),
        (
            "shell_only_homebrew_bin_group_writable",
            "shell_only",
            false,
        ),
        ("reachable_non_shell_bin", "candidate", false),
        ("reachable_symlink_to_cargo_bin", "candidate", false),
        ("candidate_before_untrusted_dir", "candidate", false),
        ("untrusted_relative_dot_path", "missing", true),
        ("untrusted_empty_path_segment", "missing", true),
        ("untrusted_parent_segment_path", "missing", true),
        ("untrusted_world_writable_dir", "missing", true),
        ("untrusted_world_writable_file", "missing", true),
        ("untrusted_symlink_to_world_writable_dir", "missing", true),
        ("skips_untrusted_before_reachable", "untrusted_path", true),
        ("relative_entry_before_reachable", "untrusted_path", true),
        ("non_executable_formation_file", "missing", false),
        ("control_char_in_shell_only_path", "shell_only", false),
    ];

    for (case, expected_status, expected_untrusted) in cases {
        let root = TempRoot::new("FORMATION").unwrap();
        let home = root.home();
        make_dir(&home.join(".claude"), 0o755);
        let empty_bin = root.path().join("empty-sys");
        make_dir(&empty_bin, 0o755);
        let mut expected_bin: Option<PathBuf> = None;

        let path_value: Option<std::ffi::OsString> = match case {
            "minimal_gui_path_ignores_unlisted_local_bin" => {
                // Present on disk under ~/.local/bin, but absent from the minimal GUI PATH.
                make_fake_formation(&home.join(".local/bin"), 0o755, 0o755);
                Some(empty_bin.as_os_str().to_os_string())
            }
            "unset_path" => None,
            "shell_only_local_bin" => {
                let dir = home.join(".local/bin");
                expected_bin = Some(make_fake_formation(&dir, 0o755, 0o755));
                Some(std::env::join_paths([&dir, &empty_bin]).unwrap())
            }
            "shell_only_cargo_bin" => {
                let dir = home.join(".cargo/bin");
                expected_bin = Some(make_fake_formation(&dir, 0o755, 0o755));
                Some(std::env::join_paths([&dir, &empty_bin]).unwrap())
            }
            "shell_only_nvm_bin" => {
                let dir = home.join(".nvm/versions/node/v22.0.0/bin");
                expected_bin = Some(make_fake_formation(&dir, 0o755, 0o755));
                Some(std::env::join_paths([&dir, &empty_bin]).unwrap())
            }
            "shell_only_fnm_bin" => {
                let dir = home.join(".fnm/aliases/default/bin");
                expected_bin = Some(make_fake_formation(&dir, 0o755, 0o755));
                Some(std::env::join_paths([&dir, &empty_bin]).unwrap())
            }
            "shell_only_homebrew_bin_group_writable" => {
                let dir = root.path().join("opt/homebrew/bin");
                expected_bin = Some(make_fake_formation(&dir, 0o775, 0o755));
                Some(std::env::join_paths([&dir, &empty_bin]).unwrap())
            }
            "reachable_non_shell_bin" => {
                let dir = root.bin();
                expected_bin = Some(make_fake_formation(&dir, 0o755, 0o755));
                Some(std::env::join_paths([&dir, &empty_bin]).unwrap())
            }
            "reachable_symlink_to_cargo_bin" => {
                let target = make_fake_formation(&home.join(".cargo/bin"), 0o755, 0o755);
                let dir = root.bin();
                let link = dir.join("formation");
                std::os::unix::fs::symlink(&target, &link).unwrap();
                expected_bin = Some(link);
                Some(std::env::join_paths([&dir, &empty_bin]).unwrap())
            }
            "candidate_before_untrusted_dir" => {
                let good_dir = root.bin();
                expected_bin = Some(make_fake_formation(&good_dir, 0o755, 0o755));
                let evil_dir = root.path().join("evil-after");
                make_fake_formation(&evil_dir, 0o777, 0o755);
                set_mode(&evil_dir, 0o777);
                Some(std::env::join_paths([&good_dir, &evil_dir]).unwrap())
            }
            "untrusted_relative_dot_path" => {
                make_fake_formation(root.path(), 0o700, 0o755);
                Some(std::ffi::OsString::from(format!(
                    ".:{}",
                    empty_bin.display()
                )))
            }
            "untrusted_empty_path_segment" => {
                make_fake_formation(root.path(), 0o700, 0o755);
                Some(std::ffi::OsString::from(format!(
                    ":{}",
                    empty_bin.display()
                )))
            }
            "untrusted_parent_segment_path" => {
                let dir = root.bin();
                make_fake_formation(&dir, 0o755, 0o755);
                let with_dotdot = dir.join("..").join("bin");
                Some(std::env::join_paths([&with_dotdot, &empty_bin]).unwrap())
            }
            "untrusted_world_writable_dir" => {
                let dir = root.path().join("world-dir");
                make_fake_formation(&dir, 0o777, 0o755);
                set_mode(&dir, 0o777);
                Some(std::env::join_paths([&dir, &empty_bin]).unwrap())
            }
            "untrusted_world_writable_file" => {
                let dir = root.bin();
                let bin = make_fake_formation(&dir, 0o755, 0o777);
                set_mode(&bin, 0o777);
                Some(std::env::join_paths([&dir, &empty_bin]).unwrap())
            }
            "untrusted_symlink_to_world_writable_dir" => {
                let evil_dir = root.path().join("evil-world");
                let target = make_fake_formation(&evil_dir, 0o777, 0o755);
                set_mode(&evil_dir, 0o777);
                let dir = root.bin();
                std::os::unix::fs::symlink(&target, dir.join("formation")).unwrap();
                Some(std::env::join_paths([&dir, &empty_bin]).unwrap())
            }
            "skips_untrusted_before_reachable" => {
                let evil_dir = root.path().join("evil-first");
                make_fake_formation(&evil_dir, 0o777, 0o755);
                set_mode(&evil_dir, 0o777);
                let good_dir = root.bin();
                expected_bin = Some(make_fake_formation(&good_dir, 0o755, 0o755));
                Some(std::env::join_paths([&evil_dir, &good_dir]).unwrap())
            }
            "relative_entry_before_reachable" => {
                let good_dir = root.bin();
                expected_bin = Some(make_fake_formation(&good_dir, 0o755, 0o755));
                Some(std::ffi::OsString::from(format!(
                    ".:{}",
                    good_dir.display()
                )))
            }
            "non_executable_formation_file" => {
                let dir = root.bin();
                make_fake_formation(&dir, 0o755, 0o644);
                Some(std::env::join_paths([&dir, &empty_bin]).unwrap())
            }
            "control_char_in_shell_only_path" => {
                let dir = home.join(".local/bin/\x1b[31mred");
                expected_bin = Some(make_fake_formation(&dir, 0o755, 0o755));
                Some(std::env::join_paths([&dir, &empty_bin]).unwrap())
            }
            _ => unreachable!("{case}"),
        };

        let json_out = run_init_with_path(&root, &home, path_value.as_deref(), &["--json"]);
        assert!(json_out.status.success(), "{case}: {json_out:?}");
        let report: Value = serde_json::from_slice(&json_out.stdout).unwrap();
        assert_eq!(
            report["hook_executable"]["status"], expected_status,
            "{case}: {report}"
        );
        assert_eq!(
            report["hook_executable"]["untrusted_preceding"], expected_untrusted,
            "{case}: {report}"
        );
        assert_eq!(
            report["hook_executable"]["verified"], false,
            "{case}: {report}"
        );
        match &expected_bin {
            Some(bin) => assert_eq!(
                report["hook_executable"]["candidate"],
                bin.to_string_lossy().as_ref(),
                "{case}: {report}"
            ),
            None => assert!(
                report["hook_executable"].get("candidate").is_none(),
                "{case}: {report}"
            ),
        }
        let next = report["next"].as_array().unwrap();
        let last_next = next.last().unwrap().as_str().unwrap();
        match expected_status {
            "missing" => {
                assert!(
                    last_next.contains("Warning:") && last_next.contains("exit 0"),
                    "{case}: {last_next}"
                );
            }
            "untrusted_path" => {
                assert!(
                    last_next.contains("Warning:")
                        && last_next.contains("earlier untrusted PATH entry")
                        && last_next.contains("unfiltered lookup"),
                    "{case}: {last_next}"
                );
            }
            "shell_only" => {
                assert!(
                    last_next.contains("Warning:")
                        && last_next.contains("shell-only")
                        && last_next.contains("unverified"),
                    "{case}: {last_next}"
                );
            }
            "candidate" => {
                assert!(
                    !last_next.contains("Warning:")
                        && last_next.contains("filtered scan found candidate")
                        && last_next.contains("unverified here"),
                    "{case}: {last_next}"
                );
            }
            _ => unreachable!(),
        }

        let human_out = run_init_with_path(&root, &home, path_value.as_deref(), &[]);
        assert!(human_out.status.success(), "{case}: {human_out:?}");
        let stdout = std::str::from_utf8(&human_out.stdout).unwrap();
        match expected_status {
            "missing" => assert!(
                stdout.contains("warning: no trusted `formation` candidate found on PATH"),
                "{case}: {stdout}"
            ),
            "untrusted_path" => assert!(
                stdout.contains("warning: an untrusted PATH entry precedes `formation` candidate"),
                "{case}: {stdout}"
            ),
            "shell_only" => assert!(
                stdout.contains("warning: filtered PATH scan found `formation` candidate ")
                    && stdout.contains("shell-only directory"),
                "{case}: {stdout}"
            ),
            "candidate" => assert!(
                !stdout.contains("warning:")
                    && stdout.contains("note: filtered PATH scan found `formation` candidate ")
                    && stdout.contains("unverified"),
                "{case}: {stdout}"
            ),
            _ => unreachable!(),
        }
        if case == "control_char_in_shell_only_path" {
            assert!(!stdout.contains('\x1b'), "{case}: raw ESC in {stdout:?}");
            assert!(
                stdout.contains("\\u{1b}"),
                "{case}: missing escape {stdout}"
            );
        }
    }

    // When every detected provider is skipped (plugin-managed), no hook_executable is emitted.
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.home();
    let plugins = home.join(".claude/plugins/installed_plugins.json");
    make_dir(plugins.parent().unwrap(), 0o755);
    std::fs::write(
        &plugins,
        r#"{"version":2,"plugins":{"formation@formation-local":[{"scope":"user"}]}}"#,
    )
    .unwrap();
    let report = init(&root, &[]);
    assert!(report.get("hook_executable").is_none(), "{report}");
    assert!(report["next"].as_array().unwrap().is_empty(), "{report}");
}

/// When a provider's hook file is preserved unmerged (malformed JSON, unsupported shape,
/// symlink or directory), `init` keeps the existing content, names the provider, path and
/// repair step in both human and JSON output, leaves healthy sibling providers untouched,
/// and recovers cleanly once the file is fixed and `init` reruns.
#[test]
fn init_warns_and_gives_recovery_step_when_hook_merge_is_skipped() {
    let cases = [
        ("claude", "malformed_json", "not valid JSON"),
        (
            "claude",
            "root_array",
            "the hook configuration is not a JSON object",
        ),
        (
            "claude",
            "hooks_array",
            "its \"hooks\" value is not an object",
        ),
        ("claude", "event_object", "a hook event is not an array"),
        ("claude", "symlink", "a symbolic link"),
        ("claude", "directory", "not a regular file"),
        ("codex", "malformed_json", "not valid JSON"),
        (
            "codex",
            "hooks_array",
            "its \"hooks\" value is not an object",
        ),
        ("codex", "symlink", "a symbolic link"),
    ];

    for (broken_provider, kind, expected_reason) in cases {
        let root = TempRoot::new("FORMATION").unwrap();
        let home = root.home();
        make_dir(&home.join(".claude"), 0o755);
        make_dir(&home.join(".codex"), 0o755);

        let (hook_rel, broken_label, healthy_provider, healthy_needle) = match broken_provider {
            "claude" => (
                ".claude/settings.json",
                "Claude Code",
                "codex",
                "Codex: open a new chat, then review and trust",
            ),
            "codex" => (
                ".codex/hooks.json",
                "Codex",
                "claude",
                "Claude Code: open a new chat so it loads the Formation hooks",
            ),
            _ => unreachable!("{broken_provider}"),
        };
        let hook_path = home.join(hook_rel);
        let original_bytes: Option<Vec<u8>> = match kind {
            "malformed_json" => {
                let bytes = b"{not json\n".to_vec();
                std::fs::write(&hook_path, &bytes).unwrap();
                set_mode(&hook_path, 0o600);
                Some(bytes)
            }
            "root_array" => {
                let bytes = b"[]\n".to_vec();
                std::fs::write(&hook_path, &bytes).unwrap();
                set_mode(&hook_path, 0o600);
                Some(bytes)
            }
            "hooks_array" => {
                let bytes = b"{\"hooks\":[]}\n".to_vec();
                std::fs::write(&hook_path, &bytes).unwrap();
                set_mode(&hook_path, 0o600);
                Some(bytes)
            }
            "event_object" => {
                let bytes = b"{\"hooks\":{\"Stop\":{}}}\n".to_vec();
                std::fs::write(&hook_path, &bytes).unwrap();
                set_mode(&hook_path, 0o600);
                Some(bytes)
            }
            "symlink" => {
                let target = root.path().join("external-hooks.json");
                std::fs::write(&target, b"{\"keep\":true}\n").unwrap();
                set_mode(&target, 0o600);
                std::os::unix::fs::symlink(&target, &hook_path).unwrap();
                None
            }
            "directory" => {
                make_dir(&hook_path, 0o700);
                None
            }
            _ => unreachable!("{kind}"),
        };

        let report = init(&root, &[]);
        let next: Vec<&str> = report["next"]
            .as_array()
            .unwrap()
            .iter()
            .map(|line| line.as_str().unwrap())
            .collect();
        let broken_step = next
            .iter()
            .find(|line| line.starts_with(&format!("{broken_label}:")))
            .unwrap_or_else(|| panic!("{broken_provider}/{kind}: missing step in {next:?}"));
        let expected_display = format!("<home>/{hook_rel}");
        assert!(
            broken_step.contains("hooks were not installed")
                && broken_step.contains(&expected_display)
                && broken_step.contains(expected_reason)
                && broken_step.contains(&format!("formation init --provider {broken_provider}")),
            "{broken_provider}/{kind}: {broken_step}"
        );
        assert!(
            !broken_step.contains("open a new chat so it loads the Formation hooks"),
            "{broken_provider}/{kind}: misleading step {broken_step}"
        );
        assert!(
            next.iter().any(|line| line.contains(healthy_needle)),
            "{broken_provider}/{kind}: healthy {healthy_provider} missing in {next:?}"
        );

        // Human output carries the same warning and recovery step.
        let human = SpawnedChild::spawn(
            root.command(env!("CARGO_BIN_EXE_formation"))
                .env("HOME", &home)
                .env("FORMATION_HOME", home.join(".formation"))
                .arg("init"),
        )
        .wait_within(Duration::from_secs(10));
        assert!(
            human.status.success(),
            "{broken_provider}/{kind}: {human:?}"
        );
        let stdout = std::str::from_utf8(&human.stdout).unwrap();
        assert!(
            stdout.contains("hooks were not installed")
                && stdout.contains(expected_reason)
                && stdout.contains(&format!("formation init --provider {broken_provider}")),
            "{broken_provider}/{kind}: {stdout}"
        );

        // Existing content / symlink / directory is preserved intact.
        match (&original_bytes, kind) {
            (Some(bytes), _) => {
                assert_eq!(&std::fs::read(&hook_path).unwrap(), bytes);
            }
            (None, "symlink") => {
                assert!(
                    std::fs::symlink_metadata(&hook_path)
                        .unwrap()
                        .file_type()
                        .is_symlink()
                );
            }
            (None, "directory") => {
                assert!(hook_path.is_dir());
            }
            _ => unreachable!(),
        }

        // Healthy sibling hook file is recorded and unchanged across the recovery rerun.
        let healthy_hook = match healthy_provider {
            "codex" => home.join(".codex/hooks.json"),
            "claude" => home.join(".claude/settings.json"),
            _ => unreachable!(),
        };
        let healthy_before = std::fs::read(&healthy_hook).unwrap();

        // Repair or replace the broken file, rerun the named command, and verify recovery.
        if kind == "directory" {
            std::fs::remove_dir(&hook_path).unwrap();
        } else {
            std::fs::remove_file(&hook_path).unwrap();
        }
        std::fs::write(&hook_path, b"{\"repaired\":true}\n").unwrap();
        set_mode(&hook_path, 0o600);

        let recovered = init(&root, &["--provider", broken_provider]);
        let recovered_next: Vec<&str> = recovered["next"]
            .as_array()
            .unwrap()
            .iter()
            .map(|line| line.as_str().unwrap())
            .collect();
        assert!(
            !recovered_next
                .iter()
                .any(|line| line.contains("hooks were not installed")),
            "{broken_provider}/{kind}: still warning after repair: {recovered_next:?}"
        );
        let merged: Value = read_json(&hook_path);
        assert_eq!(merged["repaired"], true, "{broken_provider}/{kind}");
        assert!(merged["hooks"].is_object(), "{broken_provider}/{kind}");
        assert_eq!(
            std::fs::read(&healthy_hook).unwrap(),
            healthy_before,
            "{broken_provider}/{kind}: healthy sibling changed"
        );
    }
}

/// On an already-managed Claude Code or Codex profile (whose `init.json` already records
/// `Stop` and `UserPromptSubmit`), preserving a broken hook file clears stale hook ownership
/// so removing the broken entry or replacing it with valid JSON without Formation's hooks
/// reinstalls Formation's hook groups and restores the normal next step on rerun.
#[test]
fn init_recovers_managed_claude_and_codex_hooks_after_broken_file_preservation() {
    let cases = [
        ("claude", "malformed_json", "not valid JSON", "replace_key"),
        (
            "claude",
            "root_array",
            "the hook configuration is not a JSON object",
            "replace_empty",
        ),
        (
            "claude",
            "hooks_array",
            "its \"hooks\" value is not an object",
            "remove",
        ),
        (
            "claude",
            "event_object",
            "a hook event is not an array",
            "replace_empty_hooks",
        ),
        (
            "claude",
            "event_object",
            "a hook event is not an array",
            "replace_unrelated_hooks",
        ),
        ("claude", "symlink", "a symbolic link", "remove"),
        ("claude", "directory", "not a regular file", "remove"),
        ("codex", "malformed_json", "not valid JSON", "replace_key"),
        (
            "codex",
            "hooks_array",
            "its \"hooks\" value is not an object",
            "replace_empty",
        ),
        (
            "codex",
            "event_object",
            "a hook event is not an array",
            "replace_empty_hooks",
        ),
        (
            "codex",
            "event_object",
            "a hook event is not an array",
            "replace_unrelated_hooks",
        ),
        ("codex", "symlink", "a symbolic link", "remove"),
        ("codex", "directory", "not a regular file", "remove"),
    ];

    for (broken_provider, kind, expected_reason, recovery) in cases {
        let root = TempRoot::new("FORMATION").unwrap();
        let home = root.home();
        make_dir(&home.join(".claude"), 0o755);
        make_dir(&home.join(".codex"), 0o755);

        // Seed an already-managed profile with hooks recorded in init.json.
        let initial = init(&root, &[]);
        assert_eq!(initial["changed"], true, "{broken_provider}/{kind}");
        let (hook_rel, broken_label, shipped_rel, normal_needle, healthy_rel) =
            match broken_provider {
                "claude" => (
                    ".claude/settings.json",
                    "Claude Code",
                    "hooks/claude.json",
                    "Claude Code: open a new chat so it loads the Formation hooks",
                    ".codex/hooks.json",
                ),
                "codex" => (
                    ".codex/hooks.json",
                    "Codex",
                    "hooks/codex.json",
                    "Codex: open a new chat, then review and trust",
                    ".claude/settings.json",
                ),
                _ => unreachable!("{broken_provider}"),
            };
        let hook_path = home.join(hook_rel);
        let healthy_hook = home.join(healthy_rel);
        let healthy_before = std::fs::read(&healthy_hook).unwrap();
        let shipped = read_json(&Path::new(PLUGIN).join(shipped_rel));
        let receipt_before = read_json(&home.join(".formation/init.json"));
        let physical_hook = physical_path(&hook_path);
        assert!(
            receipt_before["providers"][broken_provider]["hooks"]
                .get(physical_hook.to_str().unwrap())
                .is_some(),
            "{broken_provider}/{kind}: initial receipt should record hooks: {receipt_before}"
        );

        // Corrupt the managed hook file in each unsupported shape.
        let original_bytes: Option<Vec<u8>> = match kind {
            "malformed_json" => {
                let bytes = b"{not json\n".to_vec();
                std::fs::write(&hook_path, &bytes).unwrap();
                set_mode(&hook_path, 0o600);
                Some(bytes)
            }
            "root_array" => {
                let bytes = b"[]\n".to_vec();
                std::fs::write(&hook_path, &bytes).unwrap();
                set_mode(&hook_path, 0o600);
                Some(bytes)
            }
            "hooks_array" => {
                let bytes = b"{\"hooks\":[]}\n".to_vec();
                std::fs::write(&hook_path, &bytes).unwrap();
                set_mode(&hook_path, 0o600);
                Some(bytes)
            }
            "event_object" => {
                let mut document = read_json(&hook_path);
                document["hooks"]["Stop"] = json!({});
                let bytes = format!("{document}\n").into_bytes();
                std::fs::write(&hook_path, &bytes).unwrap();
                set_mode(&hook_path, 0o600);
                Some(bytes)
            }
            "symlink" => {
                std::fs::remove_file(&hook_path).unwrap();
                let target = root.path().join("external-hooks.json");
                std::fs::write(&target, b"{\"keep\":true}\n").unwrap();
                set_mode(&target, 0o600);
                std::os::unix::fs::symlink(&target, &hook_path).unwrap();
                None
            }
            "directory" => {
                std::fs::remove_file(&hook_path).unwrap();
                make_dir(&hook_path, 0o700);
                None
            }
            _ => unreachable!("{kind}"),
        };

        let broken = init(&root, &["--provider", broken_provider]);
        let broken_next: Vec<&str> = broken["next"]
            .as_array()
            .unwrap()
            .iter()
            .map(|line| line.as_str().unwrap())
            .collect();
        let broken_step = broken_next
            .iter()
            .find(|line| line.starts_with(&format!("{broken_label}:")))
            .unwrap_or_else(|| panic!("{broken_provider}/{kind}: missing step in {broken_next:?}"));
        assert!(
            broken_step.contains("hooks were not installed")
                && broken_step.contains(&format!("<home>/{hook_rel}"))
                && broken_step.contains(expected_reason)
                && broken_step.contains(&format!("formation init --provider {broken_provider}")),
            "{broken_provider}/{kind}: {broken_step}"
        );
        match (&original_bytes, kind) {
            (Some(bytes), _) => {
                assert_eq!(&std::fs::read(&hook_path).unwrap(), bytes);
            }
            (None, "symlink") => {
                assert!(
                    std::fs::symlink_metadata(&hook_path)
                        .unwrap()
                        .file_type()
                        .is_symlink()
                );
            }
            (None, "directory") => {
                assert!(hook_path.is_dir());
            }
            _ => unreachable!(),
        }

        // Follow the recovery instruction by removing or replacing the broken entry.
        if kind == "directory" {
            std::fs::remove_dir(&hook_path).unwrap();
        } else {
            std::fs::remove_file(&hook_path).unwrap();
        }
        match recovery {
            "remove" => {}
            "replace_empty" => {
                std::fs::write(&hook_path, b"{}\n").unwrap();
                set_mode(&hook_path, 0o600);
            }
            "replace_key" => {
                std::fs::write(&hook_path, b"{\"repaired\":true}\n").unwrap();
                set_mode(&hook_path, 0o600);
            }
            "replace_empty_hooks" => {
                std::fs::write(&hook_path, b"{\"hooks\":{}}\n").unwrap();
                set_mode(&hook_path, 0o600);
            }
            "replace_unrelated_hooks" => {
                let unrelated = json!({
                    "hooks": {
                        "PreToolUse": [{"hooks": [{"type": "command", "command": "mine"}]}]
                    }
                });
                std::fs::write(&hook_path, format!("{unrelated}\n")).unwrap();
                set_mode(&hook_path, 0o600);
            }
            _ => unreachable!("{recovery}"),
        }

        let recovered = init(&root, &["--provider", broken_provider]);
        let recovered_next: Vec<&str> = recovered["next"]
            .as_array()
            .unwrap()
            .iter()
            .map(|line| line.as_str().unwrap())
            .collect();
        assert!(
            !recovered_next
                .iter()
                .any(|line| line.contains("hooks were not installed")),
            "{broken_provider}/{kind}: still warning after repair: {recovered_next:?}"
        );
        assert!(
            recovered_next
                .iter()
                .any(|line| line.contains(normal_needle)),
            "{broken_provider}/{kind}: missing normal next step: {recovered_next:?}"
        );
        let merged = read_json(&hook_path);
        if recovery == "replace_key" {
            assert_eq!(merged["repaired"], true, "{broken_provider}/{kind}");
        }
        if recovery == "replace_unrelated_hooks" {
            assert_eq!(
                merged["hooks"]["PreToolUse"],
                json!([{"hooks": [{"type": "command", "command": "mine"}]}]),
                "{broken_provider}/{kind}: unrelated user hooks should be kept"
            );
        }
        for event in ["Stop", "UserPromptSubmit"] {
            assert_eq!(
                merged["hooks"][event], shipped["hooks"][event],
                "{broken_provider}/{kind}/{recovery}: missing {event} hooks in {merged}"
            );
        }
        let receipt_after = read_json(&home.join(".formation/init.json"));
        assert_eq!(
            receipt_after["providers"][broken_provider]["hooks"][physical_hook.to_str().unwrap()],
            shipped["hooks"],
            "{broken_provider}/{kind}/{recovery}: receipt should re-record owned hooks"
        );
        assert_eq!(
            std::fs::read(&healthy_hook).unwrap(),
            healthy_before,
            "{broken_provider}/{kind}: healthy sibling changed"
        );

        let idempotent = init(&root, &["--provider", broken_provider]);
        assert_eq!(
            idempotent["changed"], false,
            "{broken_provider}/{kind}/{recovery}: rerun after recovery should be unchanged: {idempotent}"
        );
    }
}

/// Across in-place hook recovery for Claude Code and Codex, `init` retains ownership of healthy
/// sibling events and preserves prior intentional opt-outs, so `uninstall` still removes every
/// Formation-owned hook group and never reinstalls an opted-out event.
#[test]
fn init_retains_hook_ownership_and_opt_outs_across_in_place_recovery_and_uninstall() {
    for (target_provider, hook_rel, shipped_rel) in [
        ("claude", ".claude/settings.json", "hooks/claude.json"),
        ("codex", ".codex/hooks.json", "hooks/codex.json"),
    ] {
        let shipped = read_json(&Path::new(PLUGIN).join(shipped_rel));

        // 1. Mixed-event breakage: `Stop` becomes `{}` while `UserPromptSubmit` stays healthy.
        // Repairing `Stop` in-place reinstalls `Stop`, keeps `UserPromptSubmit` owned, and
        // `uninstall --confirm` removes both Formation hook groups.
        {
            let root = TempRoot::new("FORMATION").unwrap();
            let home = root.home();
            make_dir(&home.join(".claude"), 0o755);
            make_dir(&home.join(".codex"), 0o755);
            init(&root, &["--provider", target_provider]);
            let hook_path = home.join(hook_rel);
            let physical_hook = physical_path(&hook_path);

            let mut broken = read_json(&hook_path);
            broken["hooks"]["Stop"] = json!({});
            std::fs::write(&hook_path, broken.to_string()).unwrap();

            let skipped = init(&root, &["--provider", target_provider]);
            assert!(
                skipped["next"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|line| line.as_str().unwrap().contains("hooks were not installed")),
                "{target_provider} mixed-event skip: {skipped}"
            );
            let receipt_while_broken = read_json(&home.join(".formation/init.json"));
            assert_eq!(
                receipt_while_broken["providers"][target_provider]["hooks"]
                    [physical_hook.to_str().unwrap()],
                shipped["hooks"],
                "{target_provider}: receipt must retain owned hooks while broken"
            );

            // Repair `Stop` in-place (empty array for Claude, removed key for Codex) while
            // keeping the healthy `UserPromptSubmit` group intact.
            let mut repaired = read_json(&hook_path);
            if target_provider == "claude" {
                repaired["hooks"]["Stop"] = json!([]);
            } else {
                repaired["hooks"].as_object_mut().unwrap().remove("Stop");
            }
            std::fs::write(&hook_path, repaired.to_string()).unwrap();

            let recovered = init(&root, &["--provider", target_provider]);
            assert!(
                !recovered["next"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|line| line.as_str().unwrap().contains("hooks were not installed")),
                "{target_provider} mixed-event recover: {recovered}"
            );
            let after_recover = read_json(&hook_path);
            assert_eq!(after_recover["hooks"]["Stop"], shipped["hooks"]["Stop"]);
            assert_eq!(
                after_recover["hooks"]["UserPromptSubmit"],
                shipped["hooks"]["UserPromptSubmit"]
            );
            let receipt_after = read_json(&home.join(".formation/init.json"));
            assert_eq!(
                receipt_after["providers"][target_provider]["hooks"]
                    [physical_hook.to_str().unwrap()],
                shipped["hooks"],
                "{target_provider}: receipt must keep both Stop and UserPromptSubmit owned"
            );
            assert!(
                receipt_after["providers"][target_provider]
                    .get("skipped_hooks")
                    .is_none(),
                "{target_provider}: skipped_hooks should clear after recovery: {receipt_after}"
            );

            let removed = uninstall(&root, &home, &["--confirm"]);
            assert_eq!(removed["changed"], true, "{target_provider}: {removed}");
            let after_uninstall = read_json(&hook_path);
            assert!(
                after_uninstall["hooks"].get("Stop").is_none(),
                "{target_provider}: Stop hook leaked after uninstall: {after_uninstall}"
            );
            assert!(
                after_uninstall["hooks"].get("UserPromptSubmit").is_none(),
                "{target_provider}: UserPromptSubmit hook leaked after uninstall: {after_uninstall}"
            );
        }

        // 2. Intentional opt-out on `Stop`, followed by breakage and in-place repair on
        // `UserPromptSubmit`: `Stop` stays opted out while `UserPromptSubmit` recovers and
        // stays removable by `uninstall`.
        {
            let root = TempRoot::new("FORMATION").unwrap();
            let home = root.home();
            make_dir(&home.join(".claude"), 0o755);
            make_dir(&home.join(".codex"), 0o755);
            init(&root, &["--provider", target_provider]);
            let hook_path = home.join(hook_rel);

            let mut opted_out = read_json(&hook_path);
            opted_out["hooks"]["Stop"] = json!([]);
            std::fs::write(&hook_path, opted_out.to_string()).unwrap();
            let preserved_opt_out = init(&root, &["--provider", target_provider]);
            assert!(
                preserved_opt_out["providers"][0]["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|item| item["status"] == "preserved"),
                "{target_provider}: opt-out should be preserved: {preserved_opt_out}"
            );

            let mut broken_other = read_json(&hook_path);
            broken_other["hooks"]["UserPromptSubmit"] = json!({});
            std::fs::write(&hook_path, broken_other.to_string()).unwrap();
            for attempt in 0..2 {
                let skipped = init(&root, &["--provider", target_provider]);
                assert!(
                    skipped["next"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|line| line.as_str().unwrap().contains("hooks were not installed")),
                    "{target_provider} opt-out + broken sibling attempt {attempt}: {skipped}"
                );
            }

            let mut repaired_other = read_json(&hook_path);
            repaired_other["hooks"]["UserPromptSubmit"] = json!([]);
            std::fs::write(&hook_path, repaired_other.to_string()).unwrap();
            let recovered = init(&root, &["--provider", target_provider]);
            assert!(
                !recovered["next"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|line| line.as_str().unwrap().contains("hooks were not installed")),
                "{target_provider} opt-out recovery: {recovered}"
            );
            let after_recover = read_json(&hook_path);
            assert_eq!(
                after_recover["hooks"]["Stop"],
                json!([]),
                "{target_provider}: intentional Stop opt-out must not be overwritten"
            );
            assert_eq!(
                after_recover["hooks"]["UserPromptSubmit"], shipped["hooks"]["UserPromptSubmit"],
                "{target_provider}: repaired UserPromptSubmit must be reinstalled"
            );

            uninstall(&root, &home, &["--confirm"]);
            let after_uninstall = read_json(&hook_path);
            assert_eq!(after_uninstall["hooks"]["Stop"], json!([]));
            assert!(
                after_uninstall["hooks"].get("UserPromptSubmit").is_none(),
                "{target_provider}: UserPromptSubmit should be removed on uninstall"
            );
        }

        // 3. Whole-file JSON syntax error fixed in-place: keeps both an intentional `Stop`
        // opt-out and ownership of the intact `UserPromptSubmit` hook.
        {
            let root = TempRoot::new("FORMATION").unwrap();
            let home = root.home();
            make_dir(&home.join(".claude"), 0o755);
            make_dir(&home.join(".codex"), 0o755);
            init(&root, &["--provider", target_provider]);
            let hook_path = home.join(hook_rel);

            let mut valid_with_opt_out = read_json(&hook_path);
            valid_with_opt_out["hooks"]["Stop"] = json!([]);
            let valid_text = serde_json::to_string_pretty(&valid_with_opt_out).unwrap();
            let malformed_text = format!("{valid_text} trailing");
            std::fs::write(&hook_path, malformed_text).unwrap();

            let skipped = init(&root, &["--provider", target_provider]);
            assert!(
                skipped["next"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|line| line.as_str().unwrap().contains("not valid JSON")),
                "{target_provider} syntax skip: {skipped}"
            );

            std::fs::write(&hook_path, format!("{valid_text}\n")).unwrap();
            let recovered = init(&root, &["--provider", target_provider]);
            assert!(
                !recovered["next"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|line| line.as_str().unwrap().contains("hooks were not installed")),
                "{target_provider} syntax recover: {recovered}"
            );
            let after_recover = read_json(&hook_path);
            assert_eq!(after_recover["hooks"]["Stop"], json!([]));
            assert_eq!(
                after_recover["hooks"]["UserPromptSubmit"],
                shipped["hooks"]["UserPromptSubmit"]
            );

            uninstall(&root, &home, &["--confirm"]);
            let after_uninstall = read_json(&hook_path);
            assert_eq!(after_uninstall["hooks"]["Stop"], json!([]));
            assert!(
                after_uninstall["hooks"].get("UserPromptSubmit").is_none(),
                "{target_provider}: UserPromptSubmit should stay owned and uninstall cleanly"
            );
        }

        // 4. Staged in-place repair across repeated skips: both `Stop` and `UserPromptSubmit`
        // become non-arrays, `init` preserves them, the user fixes `Stop` first and reruns `init`
        // while `UserPromptSubmit` is still invalid, then fixes `UserPromptSubmit` and reruns
        // `init`. Unresolved recovery for `Stop` survives the intermediate skip, both hooks
        // reinstall and re-record ownership, and `uninstall` removes both cleanly.
        {
            let root = TempRoot::new("FORMATION").unwrap();
            let home = root.home();
            make_dir(&home.join(".claude"), 0o755);
            make_dir(&home.join(".codex"), 0o755);
            init(&root, &["--provider", target_provider]);
            let hook_path = home.join(hook_rel);
            let physical_hook = physical_path(&hook_path);

            let mut both_broken = read_json(&hook_path);
            both_broken["hooks"]["Stop"] = json!({});
            both_broken["hooks"]["UserPromptSubmit"] = json!({});
            std::fs::write(&hook_path, both_broken.to_string()).unwrap();

            let first_skip = init(&root, &["--provider", target_provider]);
            assert!(
                first_skip["next"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|line| line.as_str().unwrap().contains("hooks were not installed")),
                "{target_provider} staged first skip: {first_skip}"
            );

            // Repair only `Stop` while `UserPromptSubmit` remains invalid, and rerun `init`.
            let mut half_fixed = read_json(&hook_path);
            half_fixed["hooks"]["Stop"] = json!([]);
            std::fs::write(&hook_path, half_fixed.to_string()).unwrap();

            let second_skip = init(&root, &["--provider", target_provider]);
            assert!(
                second_skip["next"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|line| line.as_str().unwrap().contains("hooks were not installed")),
                "{target_provider} staged second skip: {second_skip}"
            );
            let receipt_mid = read_json(&home.join(".formation/init.json"));
            assert_eq!(
                receipt_mid["providers"][target_provider]["skipped_hooks"]
                    [physical_hook.to_str().unwrap()],
                json!({"events": ["Stop", "UserPromptSubmit"]}),
                "{target_provider}: pending Stop recovery must survive intermediate skip"
            );

            // Now repair `UserPromptSubmit` and rerun `init`.
            let mut fully_fixed = read_json(&hook_path);
            fully_fixed["hooks"]["UserPromptSubmit"] = json!([]);
            std::fs::write(&hook_path, fully_fixed.to_string()).unwrap();

            let recovered = init(&root, &["--provider", target_provider]);
            assert!(
                !recovered["next"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|line| line.as_str().unwrap().contains("hooks were not installed")),
                "{target_provider} staged recover: {recovered}"
            );
            let after_recover = read_json(&hook_path);
            assert_eq!(
                after_recover["hooks"]["Stop"], shipped["hooks"]["Stop"],
                "{target_provider}: Stop must be reinstalled after staged repair"
            );
            assert_eq!(
                after_recover["hooks"]["UserPromptSubmit"], shipped["hooks"]["UserPromptSubmit"],
                "{target_provider}: UserPromptSubmit must be reinstalled after staged repair"
            );
            let receipt_after = read_json(&home.join(".formation/init.json"));
            assert_eq!(
                receipt_after["providers"][target_provider]["hooks"]
                    [physical_hook.to_str().unwrap()],
                shipped["hooks"]
            );
            assert!(
                receipt_after["providers"][target_provider]
                    .get("skipped_hooks")
                    .is_none(),
                "{target_provider}: skipped_hooks should clear after staged recovery"
            );

            uninstall(&root, &home, &["--confirm"]);
            let after_uninstall = read_json(&hook_path);
            assert!(after_uninstall["hooks"].get("Stop").is_none());
            assert!(after_uninstall["hooks"].get("UserPromptSubmit").is_none());
        }

        // 5. Absent opt-out key (`Stop` deleted, with or without an earlier valid `init`) while
        // `UserPromptSubmit` is malformed: deleting `UserPromptSubmit` to repair in-place leaves
        // `{"hooks": {}}`, restores `UserPromptSubmit`, keeps `Stop` absent (never re-registers
        // the removed command), and `uninstall` removes only `UserPromptSubmit`.
        for observe_valid_opt_out_first in [false, true] {
            let root = TempRoot::new("FORMATION").unwrap();
            let home = root.home();
            make_dir(&home.join(".claude"), 0o755);
            make_dir(&home.join(".codex"), 0o755);
            init(&root, &["--provider", target_provider]);
            let hook_path = home.join(hook_rel);
            let physical_hook = physical_path(&hook_path);

            let mut removed_stop = read_json(&hook_path);
            removed_stop["hooks"]
                .as_object_mut()
                .unwrap()
                .remove("Stop");
            std::fs::write(&hook_path, removed_stop.to_string()).unwrap();

            if observe_valid_opt_out_first {
                let preserved = init(&root, &["--provider", target_provider]);
                assert!(
                    preserved["providers"][0]["items"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|item| item["status"] == "preserved"),
                    "{target_provider}: valid absent-key opt-out should preserve: {preserved}"
                );
                let after_valid = read_json(&hook_path);
                assert!(
                    after_valid["hooks"].get("Stop").is_none(),
                    "{target_provider}: valid opt-out should keep Stop absent: {after_valid}"
                );
            }

            let mut malformed_other = read_json(&hook_path);
            malformed_other["hooks"]
                .as_object_mut()
                .unwrap()
                .remove("Stop");
            malformed_other["hooks"]["UserPromptSubmit"] = json!({});
            std::fs::write(&hook_path, malformed_other.to_string()).unwrap();

            let skipped = init(&root, &["--provider", target_provider]);
            assert!(
                skipped["next"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|line| line.as_str().unwrap().contains("hooks were not installed")),
                "{target_provider} absent opt-out skip ({observe_valid_opt_out_first}): {skipped}"
            );
            let receipt_skipped = read_json(&home.join(".formation/init.json"));
            assert_eq!(
                receipt_skipped["providers"][target_provider]["skipped_hooks"]
                    [physical_hook.to_str().unwrap()],
                json!({"events": ["UserPromptSubmit"], "opted_out": ["Stop"]}),
                "{target_provider}: receipt should record pending and opted_out"
            );

            // Repair in-place by deleting the malformed `UserPromptSubmit` key (`{"hooks": {}}`).
            let mut repaired = read_json(&hook_path);
            repaired["hooks"]
                .as_object_mut()
                .unwrap()
                .remove("UserPromptSubmit");
            assert_eq!(repaired["hooks"], json!({}));
            std::fs::write(&hook_path, repaired.to_string()).unwrap();

            let recovered = init(&root, &["--provider", target_provider]);
            assert!(
                !recovered["next"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|line| line.as_str().unwrap().contains("hooks were not installed")),
                "{target_provider} recover ({observe_valid_opt_out_first}): {recovered}"
            );
            let after_recover = read_json(&hook_path);
            assert!(
                after_recover["hooks"].get("Stop").is_none(),
                "{target_provider} ({observe_valid_opt_out_first}): Stop must stay absent: \
                 {after_recover}"
            );
            assert_eq!(
                after_recover["hooks"]["UserPromptSubmit"], shipped["hooks"]["UserPromptSubmit"],
                "{target_provider} ({observe_valid_opt_out_first}): \
                 UserPromptSubmit must be restored"
            );

            uninstall(&root, &home, &["--confirm"]);
            let after_uninstall = read_json(&hook_path);
            assert!(after_uninstall["hooks"].get("Stop").is_none());
            assert!(after_uninstall["hooks"].get("UserPromptSubmit").is_none());
        }
    }
}

/// When an already-managed Antigravity profile preserves `hooks.json` (edited or malformed
/// regular file, symlink, or directory), `init` keeps the existing entry, names the file,
/// reason and `--provider antigravity` rerun command in JSON and human output, leaves healthy
/// sibling providers untouched, and recovers cleanly once the preserved path is removed.
#[test]
fn init_warns_and_gives_recovery_step_when_antigravity_hooks_are_preserved() {
    let cases = [
        ("malformed_json", "edited since formation init wrote it"),
        ("edited_json", "edited since formation init wrote it"),
        ("symlink", "a symbolic link"),
        ("directory", "not a regular file"),
    ];

    for (kind, expected_reason) in cases {
        let root = TempRoot::new("FORMATION").unwrap();
        let home = root.home();
        make_dir(&home.join(".claude"), 0o755);
        make_dir(&home.join(".gemini"), 0o755);

        // Seed a managed Antigravity profile alongside a healthy Claude Code profile.
        init(&root, &[]);
        let hook_path = home.join(".gemini/config/plugins/formation/hooks.json");
        let healthy_hook = home.join(".claude/settings.json");
        let healthy_before = std::fs::read(&healthy_hook).unwrap();

        let original_bytes: Option<Vec<u8>> = match kind {
            "malformed_json" => {
                let bytes = b"{not json\n".to_vec();
                std::fs::write(&hook_path, &bytes).unwrap();
                set_mode(&hook_path, 0o600);
                Some(bytes)
            }
            "edited_json" => {
                let bytes = b"{\"hooks\":{\"custom\":true}}\n".to_vec();
                std::fs::write(&hook_path, &bytes).unwrap();
                set_mode(&hook_path, 0o600);
                Some(bytes)
            }
            "symlink" => {
                std::fs::remove_file(&hook_path).unwrap();
                let target = root.path().join("external-antigravity-hooks.json");
                std::fs::write(&target, b"{\"keep\":true}\n").unwrap();
                set_mode(&target, 0o600);
                std::os::unix::fs::symlink(&target, &hook_path).unwrap();
                None
            }
            "directory" => {
                std::fs::remove_file(&hook_path).unwrap();
                make_dir(&hook_path, 0o700);
                None
            }
            _ => unreachable!("{kind}"),
        };

        let report = init(&root, &[]);
        let next: Vec<&str> = report["next"]
            .as_array()
            .unwrap()
            .iter()
            .map(|line| line.as_str().unwrap())
            .collect();
        let step = next
            .iter()
            .find(|line| line.starts_with("Antigravity:"))
            .unwrap_or_else(|| panic!("antigravity/{kind}: missing step in {next:?}"));
        assert!(
            step.contains("hooks were not installed or updated")
                && step.contains("<home>/.gemini/config/plugins/formation/hooks.json")
                && step.contains(expected_reason)
                && step.contains("formation init --provider antigravity"),
            "antigravity/{kind}: {step}"
        );
        assert!(
            !step.contains("open a new conversation so it loads the Formation plugin."),
            "antigravity/{kind}: misleading step {step}"
        );
        assert!(
            next.iter()
                .any(|line| line.contains("Claude Code: open a new chat so it loads")),
            "antigravity/{kind}: healthy sibling missing in {next:?}"
        );

        let human = SpawnedChild::spawn(
            root.command(env!("CARGO_BIN_EXE_formation"))
                .env("HOME", &home)
                .env("FORMATION_HOME", home.join(".formation"))
                .arg("init"),
        )
        .wait_within(Duration::from_secs(10));
        assert!(human.status.success(), "antigravity/{kind}: {human:?}");
        let stdout = std::str::from_utf8(&human.stdout).unwrap();
        assert!(
            stdout.contains("hooks were not installed or updated")
                && stdout.contains(expected_reason)
                && stdout.contains("formation init --provider antigravity"),
            "antigravity/{kind}: {stdout}"
        );

        match (&original_bytes, kind) {
            (Some(bytes), _) => {
                assert_eq!(&std::fs::read(&hook_path).unwrap(), bytes);
            }
            (None, "symlink") => {
                assert!(
                    std::fs::symlink_metadata(&hook_path)
                        .unwrap()
                        .file_type()
                        .is_symlink()
                );
            }
            (None, "directory") => {
                assert!(hook_path.is_dir());
            }
            _ => unreachable!(),
        }

        if kind == "directory" {
            std::fs::remove_dir(&hook_path).unwrap();
        } else {
            std::fs::remove_file(&hook_path).unwrap();
        }

        let recovered = init(&root, &["--provider", "antigravity"]);
        let recovered_next: Vec<&str> = recovered["next"]
            .as_array()
            .unwrap()
            .iter()
            .map(|line| line.as_str().unwrap())
            .collect();
        assert!(
            !recovered_next
                .iter()
                .any(|line| line.contains("hooks were not installed or updated")),
            "antigravity/{kind}: still warning after repair: {recovered_next:?}"
        );
        assert!(
            recovered_next
                .iter()
                .any(|line| line.contains("open a new conversation so it loads")),
            "antigravity/{kind}: missing normal next step: {recovered_next:?}"
        );
        assert_eq!(
            std::fs::read(&hook_path).unwrap(),
            std::fs::read(Path::new(PLUGIN).join("hooks.json")).unwrap(),
            "antigravity/{kind}: shipped hooks.json restored"
        );
        assert_eq!(
            std::fs::read(&healthy_hook).unwrap(),
            healthy_before,
            "antigravity/{kind}: healthy sibling changed"
        );
    }
}

/// Creating `init.json` on the first run counts as `changed: true` even when every detected
/// provider is skipped as plugin-managed and `duty.toml` already exists; the immediate rerun
/// writes nothing and reports `changed: false`.
#[test]
fn init_counts_first_receipt_creation_as_changed_and_rerun_as_unchanged() {
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.home();
    make_dir(&home.join(".claude/plugins"), 0o755);
    std::fs::write(
        home.join(".claude/plugins/installed_plugins.json"),
        r#"{"version":2,"plugins":{"formation@formation-local":[{"scope":"user"}]}}"#,
    )
    .unwrap();
    make_dir(&home.join(".formation"), 0o700);
    std::fs::write(home.join(".formation/duty.toml"), "[duty.global]\n").unwrap();
    set_mode(&home.join(".formation/duty.toml"), 0o600);

    let first = init(&root, &[]);
    assert_eq!(provider(&first, "claude")["status"], "skipped", "{first}");
    let first_receipt = first["home"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["path"] == "<home>/.formation/init.json")
        .unwrap();
    assert_eq!(first_receipt["status"], "created", "{first}");
    assert_eq!(first["changed"], json!(true), "{first}");

    let second = init(&root, &[]);
    let second_receipt = second["home"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["path"] == "<home>/.formation/init.json")
        .unwrap();
    assert_eq!(second_receipt["status"], "unchanged", "{second}");
    assert_eq!(second["changed"], json!(false), "{second}");
}

/// `formation init --provider antigravity` installs `assets/logo.svg` alongside the manifest
/// that references `"logo": "assets/logo.svg"`, and `formation uninstall --confirm` removes it.
#[test]
fn init_installs_and_uninstalls_antigravity_plugin_logo_asset() {
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.home();
    make_dir(&home.join(".gemini"), 0o755);

    let report = init(&root, &["--provider", "antigravity"]);
    assert_eq!(provider(&report, "antigravity")["status"], "installed");
    let plugin_dir = home.join(".gemini/config/plugins/formation");
    let manifest: Value = read_json(&plugin_dir.join("plugin.json"));
    assert_eq!(manifest["logo"], "assets/logo.svg", "{manifest}");
    let logo_path = plugin_dir.join("assets/logo.svg");
    assert_eq!(
        std::fs::read(&logo_path).unwrap(),
        std::fs::read(Path::new(PLUGIN).join("assets/logo.svg")).unwrap()
    );

    let removed = uninstall(&root, &home, &["--confirm"]);
    assert_eq!(removed["changed"], true, "{removed}");
    assert!(!logo_path.exists());
    assert!(!plugin_dir.join("assets").exists());
}
