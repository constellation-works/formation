//! Ownership across successive payloads, using disposable configuration and receipt files.
#![expect(clippy::unwrap_used, reason = "fixture failures should panic")]
#![expect(
    clippy::disallowed_methods,
    reason = "tests set up and inspect disposable configuration"
)]
#![expect(
    clippy::disallowed_types,
    reason = "tests re-run the test binary as a bounded child fixture"
)]

use cw_testkit::TempRoot;
use formation_store::scaffold;
use serde_json::{Value, json};
use std::path::Path;
use std::time::{Duration, Instant};

use crate::app::init::{Command, HookProvider, Payload, install};
use crate::composition::InitRoots;

/// Disposable HOME with a second spelling of it, and installs of the codex provider.
struct Alias {
    _root: cw_testkit::TempRoot,
    direct: InitRoots,
    aliased: InitRoots,
}

impl Alias {
    fn new() -> Self {
        let root = cw_testkit::TempRoot::new("FORMATION").unwrap();
        let base = root.path().to_path_buf();
        let home = base.join("home");
        let alias = base.join("home-link");
        scaffold::ensure_dir(&base, &home).unwrap();
        std::os::unix::fs::symlink(&home, &alias).unwrap();
        let roots_at = |at: &Path| InitRoots {
            formation: at.join("formation"),
            claude: at.join("claude"),
            codex: at.join("codex"),
            agents_skills: at.join(".agents").join("skills"),
            gemini: at.join("gemini"),
        };
        let (direct, aliased) = (roots_at(&home), roots_at(&alias));
        scaffold::ensure_dir(&home, &direct.codex).unwrap();
        Self {
            _root: root,
            direct,
            aliased,
        }
    }

    fn go(roots: &InitRoots, skill: &[(&str, &[u8])], command: &str) -> Result<(), cw_base::Error> {
        let hooks = json!({"hooks":{"Stop":[{"hooks":[{"type":"command","command":command}]}]}})
            .to_string();
        let cmd = Command {
            providers: vec![HookProvider::Codex],
            payload: Payload {
                skill,
                claude_hooks: "{}",
                codex_hooks: &hooks,
                antigravity_hooks: b"{}",
                antigravity_manifest: b"{}",
                antigravity_logo: b"<svg/>",
            },
            version: "test",
            duty_example: b"[duty.global]\n",
        };
        install(roots, &cmd).map(|_| ())
    }

    /// Make the codex hook write fail, or fail visibly if permissions cannot enforce it.
    fn lock_hooks(&self) {
        let permissions = |mode| std::os::unix::fs::PermissionsExt::from_mode(mode);
        std::fs::set_permissions(&self.direct.codex, permissions(0o555)).unwrap();
        let probe = self.direct.codex.join("probe");
        match std::fs::write(&probe, b"") {
            Ok(()) => {
                std::fs::remove_file(&probe).unwrap();
                self.unlock_hooks();
                panic!(
                    "cannot exercise partial-install retry: process can write to a 0555 directory"
                );
            }
            Err(error) => assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied),
        }
    }

    fn unlock_hooks(&self) {
        let permissions = |mode| std::os::unix::fs::PermissionsExt::from_mode(mode);
        std::fs::set_permissions(&self.direct.codex, permissions(0o755)).unwrap();
    }
}

/// A re-executed test binary that is reaped on drop, so a hung child fails the
/// test at the deadline instead of blocking the suite.
struct BoundedChild(Option<std::process::Child>);

impl BoundedChild {
    fn wait_within(mut self, timeout: Duration) -> std::process::Output {
        let deadline = Instant::now() + timeout;
        loop {
            if self.0.as_mut().unwrap().try_wait().unwrap().is_some() {
                return self.0.take().unwrap().wait_with_output().unwrap();
            }
            assert!(
                Instant::now() < deadline,
                "child did not exit within {timeout:?}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for BoundedChild {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Restores `0o755` on the locked directory even when the test panics, so the
/// temporary directory stays removable.
struct RestorePermissions<'a> {
    path: &'a Path,
}

impl Drop for RestorePermissions<'_> {
    fn drop(&mut self) {
        let permissions = std::os::unix::fs::PermissionsExt::from_mode(0o755);
        let _ = std::fs::set_permissions(self.path, permissions);
    }
}

fn run(roots: &InitRoots, skill: &[(&str, &[u8])], hooks: &str) {
    let cmd = Command {
        providers: vec![HookProvider::Claude],
        payload: Payload {
            skill,
            claude_hooks: hooks,
            codex_hooks: hooks,
            antigravity_hooks: b"{}",
            antigravity_manifest: b"{}",
            antigravity_logo: b"<svg/>",
        },
        version: "test",
        duty_example: b"[duty.global]\n",
    };
    install(roots, &cmd).unwrap();
}

fn read_json(path: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

#[test]
fn matching_unowned_items_are_not_adopted_across_updates_and_retirement() {
    let root = cw_testkit::TempRoot::new("FORMATION").unwrap();
    let base = root.path();
    let roots = InitRoots {
        formation: base.join("formation"),
        claude: base.join("claude"),
        codex: base.join("codex"),
        agents_skills: base.join("skills"),
        gemini: base.join("gemini"),
    };
    let skill = roots.claude.join("skills/formation");
    scaffold::ensure_dir(base, &skill).unwrap();
    scaffold::write(&skill.join("existing.md"), b"old", 0o644).unwrap();
    scaffold::write(&skill.join("existing-retired.md"), b"old", 0o644).unwrap();
    let hook_path = roots.claude.join("settings.json");
    let old = json!({"hooks":[{"type":"command","command":"existing"}]});
    let written = json!({"hooks":[{"type":"command","command":"written"}]});
    let retired = json!({"hooks":[{"type":"command","command":"retired"}]});
    scaffold::write(
        &hook_path,
        json!({"hooks":{"Stop":[old],"Existing":[old]}})
            .to_string()
            .as_bytes(),
        0o600,
    )
    .unwrap();
    let first =
        json!({"hooks":{"Stop":[old, written],"Retire":[retired],"Existing":[old]}}).to_string();
    let initial: &[(&str, &[u8])] = &[
        ("existing.md", b"old"),
        ("existing-retired.md", b"old"),
        ("written.md", b"old"),
        ("written-retired.md", b"old"),
    ];
    run(&roots, initial, &first);
    let receipt = read_json(&roots.formation.join("init.json"));
    let files = receipt["providers"]["claude"]["files"].as_object().unwrap();
    assert!(!files.contains_key(skill.join("existing.md").to_str().unwrap()));
    assert!(!files.contains_key(skill.join("existing-retired.md").to_str().unwrap()));
    assert!(files.contains_key(skill.join("written.md").to_str().unwrap()));
    let owned = &receipt["providers"]["claude"]["hooks"][hook_path.to_str().unwrap()];
    assert_eq!(owned["Stop"], json!([written]));
    assert!(owned.get("Existing").is_none());
    assert_eq!(
        read_json(&hook_path)["hooks"]["Stop"],
        json!([old, written])
    );

    let replacement = json!({"hooks":[{"type":"command","command":"new"}]});
    let second = json!({"hooks":{"Stop":[replacement]}}).to_string();
    run(
        &roots,
        &[("existing.md", b"new"), ("written.md", b"new")],
        &second,
    );
    assert_eq!(std::fs::read(skill.join("existing.md")).unwrap(), b"old");
    assert_eq!(
        std::fs::read(skill.join("existing-retired.md")).unwrap(),
        b"old"
    );
    assert_eq!(std::fs::read(skill.join("written.md")).unwrap(), b"new");
    assert!(!skill.join("written-retired.md").exists());
    assert_eq!(
        read_json(&hook_path)["hooks"],
        json!({"Stop":[old, replacement],"Existing":[old]})
    );
    run(&roots, &[], r#"{"hooks":{}}"#);
    assert_eq!(std::fs::read(skill.join("existing.md")).unwrap(), b"old");
    assert!(!skill.join("written.md").exists());
    assert_eq!(
        read_json(&hook_path)["hooks"],
        json!({"Stop":[old],"Existing":[old]})
    );
}

/// A failure after an owned file changed through an alias of HOME leaves one digest for the
/// file, so a retry through the original spelling still updates it and keeps real edits.
#[test]
fn partial_failure_through_an_alias_keeps_the_new_digest_authoritative() {
    const PHASE: &str = "FORMATION_INIT_TEST_PHASE";
    if let Ok(phase) = std::env::var(PHASE) {
        let (bytes, hook) = match phase.as_str() {
            "initial" => (b"v1".as_slice(), "one"),
            "partial" | "retry" => (b"v2".as_slice(), "two"),
            "upgrade" => (b"v3".as_slice(), "two"),
            _ => panic!("unknown phase: {phase}"),
        };
        let hooks =
            json!({"hooks":{"Stop":[{"hooks":[{"type":"command","command":hook}]}]}}).to_string();
        let cmd = Command {
            providers: vec![HookProvider::Codex],
            payload: Payload {
                skill: &[("a.md", bytes), ("b.md", bytes)],
                claude_hooks: "{}",
                codex_hooks: &hooks,
                antigravity_hooks: b"{}",
                antigravity_manifest: b"{}",
                antigravity_logo: b"<svg/>",
            },
            version: "test",
            duty_example: b"[duty.global]\n",
        };
        let result = crate::app::init::exec(&crate::Env::from_process(), cmd, |result| result);
        if phase == "partial" {
            assert_eq!(result.unwrap_err().code(), "init_file");
        } else {
            result.unwrap();
        }
        return;
    }

    let root = TempRoot::new("FORMATION").unwrap();
    let direct = root.path().join("home");
    let aliased = root.path().join("home-link");
    scaffold::ensure_dir(root.path(), &direct).unwrap();
    std::os::unix::fs::symlink(&direct, &aliased).unwrap();
    let codex = direct.join(".codex");
    scaffold::ensure_dir(&direct, &codex).unwrap();
    let go = |home: &Path, phase: &str| {
        let module = module_path!().split_once("::").unwrap().1;
        let test = format!(
            "{module}::partial_failure_through_an_alias_keeps_the_new_digest_authoritative"
        );
        let mut command = std::process::Command::new(std::env::current_exe().unwrap());
        command
            .args(["--exact", &test, "--nocapture"])
            .env("HOME", home)
            .env(PHASE, phase)
            .env_remove("FORMATION_HOME")
            .env_remove("CODEX_HOME")
            .env_remove("CLAUDE_CONFIG_DIR")
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        let output =
            BoundedChild(Some(command.spawn().unwrap())).wait_within(Duration::from_secs(60));
        assert!(
            output.status.success(),
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
    };
    go(&direct, "initial");
    {
        let permissions = |mode| std::os::unix::fs::PermissionsExt::from_mode(mode);
        std::fs::set_permissions(&codex, permissions(0o555)).unwrap();
        let _restore = RestorePermissions { path: &codex };
        let probe = codex.join("probe");
        match std::fs::write(&probe, b"") {
            Ok(()) => {
                // A privileged user can write to a 0555 directory, so the
                // failure cannot be staged.
                std::fs::remove_file(&probe).unwrap();
                return;
            }
            Err(error) => assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied),
        }
        go(&aliased, "partial");
    }

    let skill = direct.join(".agents/skills/formation");
    assert_eq!(std::fs::read(skill.join("a.md")).unwrap(), b"v2");
    let receipt = read_json(&direct.join(".formation/init.json"));
    let owned = &receipt["providers"]["codex"];
    let files = owned["files"].as_object().unwrap();
    assert_eq!(files.len(), 2, "{receipt}");
    let physical = direct.canonicalize().unwrap();
    for name in ["a.md", "b.md"] {
        let key = physical.join(".agents/skills/formation").join(name);
        assert!(files.contains_key(key.to_str().unwrap()), "{receipt}");
    }
    assert_eq!(owned["hooks"].as_object().unwrap().len(), 1, "{receipt}");

    go(&direct, "retry");
    std::fs::write(skill.join("b.md"), b"mine").unwrap();
    go(&direct, "upgrade");
    assert_eq!(std::fs::read(skill.join("a.md")).unwrap(), b"v3");
    assert_eq!(std::fs::read(skill.join("b.md")).unwrap(), b"mine");
}

#[test]
fn a_provider_failure_and_an_unsaved_receipt_are_reported_together() {
    let temp = TempRoot::new("FORMATION").unwrap();
    let home = temp.home();
    let roots = InitRoots {
        formation: home.join("formation"),
        claude: home.join("claude"),
        codex: home.join("codex"),
        agents_skills: home.join("skills"),
        gemini: home.join("gemini"),
    };
    scaffold::ensure_dir(&home, &roots.codex).unwrap();
    let hooks_for = |command: &str| {
        json!({"hooks":{"Stop":[{"hooks":[{"type":"command","command":command}]}]}}).to_string()
    };
    let go = |skill: &[(&str, &[u8])], hooks: &str| {
        let cmd = Command {
            providers: vec![HookProvider::Codex],
            payload: Payload {
                skill,
                claude_hooks: "{}",
                codex_hooks: hooks,
                antigravity_hooks: b"{}",
                antigravity_manifest: b"{}",
                antigravity_logo: b"<svg/>",
            },
            version: "test",
            duty_example: b"[duty.global]\n",
        };
        install(&roots, &cmd)
    };
    go(&[("a.md", b"v1")], &hooks_for("one")).unwrap();
    let receipt_before = std::fs::read(roots.formation.join("init.json")).unwrap();

    // The skill still writes; the hook document and the receipt cannot.
    let permissions = |mode| std::os::unix::fs::PermissionsExt::from_mode(mode);
    std::fs::set_permissions(&roots.codex, permissions(0o555)).unwrap();
    std::fs::set_permissions(&roots.formation, permissions(0o555)).unwrap();
    let probe = roots.formation.join("probe");
    if std::fs::write(&probe, b"").is_ok() {
        // A privileged user can write the directories, so the failure cannot be staged.
        std::fs::remove_file(&probe).unwrap();
        return;
    }
    let failed = go(&[("a.md", b"v2")], &hooks_for("two"));
    std::fs::set_permissions(&roots.codex, permissions(0o755)).unwrap();
    std::fs::set_permissions(&roots.formation, permissions(0o755)).unwrap();

    let error = failed.unwrap_err();
    let message = error.to_string();
    let receipt_path = roots.formation.join("init.json");
    assert_eq!(error.code(), "init_file", "{message}");
    assert!(
        message.contains(&format!(
            "cannot create a temporary file in {}",
            roots.codex.display()
        )),
        "the provider cause is missing: {message}"
    );
    assert!(
        message.contains(&format!(
            "the receipt {} could not be saved",
            receipt_path.display()
        )),
        "the receipt path and failure are missing: {message}"
    );
    assert!(
        message.contains("remove those files and rerun formation init"),
        "the recovery guidance is missing: {message}"
    );
    // The skill file was rewritten but the receipt still holds the old digest.
    let skill = roots.agents_skills.join("formation").join("a.md");
    assert_eq!(std::fs::read(&skill).unwrap(), b"v2");
    assert_eq!(std::fs::read(&receipt_path).unwrap(), receipt_before);
}

/// A distinct shipped path that a user replaced with a leaf symlink to another shipped file
/// keeps its digest through a partial failure, so the retry upgrades it once restored.
#[test]
fn partial_failure_keeps_the_digest_of_a_leaf_symlinked_sibling() {
    let fixture = Alias::new();
    let (direct, aliased) = (&fixture.direct, &fixture.aliased);
    Alias::go(direct, &[("a.md", b"a-v1"), ("b.md", b"b-v1")], "one").unwrap();
    let skill = direct.agents_skills.join("formation");
    let aside = skill.join("b.orig");
    std::fs::rename(skill.join("b.md"), &aside).unwrap();
    std::os::unix::fs::symlink(skill.join("a.md"), skill.join("b.md")).unwrap();
    fixture.lock_hooks();
    assert!(Alias::go(aliased, &[("a.md", b"a-v2"), ("b.md", b"b-v2")], "two").is_err());
    fixture.unlock_hooks();
    assert_eq!(std::fs::read(skill.join("a.md")).unwrap(), b"a-v2");

    let receipt = read_json(&direct.formation.join("init.json"));
    let files = receipt["providers"]["codex"]["files"].as_object().unwrap();
    assert_eq!(files.len(), 2, "{receipt}");
    let b_key = direct.agents_skills.join("formation/b.md");
    let a_key = aliased.agents_skills.join("formation/a.md");
    assert!(files.contains_key(b_key.to_str().unwrap()), "{receipt}");
    assert!(files.contains_key(a_key.to_str().unwrap()), "{receipt}");

    std::fs::remove_file(skill.join("b.md")).unwrap();
    std::fs::rename(&aside, skill.join("b.md")).unwrap();
    Alias::go(direct, &[("a.md", b"a-v2"), ("b.md", b"b-v2")], "two").unwrap();
    assert_eq!(std::fs::read(skill.join("b.md")).unwrap(), b"b-v2");
}
