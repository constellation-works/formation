//! Ownership across successive payloads, using disposable configuration and receipt files.
#![expect(clippy::unwrap_used, reason = "fixture failures should panic")]
#![expect(
    clippy::disallowed_methods,
    reason = "tests set up and inspect disposable configuration"
)]

use formation_store::scaffold;
use serde_json::{Value, json};
use std::path::Path;

use crate::app::init::{Command, HookProvider, Payload, install};
use crate::composition::InitRoots;

fn run(roots: &InitRoots, skill: &[(&str, &[u8])], hooks: &str) {
    let cmd = Command {
        providers: vec![HookProvider::Claude],
        payload: Payload {
            skill,
            claude_hooks: hooks,
            codex_hooks: hooks,
            antigravity_hooks: b"{}",
            antigravity_manifest: b"{}",
        },
        version: "test",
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
    let root = cw_testkit::TempRoot::new("FORMATION").unwrap();
    let base = root.path();
    let home = base.join("home");
    let alias = base.join("home-link");
    scaffold::ensure_dir(base, &home).unwrap();
    std::os::unix::fs::symlink(&home, &alias).unwrap();
    let roots_at = |at: &Path| InitRoots {
        formation: at.join("formation"),
        claude: at.join("claude"),
        codex: at.join("codex"),
        agents_skills: at.join("skills"),
        gemini: at.join("gemini"),
    };
    let (direct, aliased) = (roots_at(&home), roots_at(&alias));
    scaffold::ensure_dir(&home, &direct.codex).unwrap();
    let hooks_for = |command: &str| {
        json!({"hooks":{"Stop":[{"hooks":[{"type":"command","command":command}]}]}}).to_string()
    };
    let go = |roots: &InitRoots, skill: &[(&str, &[u8])], hooks: &str| {
        let cmd = Command {
            providers: vec![HookProvider::Codex],
            payload: Payload {
                skill,
                claude_hooks: "{}",
                codex_hooks: hooks,
                antigravity_hooks: b"{}",
                antigravity_manifest: b"{}",
            },
            version: "test",
        };
        install(roots, &cmd)
    };
    go(
        &direct,
        &[("a.md", b"v1"), ("b.md", b"v1")],
        &hooks_for("one"),
    )
    .unwrap();

    let permissions = |mode| std::os::unix::fs::PermissionsExt::from_mode(mode);
    std::fs::set_permissions(&direct.codex, permissions(0o555)).unwrap();
    let probe = direct.codex.join("probe");
    if std::fs::write(&probe, b"").is_ok() {
        // A privileged user can write the directory, so the failure cannot be staged.
        std::fs::remove_file(&probe).unwrap();
        return;
    }
    assert!(
        go(
            &aliased,
            &[("a.md", b"v2"), ("b.md", b"v2")],
            &hooks_for("two")
        )
        .is_err()
    );
    std::fs::set_permissions(&direct.codex, permissions(0o755)).unwrap();

    let skill = direct.agents_skills.join("formation");
    assert_eq!(std::fs::read(skill.join("a.md")).unwrap(), b"v2");
    let receipt = read_json(&direct.formation.join("init.json"));
    let owned = &receipt["providers"]["codex"];
    let files = owned["files"].as_object().unwrap();
    assert_eq!(files.len(), 2, "{receipt}");
    for name in ["a.md", "b.md"] {
        let via_alias = aliased.agents_skills.join("formation").join(name);
        assert!(files.contains_key(via_alias.to_str().unwrap()), "{receipt}");
    }
    assert_eq!(owned["hooks"].as_object().unwrap().len(), 1, "{receipt}");

    go(
        &direct,
        &[("a.md", b"v2"), ("b.md", b"v2")],
        &hooks_for("two"),
    )
    .unwrap();
    std::fs::write(skill.join("b.md"), b"mine").unwrap();
    go(
        &direct,
        &[("a.md", b"v3"), ("b.md", b"v3")],
        &hooks_for("two"),
    )
    .unwrap();
    assert_eq!(std::fs::read(skill.join("a.md")).unwrap(), b"v3");
    assert_eq!(std::fs::read(skill.join("b.md")).unwrap(), b"mine");
}
