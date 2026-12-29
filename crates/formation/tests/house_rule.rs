//! Integration tests for `formation house load`, `formation house check`, `formation rule list`
//! and `formation rule show`.
#![allow(
    clippy::unwrap_used,
    reason = "integration tests panic on unexpected setup errors"
)]

mod support;

use cw_testkit::TempRoot;
use formation_core::app::grant::MAX_RULE_WORKSPACES;
use formation_store::contract::{NewRule, RuleLifetime, RuleOrigin};
use serde_json::{Value, json};
use std::process::Output;
use std::time::Duration;
use unicode_width::UnicodeWidthStr;

use support::SpawnedChild;
use support::staffed;

/// Runs the built binary through the bounded owner, which reaps the child on
/// unwind and caps the wait and the capture. Input arrives as a file when the
/// command reads stdin and as no standard input otherwise.
/// The session the opening colonel `0-colonel` joins and applies the roster from.
const COLONEL_SESSION: (&str, &str) = ("CLAUDE_CODE_SESSION_ID", "sess-0-colonel");

/// The common case, which each fixture changes.
const PAGE_RULE: PageRule = PageRule {
    id: "",
    text: "",
    to: "all",
    workspaces: "all",
    about: "drain",
    origin: RuleOrigin::House,
    instead_of: "",
};

/// A rule as the page tests write it. A list of names is one space-separated text.
struct PageRule {
    id: &'static str,
    text: &'static str,
    to: &'static str,
    workspaces: &'static str,
    about: &'static str,
    origin: RuleOrigin,
    instead_of: &'static str,
}

fn home(root: &TempRoot) -> std::path::PathBuf {
    root.path().join("formation-home")
}

fn run(root: &TempRoot, args: &[&str], stdin: Option<&[u8]>) -> Output {
    run_env(root, args, stdin, &[])
}

fn run_env(root: &TempRoot, args: &[&str], stdin: Option<&[u8]>, env: &[(&str, &str)]) -> Output {
    let mut cmd = root.command(env!("CARGO_BIN_EXE_formation"));
    cmd.env("FORMATION_HOME", home(root));
    cmd.args(args);
    for (key, value) in env {
        cmd.env(key, value);
    }
    match stdin {
        Some(bytes) => support::output_with_input(&mut cmd, root.path(), bytes),
        None => SpawnedChild::spawn(&mut cmd).wait_within(Duration::from_secs(10)),
    }
}

fn ok_json(root: &TempRoot, args: &[&str]) -> Value {
    let out = run(root, args, None);
    assert!(
        out.status.success(),
        "{args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

fn ok_text(root: &TempRoot, args: &[&str]) -> String {
    let out = run(root, args, None);
    assert!(
        out.status.success(),
        "{args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn err_code(root: &TempRoot, args: &[&str], stdin: Option<&[u8]>) -> String {
    let out = run(root, args, stdin);
    assert_eq!(out.status.code(), Some(1), "{args:?} should be refused");
    assert!(out.stdout.is_empty(), "{args:?} wrote stdout on refusal");
    let doc: Value = serde_json::from_slice(&out.stderr).unwrap();
    doc["code"].as_str().unwrap().to_owned()
}

fn roster() -> Value {
    json!({
        "version": 2,
        "seats": [
            {"name": "0-colonel", "role": "colonel", "host": "claude-desktop"},
            {
                "name": "orbit-lt",
                "role": "lieutenant",
                "workspace": "orbit",
                "host": "codex-desktop",
                "reports_to": "0-colonel"
            },
            {
                "name": "site-lt",
                "role": "lieutenant",
                "workspace": "site",
                "host": "codex-desktop",
                "reports_to": "0-colonel"
            },
            {
                "name": "docs-lt",
                "role": "lieutenant",
                "workspace": "docs",
                "host": "codex-desktop",
                "reports_to": "0-colonel"
            },
            {
                "name": "orbit-1-sgt",
                "role": "sergeant",
                "workspace": "orbit",
                "host": "codex-desktop",
                "reports_to": "orbit-lt"
            }
        ],
        "routes": []
    })
}

fn setup_group() -> (TempRoot, String) {
    let root = TempRoot::new("FORMATION").unwrap();
    let group = "g-1".to_owned();
    staffed::join(&home(&root), &group, "0-colonel", Some(COLONEL_SESSION.1));
    for seat in ["orbit-lt", "site-lt", "docs-lt", "orbit-1-sgt"] {
        staffed::join(&home(&root), &group, seat, None);
    }
    staffed::apply(&home(&root), &group, &roster());
    (root, group)
}

fn catalog_v2() -> Value {
    json!({
        "version": 2,
        "classes": [
            {
                "name": "wording",
                "covers": "Shared documentation wording fixes",
                "holder": "nobody"
            }
        ],
        "subjects": [
            {"name": "drain", "covers": "Starting, restarting and winding down drains"},
            {"name": "refresh", "covers": "Compacting and refreshing seat sessions"},
            {"name": "files", "covers": "Where scratch files and worktrees live"}
        ],
        "grants": [
            {
                "effect": "withhold",
                "to": "colonel",
                "class": "direction",
                "workspace": "all",
                "limit": "reversible workspace settings",
                "source": "advisor chat 2026-12-07"
            }
        ],
        "rules": [
            {
                "id": "general-starts-drains",
                "to": ["lieutenant", "colonel"],
                "about": ["drain"],
                "rule": "The general starts and restarts drains; say once that one is needed.",
                "source": "colonel chat 2026-12-07"
            },
            {
                "id": "lieutenant-starts-drains",
                "to": ["lieutenant"],
                "workspace": ["site", "docs"],
                "about": ["drain"],
                "rule": "Start and restart your workspace drain yourself; tell the colonel.",
                "source": "colonel chat 2026-12-07",
                "instead_of": ["general-starts-drains"]
            },
            {
                "id": "compact-not-clear",
                "to": ["colonel"],
                "about": ["refresh"],
                "rule": "Compact your session; never clear it.",
                "source": "colonel chat 2026-12-07",
                "beside": ["refresh-without-asking"]
            },
            {
                "id": "colonel-site-deploy",
                "to": ["colonel"],
                "workspace": ["site"],
                "about": ["drain"],
                "rule": "Coordinate site drains with release windows.",
                "source": "colonel chat 2026-12-07"
            },
            {
                "id": "no-files-in-home",
                "to": "all",
                "about": ["files"],
                "rule": "Write no scratch files in the home directory.",
                "source": "colonel chat 2026-12-07",
                "enforced_by": "host sandbox"
            },
            {
                "id": "future-ws-rule",
                "to": ["lieutenant"],
                "workspace": ["archived"],
                "about": ["files"],
                "rule": "Archive logs before closing.",
                "source": "colonel chat 2026-12-07"
            }
        ]
    })
}

fn house_load(root: &TempRoot, group: &str, doc: &Value) -> Output {
    let bytes = serde_json::to_vec(doc).unwrap();
    run(
        root,
        &["house", "load", "--group", group, "--as", "0-colonel"],
        Some(&bytes),
    )
}

#[test]
fn house_load_replaces_all_four_and_supports_v1_and_v2() {
    let (root, group) = setup_group();

    // No catalog loaded yet: rule list reports an empty list cleanly.
    let empty = ok_json(&root, &["rule", "list", "--group", &group, "--json"]);
    assert_eq!(empty["rules"], json!([]));

    // Add a day grant to verify house loads leave day grants untouched.
    ok_json(
        &root,
        &[
            "grant",
            "add",
            "--group",
            &group,
            "--as",
            "0-colonel",
            "--to",
            "orbit-lt",
            "--class",
            "operator",
            "--workspace",
            "orbit",
            "--source",
            "day chat",
        ],
    );

    // Load v2 catalog via `formation house load`.
    let out = house_load(&root, &group, &catalog_v2());
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.stderr.is_empty());
    let loaded: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(loaded["loaded"], true);
    assert_eq!(loaded["version"], 2);
    assert_eq!(loaded["classes"], 1);
    assert_eq!(loaded["subjects"], 3);
    assert_eq!(loaded["grants"], 1);
    assert_eq!(loaded["rules"], 6);
    assert_eq!(loaded["unchanged"], false);
    assert_eq!(loaded["unstaffed_workspaces"], json!(["archived"]));
    assert_eq!(loaded["warnings"], json!([]));

    // Reloading the identical catalog is a no-op.
    let again = house_load(&root, &group, &catalog_v2());
    assert!(again.status.success());
    let again_json: Value = serde_json::from_slice(&again.stdout).unwrap();
    assert_eq!(again_json["unchanged"], true);
    assert_eq!(again_json["replaced"], 0);
    assert_eq!(again_json["rules_replaced"], 0);

    // Replace with a v1 grants file via `formation house load`: clears v2 rules & subjects
    // and replaces house grants/classes while keeping day grants intact.
    let v1 = json!({
        "version": 1,
        "grants": [
            {
                "effect": "withhold",
                "to": "colonel",
                "class": "release",
                "workspace": "all",
                "source": "v1 chat"
            }
        ]
    });
    let v1_bytes = serde_json::to_vec(&v1).unwrap();
    let v1_out = run(
        &root,
        &["house", "load", "--group", &group, "--as", "0-colonel"],
        Some(&v1_bytes),
    );
    assert!(v1_out.status.success());
    let v1_loaded: Value = serde_json::from_slice(&v1_out.stdout).unwrap();
    assert_eq!(v1_loaded["version"], 1);
    assert_eq!(v1_loaded["grants"], 1);
    assert_eq!(v1_loaded["rules"], 0);
    assert_eq!(v1_loaded["replaced"], 1);
    assert_eq!(v1_loaded["rules_replaced"], 6);

    let active_rules = ok_json(&root, &["rule", "list", "--group", &group, "--json"]);
    assert_eq!(active_rules["rules"], json!([]));
    let retired_rules = ok_json(
        &root,
        &["rule", "list", "--group", &group, "--retired", "--json"],
    );
    assert_eq!(retired_rules["rules"].as_array().unwrap().len(), 6);

    // Day grant survived; house grant was replaced; house class `wording` was withdrawn.
    let grants = ok_json(&root, &["grant", "list", "--group", &group, "--json"]);
    assert_eq!(grants["grants"].as_array().unwrap().len(), 2);
    assert_eq!(
        err_code(
            &root,
            &[
                "grant",
                "check",
                "--group",
                &group,
                "--seat",
                "0-colonel",
                "--class",
                "wording"
            ],
            None
        ),
        "unknown_class"
    );

    // `formation house load` also loads a version 2 catalog again.
    let v2_bytes = serde_json::to_vec(&catalog_v2()).unwrap();
    let alias_out = run(
        &root,
        &["house", "load", "--group", &group, "--as", "0-colonel"],
        Some(&v2_bytes),
    );
    assert!(alias_out.status.success());
    let alias_json: Value = serde_json::from_slice(&alias_out.stdout).unwrap();
    assert_eq!(alias_json["version"], 2);
    assert_eq!(alias_json["rules"], 6);
}

#[test]
fn closed_group_refuses_house_load_without_changes_or_mail() {
    let (root, group) = setup_group();
    assert!(house_load(&root, &group, &catalog_v2()).status.success());

    staffed::close(&home(&root), &group, "0-colonel");

    let grants_before = ok_json(&root, &["grant", "list", "--group", &group, "--json"]);
    let classes_before = ok_json(
        &root,
        &[
            "grant", "list", "--group", &group, "--by", "class", "--json",
        ],
    );
    let rules_before = ok_json(&root, &["rule", "list", "--group", &group, "--json"]);
    let retired_before = ok_json(
        &root,
        &["rule", "list", "--group", &group, "--retired", "--json"],
    );
    let seats = ["0-colonel", "orbit-lt", "site-lt", "docs-lt", "orbit-1-sgt"];
    let mail = || seats.map(|seat| staffed::unread(&home(&root), &group, seat));
    let mail_before = mail();

    let mut replacement = catalog_v2();
    replacement["classes"][0]["name"] = json!("renamed");
    replacement["subjects"][0]["covers"] = json!("Changed subject description");
    replacement["grants"][0]["class"] = json!("release");
    replacement["rules"][0]["rule"] = json!("A replacement rule.");
    let replacement = serde_json::to_vec(&replacement).unwrap();
    let checked = run(&root, &["house", "check", "--json"], Some(&replacement));
    assert!(
        checked.status.success(),
        "{}",
        String::from_utf8_lossy(&checked.stderr)
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&checked.stdout).unwrap()["version"],
        2
    );

    assert_eq!(
        err_code(
            &root,
            &["house", "load", "--group", &group, "--as", "0-colonel"],
            Some(&replacement),
        ),
        "group_state",
        "house load must refuse a closed group",
    );

    assert_eq!(
        ok_json(&root, &["grant", "list", "--group", &group, "--json"]),
        grants_before
    );
    assert_eq!(
        ok_json(
            &root,
            &[
                "grant", "list", "--group", &group, "--by", "class", "--json"
            ]
        ),
        classes_before
    );
    assert_eq!(
        ok_json(&root, &["rule", "list", "--group", &group, "--json"]),
        rules_before
    );
    assert_eq!(
        ok_json(
            &root,
            &["rule", "list", "--group", &group, "--retired", "--json"]
        ),
        retired_before
    );
    assert_eq!(mail(), mail_before);
}

#[test]
fn partial_reload_preserves_other_sections_and_notifies_only_for_authority_changes() {
    let (root, group) = setup_group();
    let mut catalog = catalog_v2();
    assert!(house_load(&root, &group, &catalog).status.success());
    let grants_before = ok_json(&root, &["grant", "list", "--group", &group, "--json"]);
    let inbox_before = ok_json(
        &root,
        &["mail", "inbox", "--group", &group, "--as", "0-colonel"],
    );

    catalog["rules"][0]["rule"] = json!("The general alone starts drains.");
    let out = house_load(&root, &group, &catalog);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let result: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(result["unchanged"], false);
    assert_eq!(result["replaced"], 0);
    assert_eq!(result["rules_replaced"], 6);
    assert_eq!(result["notified"], json!([]));
    assert_eq!(
        ok_json(&root, &["grant", "list", "--group", &group, "--json"]),
        grants_before
    );
    assert_eq!(
        ok_json(
            &root,
            &["mail", "inbox", "--group", &group, "--as", "0-colonel"]
        ),
        inbox_before
    );
    let rule_before = ok_json(
        &root,
        &[
            "rule",
            "show",
            "general-starts-drains",
            "--group",
            &group,
            "--json",
        ],
    );
    assert_eq!(rule_before["rule"], "The general alone starts drains.");

    catalog["subjects"][0]["covers"] = json!("Drain operations and lifecycle");
    let out = house_load(&root, &group, &catalog);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let result: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(result["unchanged"], false);
    assert_eq!(result["replaced"], 0);
    assert_eq!(result["rules_replaced"], 0);
    assert_eq!(result["notified"], json!([]));
    assert_eq!(
        ok_json(&root, &["grant", "list", "--group", &group, "--json"]),
        grants_before
    );
    assert_eq!(
        ok_json(
            &root,
            &["mail", "inbox", "--group", &group, "--as", "0-colonel"]
        ),
        inbox_before
    );
    assert_eq!(
        ok_json(
            &root,
            &[
                "rule",
                "show",
                "general-starts-drains",
                "--group",
                &group,
                "--json"
            ]
        ),
        rule_before
    );

    catalog["grants"][0]["class"] = json!("release");
    let bytes = serde_json::to_vec(&catalog).unwrap();
    let out = run(
        &root,
        &["house", "load", "--group", &group, "--as", "0-colonel"],
        Some(&bytes),
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let result: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(result["replaced"], 1);
    assert_eq!(result["rules_replaced"], 0);
    assert_eq!(result["notified"], json!(["0-colonel"]));
    assert_ne!(
        ok_json(&root, &["grant", "list", "--group", &group, "--json"]),
        grants_before
    );
    assert_eq!(
        ok_json(
            &root,
            &[
                "rule",
                "show",
                "general-starts-drains",
                "--group",
                &group,
                "--json"
            ]
        ),
        rule_before
    );
}

#[test]
fn house_check_and_load_share_structural_refusals() {
    let (root, group) = setup_group();
    let ok_bytes = serde_json::to_vec(&catalog_v2()).unwrap();
    let check_human = run(&root, &["house", "check"], Some(&ok_bytes));
    assert!(check_human.status.success());
    assert_eq!(
        String::from_utf8(check_human.stdout).unwrap(),
        "version 2: 1 classes, 3 subjects, 1 grants, 6 rules\n"
    );
    let check_json = run(&root, &["house", "check", "--json"], Some(&ok_bytes));
    assert!(check_json.status.success());
    let doc: Value = serde_json::from_slice(&check_json.stdout).unwrap();
    assert_eq!(
        doc,
        json!({"version": 2, "classes": 1, "subjects": 3, "grants": 1, "rules": 6})
    );

    // Load a valid catalog first so we can verify every refused load leaves the group unchanged.
    assert!(house_load(&root, &group, &catalog_v2()).status.success());
    let before = ok_json(&root, &["rule", "list", "--group", &group, "--json"]);
    let grants_before = ok_json(&root, &["grant", "list", "--group", &group, "--json"]);

    let long_text = "z".repeat(241);
    let over_workspaces: Vec<String> = (1..=MAX_RULE_WORKSPACES + 1)
        .map(|index| format!("ws-{index:02}"))
        .collect();
    let refused = [
        (json!({"version": 4}), "unknown_grants_version"),
        (json!({"version": 1, "rules": []}), "invalid_grants_file"),
        (
            json!({"version": 2, "subjects": [{"name": "bad name", "covers": "x"}]}),
            "invalid_subject",
        ),
        (
            json!({"version": 2, "subjects": [
                {"name": "drain", "covers": "x"}, {"name": "drain", "covers": "y"}
            ]}),
            "subject_exists",
        ),
        (
            json!({"version": 2, "subjects": [{"name": "drain", "covers": "x"}],
                "rules": [{"id": "self", "to": ["colonel"], "about": ["drain"],
                    "rule": "One.", "source": "s", "instead_of": ["self"]}]}),
            "invalid_rule",
        ),
        (
            json!({"version": 2, "subjects": [{"name": "drain", "covers": "x"}],
                "rules": [{"id": "empty", "to": ["colonel"], "workspace": [],
                    "about": ["drain"], "rule": "One.", "source": "s"}]}),
            "invalid_workspace",
        ),
        (
            json!({"version": 1, "grants": [{
                "effect": "withhold", "to": "bad seat!", "class": "direction", "source": "s"
            }]}),
            "unknown_holder",
        ),
        (
            json!({"version": 1, "grants": [{
                "effect": "withhold", "to": "general", "class": "direction", "source": "s"
            }]}),
            "unknown_holder",
        ),
        (
            json!({"version": 2, "grants": [{
                "effect": "withhold", "to": "general", "class": "direction", "source": "s"
            }]}),
            "unknown_holder",
        ),
        (
            json!({
                "version": 2,
                "subjects": [{"name": "drain", "covers": "x", "class": "operator"}]
            }),
            "invalid_grants_file",
        ),
        (
            json!({
                "version": 2,
                "subjects": [{"name": "drain", "covers": "x"}],
                "rules": [
                    {
                        "id": "dup",
                        "to": ["colonel"],
                        "about": ["drain"],
                        "rule": "One.",
                        "source": "s"
                    },
                    {
                        "id": "dup",
                        "to": ["colonel"],
                        "about": ["drain"],
                        "rule": "Two.",
                        "source": "s"
                    }
                ]
            }),
            "rule_exists",
        ),
        (
            json!({
                "version": 2,
                "subjects": [{"name": "drain", "covers": "x"}],
                "rules": [{
                    "id": "bad-subj",
                    "to": ["colonel"],
                    "about": ["typo"],
                    "rule": "One.",
                    "source": "s"
                }]
            }),
            "unknown_subject",
        ),
        (
            json!({
                "version": 2,
                "subjects": [{"name": "drain", "covers": "x"}],
                "rules": [{
                    "id": "bad-rank",
                    "to": ["bad seat!"],
                    "about": ["drain"],
                    "rule": "One.",
                    "source": "s"
                }]
            }),
            "unknown_rank",
        ),
        (
            json!({
                "version": 2,
                "subjects": [{"name": "drain", "covers": "x"}],
                "rules": [{
                    "id": "general-rank",
                    "to": ["general"],
                    "about": ["drain"],
                    "rule": "One.",
                    "source": "s"
                }]
            }),
            "unknown_rank",
        ),
        (
            json!({
                "version": 2,
                "subjects": [{"name": "drain", "covers": "x"}],
                "rules": [{
                    "id": "multiline",
                    "to": ["colonel"],
                    "about": ["drain"],
                    "rule": "a\nb",
                    "source": "s"
                }]
            }),
            "rule_too_long",
        ),
        (
            json!({
                "version": 2,
                "subjects": [{"name": "drain", "covers": "x"}],
                "rules": [{
                    "id": "too-long",
                    "to": ["colonel"],
                    "about": ["drain"],
                    "rule": long_text,
                    "source": "s"
                }]
            }),
            "rule_too_long",
        ),
        (
            json!({
                "version": 2,
                "subjects": [{"name": "drain", "covers": "x"}],
                "rules": [{
                    "id": "too-many-workspaces",
                    "to": ["colonel"],
                    "workspace": over_workspaces,
                    "about": ["drain"],
                    "rule": "One.",
                    "source": "s"
                }]
            }),
            "invalid_workspace",
        ),
    ];

    for (document, expected) in refused {
        let bytes = serde_json::to_vec(&document).unwrap();
        assert_eq!(
            err_code(&root, &["house", "check"], Some(&bytes)),
            expected,
            "house check: {document}"
        );
        assert_eq!(
            err_code(
                &root,
                &["house", "load", "--group", &group, "--as", "0-colonel"],
                Some(&bytes)
            ),
            expected,
            "house load: {document}"
        );
        assert_eq!(
            ok_json(&root, &["rule", "list", "--group", &group, "--json"]),
            before
        );
        assert_eq!(
            ok_json(&root, &["grant", "list", "--group", &group, "--json"]),
            grants_before
        );
    }

    let missing_holder = json!({"version": 1, "grants": [{
        "effect": "withhold", "to": "nobody-here", "class": "direction", "source": "s"
    }]});
    let bytes = serde_json::to_vec(&missing_holder).unwrap();
    assert!(
        run(&root, &["house", "check"], Some(&bytes))
            .status
            .success()
    );
    assert_eq!(
        err_code(
            &root,
            &["house", "load", "--group", &group, "--as", "0-colonel"],
            Some(&bytes)
        ),
        "unknown_holder"
    );
    assert_eq!(
        ok_json(&root, &["rule", "list", "--group", &group, "--json"]),
        before
    );
    assert_eq!(
        ok_json(&root, &["grant", "list", "--group", &group, "--json"]),
        grants_before
    );

    // Oversized stdin is refused with `house_input`.
    let oversized = vec![b' '; 256 * 1024 + 1];
    assert_eq!(
        err_code(&root, &["house", "check"], Some(&oversized)),
        "house_input"
    );
}

#[test]
fn general_targets_are_refused_as_reserved_not_as_a_roster_gap() {
    let (root, group) = setup_group();
    let grant = json!({"version": 2, "grants": [{
        "effect": "withhold", "to": "general", "class": "direction", "source": "s"
    }]});
    let rule = json!({
        "version": 2,
        "subjects": [{"name": "drain", "covers": "x"}],
        "rules": [{
            "id": "general-rank", "to": ["general"], "about": ["drain"],
            "rule": "One.", "source": "s"
        }]
    });
    for (document, code) in [(grant, "unknown_holder"), (rule, "unknown_rank")] {
        let bytes = serde_json::to_vec(&document).unwrap();
        let load = ["house", "load", "--group", &group, "--as", "0-colonel"];
        for args in [&["house", "check"][..], &load[..]] {
            let out = run(&root, args, Some(&bytes));
            assert_eq!(out.status.code(), Some(1), "{args:?}");
            let doc: Value = serde_json::from_slice(&out.stderr).unwrap();
            assert_eq!(doc["code"], code, "{args:?}");
            let message = doc["error"].as_str().unwrap();
            assert!(message.contains("reserved"), "{args:?}: {message}");
            assert!(message.contains("name a rank"), "{args:?}: {message}");
            assert!(!message.contains("applied roster"), "{args:?}: {message}");
        }
    }
}

#[test]
fn named_seats_are_checked_against_the_roster_only_on_load() {
    let (root, group) = setup_group();
    let mut catalog = catalog_v2();
    catalog["grants"][0]["to"] = json!("site-lt");
    catalog["rules"][0]["to"] = json!(["site-lt"]);
    let bytes = serde_json::to_vec(&catalog).unwrap();
    assert!(
        run(&root, &["house", "check"], Some(&bytes))
            .status
            .success()
    );
    assert!(house_load(&root, &group, &catalog).status.success());

    let v1 = json!({"version": 1, "grants": catalog["grants"]});
    let v1_bytes = serde_json::to_vec(&v1).unwrap();
    assert!(
        run(&root, &["house", "check"], Some(&v1_bytes))
            .status
            .success()
    );
    assert!(house_load(&root, &group, &v1).status.success());

    let (other, other_group) = setup_group();
    assert!(
        house_load(&other, &other_group, &catalog_v2())
            .status
            .success()
    );
    let mut without_seat = roster();
    without_seat["seats"]
        .as_array_mut()
        .unwrap()
        .retain(|seat| seat["name"] != "site-lt");
    staffed::apply(&home(&other), &other_group, &without_seat);
    let rules_before = ok_json(&other, &["rule", "list", "--group", &other_group, "--json"]);
    let grants_before = ok_json(
        &other,
        &["grant", "list", "--group", &other_group, "--json"],
    );
    for document in [&catalog, &v1] {
        let input = serde_json::to_vec(document).unwrap();
        assert_eq!(
            err_code(
                &other,
                &[
                    "house",
                    "load",
                    "--group",
                    &other_group,
                    "--as",
                    "0-colonel"
                ],
                Some(&input)
            ),
            "unknown_holder"
        );
    }
    catalog["grants"][0]["to"] = json!("colonel");
    let rule_only = serde_json::to_vec(&catalog).unwrap();
    assert_eq!(
        err_code(
            &other,
            &[
                "house",
                "load",
                "--group",
                &other_group,
                "--as",
                "0-colonel"
            ],
            Some(&rule_only)
        ),
        "unknown_rank"
    );
    assert_eq!(
        ok_json(&other, &["rule", "list", "--group", &other_group, "--json"]),
        rules_before
    );
    assert_eq!(
        ok_json(
            &other,
            &["grant", "list", "--group", &other_group, "--json"]
        ),
        grants_before
    );
    let reloaded = house_load(&other, &other_group, &catalog_v2());
    assert!(reloaded.status.success());
    let result: Value = serde_json::from_slice(&reloaded.stdout).unwrap();
    assert_eq!(result["unchanged"], true);
}

#[cfg(unix)]
#[test]
fn rules_a_seat_loaded_are_listed_as_relayed_and_the_generals_own_are_not() {
    let (root, group) = setup_group();
    let list = ["rule", "list", "--group", &group, "--relayed"];
    assert!(house_load(&root, &group, &catalog_v2()).status.success());

    let all = ok_json(&root, &["rule", "list", "--group", &group, "--json"]);
    let relayed = ok_json(&root, &[&list[..], &["--json"]].concat());
    assert!(!relayed["rules"].as_array().unwrap().is_empty());
    assert_eq!(relayed["rules"], all["rules"]);
    assert_eq!(relayed["rules"][0]["relayed_by"], "0-colonel");
    let id = relayed["rules"][0]["id"].as_str().unwrap();
    let shown = ok_text(&root, &["rule", "show", id, "--group", &group]);
    assert!(
        shown.contains("general, relayed by 0-colonel at "),
        "{shown}"
    );
    // Every list names the seat, whether or not it is narrowed to relayed rules.
    for args in [
        &list[..],
        &list[..4],
        &["rule", "list", "--group", &group, "--seat", "orbit-lt"],
    ] {
        let text = ok_text(&root, args);
        assert!(
            text.lines()
                .all(|line| line.ends_with("house, relayed by 0-colonel")),
            "{args:?}: {text}"
        );
    }
    let mut cmd = root.command(env!("CARGO_BIN_EXE_formation"));
    cmd.env("FORMATION_HOME", home(&root)).args(&list[..4]);
    let heading = support::on_terminal(cmd).stderr;
    assert!(heading.contains(", relayed by 0-colonel"), "{heading}");

    // The general loads another catalog from a terminal: those rules are his own.
    let mut own = catalog_v2();
    let dropped = own["rules"].as_array_mut().unwrap().pop().unwrap();
    for rule in own["rules"].as_array_mut().unwrap() {
        rule["source"] = json!("the general's file");
    }
    let mut cmd = root.command(env!("CARGO_BIN_EXE_formation"));
    cmd.env("FORMATION_HOME", home(&root))
        .args(["house", "load", "--group", &group]);
    let loaded =
        support::on_terminal_with_input(cmd, root.path(), &serde_json::to_vec(&own).unwrap());
    assert!(loaded.status.success(), "{}", loaded.stderr);
    let relayed = ok_json(&root, &[&list[..], &["--json"]].concat());
    assert_eq!(relayed["rules"], json!([]));
    let shown = ok_text(&root, &["rule", "show", id, "--group", &group]);
    assert!(shown.contains("general at "), "{shown}");
    assert!(!shown.contains("relayed"), "{shown}");
    let retired = ok_json(&root, &[&list[..], &["--retired", "--json"]].concat());
    assert_eq!(retired["rules"].as_array().unwrap().len(), 1, "{retired}");
    assert_eq!(retired["rules"][0]["id"], dropped["id"]);
    assert_eq!(retired["rules"][0]["relayed_by"], "0-colonel");
    assert_eq!(retired["rules"][0]["retired_by"], "general");
    assert_eq!(retired["rules"][0]["retirement_relayed_by"], Value::Null);
}

#[cfg(unix)]
#[test]
fn a_seat_loading_a_catalog_over_the_generals_rules_appears_under_relayed_retired() {
    let (root, group) = setup_group();
    let list = ["rule", "list", "--group", &group, "--relayed"];

    let mut own = catalog_v2();
    let rule_count = own["rules"].as_array().unwrap().len();
    let first_id = own["rules"][0]["id"].as_str().unwrap().to_owned();
    let mut cmd = root.command(env!("CARGO_BIN_EXE_formation"));
    cmd.env("FORMATION_HOME", home(&root))
        .args(["house", "load", "--group", &group]);
    let loaded =
        support::on_terminal_with_input(cmd, root.path(), &serde_json::to_vec(&own).unwrap());
    assert!(loaded.status.success(), "{}", loaded.stderr);

    assert_eq!(
        ok_json(&root, &[&list[..], &["--json"]].concat())["rules"],
        json!([])
    );
    assert_eq!(
        ok_json(&root, &[&list[..], &["--retired", "--json"]].concat())["rules"],
        json!([])
    );

    // The colonel loads a catalog with no rules, retiring every rule the general loaded.
    own["rules"] = json!([]);
    assert!(house_load(&root, &group, &own).status.success());

    let active = ok_json(&root, &[&list[..], &["--json"]].concat());
    assert_eq!(active["retired"], false);
    assert_eq!(active["rules"], json!([]));

    let retired = ok_json(&root, &[&list[..], &["--retired", "--json"]].concat());
    assert_eq!(retired["retired"], true);
    let retired_rules = retired["rules"].as_array().unwrap();
    assert_eq!(retired_rules.len(), rule_count, "{retired}");
    for rule in retired_rules {
        assert_eq!(rule["entered_by"], "general", "{rule}");
        assert_eq!(rule["relayed_by"], Value::Null, "{rule}");
        assert_eq!(rule["retired_by"], "0-colonel", "{rule}");
        assert_eq!(rule["retirement_relayed_by"], "0-colonel", "{rule}");
    }

    let piped = ok_text(&root, &[&list[..], &["--retired"]].concat());
    assert_eq!(piped.lines().count(), rule_count, "{piped}");
    assert!(
        piped
            .lines()
            .all(|line| line.ends_with("house, retirement relayed by 0-colonel")),
        "{piped}"
    );

    let mut cmd = root.command(env!("CARGO_BIN_EXE_formation"));
    cmd.env("FORMATION_HOME", home(&root))
        .args([&list[..], &["--retired"]].concat());
    let heading = support::on_terminal(cmd).stderr;
    assert!(
        heading.contains("retirement relayed by 0-colonel"),
        "{heading}"
    );
    assert!(!heading.contains(", relayed by "), "{heading}");

    let shown = ok_text(&root, &["rule", "show", &first_id, "--group", &group]);
    assert!(shown.contains("entered      general at "), "{shown}");
    assert!(
        shown.contains("retired      general, relayed by 0-colonel at "),
        "{shown}"
    );

    // Loading a replacement rule puts the new rule in `--relayed` and keeps the retirements in
    // `--relayed --retired`.
    own["rules"] = json!([
        {
            "id": "seat-replacement",
            "to": ["colonel"],
            "about": ["drain"],
            "rule": "Check with the general before starting a drain.",
            "source": "colonel chat 2026-12-28"
        }
    ]);
    assert!(house_load(&root, &group, &own).status.success());

    let active = ok_json(&root, &[&list[..], &["--json"]].concat());
    assert_eq!(active["rules"].as_array().unwrap().len(), 1, "{active}");
    assert_eq!(active["rules"][0]["id"], "seat-replacement");
    assert_eq!(active["rules"][0]["relayed_by"], "0-colonel");
    assert_eq!(active["rules"][0]["retirement_relayed_by"], Value::Null);

    let retired = ok_json(&root, &[&list[..], &["--retired", "--json"]].concat());
    assert_eq!(retired["rules"].as_array().unwrap().len(), rule_count);
}

#[test]
fn rule_list_and_show_bind_filter_and_format_per_design() {
    let (root, group) = setup_group();
    let mut catalog = catalog_v2();
    assert_eq!(catalog["rules"][2]["id"], "compact-not-clear");
    catalog["rules"][2]["rule"] = json!("Compact\u{202e} your\u{1b} \u{2066}session.");
    catalog["rules"][2]["source"] = json!("chief chat\u{2028}\u{202e} 2026-12-07");
    catalog["rules"][2]["enforced_by"] = json!("review\u{202e} log");
    assert!(house_load(&root, &group, &catalog).status.success());

    let seat_ids = |seat: &str, extra: &[&str]| -> Vec<String> {
        let mut args = vec!["rule", "list", "--group", &group, "--seat", seat, "--json"];
        args.extend_from_slice(extra);
        let doc = ok_json(&root, &args);
        doc["rules"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["id"].as_str().unwrap().to_owned())
            .collect()
    };

    // Design §12: rule for lieutenants in [site, docs] with instead_of binds site-lt & docs-lt
    // and replaces general-starts-drains there; orbit-lt keeps general-starts-drains.
    assert_eq!(
        seat_ids("site-lt", &[]),
        ["lieutenant-starts-drains", "no-files-in-home"]
    );
    assert_eq!(
        seat_ids("docs-lt", &[]),
        ["lieutenant-starts-drains", "no-files-in-home"]
    );
    assert_eq!(
        seat_ids("orbit-lt", &[]),
        ["general-starts-drains", "no-files-in-home"]
    );
    assert_eq!(seat_ids("orbit-1-sgt", &[]), ["no-files-in-home"]);

    // `--about` narrows to matching subject.
    assert_eq!(
        seat_ids("site-lt", &["--about", "drain"]),
        ["lieutenant-starts-drains"]
    );
    assert_eq!(
        seat_ids("orbit-lt", &["--about", "drain"]),
        ["general-starts-drains"]
    );

    // Cross-group seat (`0-colonel`) lists workspace-specific rules under the workspace name, and
    // `--workspace` narrows to one.
    let colonel_text = ok_text(
        &root,
        &["rule", "list", "--group", &group, "--seat", "0-colonel"],
    );
    assert!(
        colonel_text.contains("general-starts-drains"),
        "{colonel_text}"
    );
    assert!(
        colonel_text.contains(r"compact-not-clear  Compact\u{202e} your\u{1b} \u{2066}session."),
        "{colonel_text}"
    );
    assert!(
        colonel_text.contains("\nsite:\ncolonel-site-deploy"),
        "{colonel_text}"
    );
    assert!(
        !colonel_text.contains("lieutenant-starts-drains"),
        "{colonel_text}"
    );

    let colonel_site = seat_ids("0-colonel", &["--workspace", "site"]);
    assert_eq!(
        colonel_site,
        [
            "general-starts-drains",
            "compact-not-clear",
            "colonel-site-deploy",
            "no-files-in-home"
        ]
    );
    let colonel_orbit = seat_ids("0-colonel", &["--workspace", "orbit"]);
    assert_eq!(
        colonel_orbit,
        [
            "general-starts-drains",
            "compact-not-clear",
            "no-files-in-home"
        ]
    );

    // `rule show <id>` prints one rule's full record in human and JSON modes.
    let show_text = ok_text(
        &root,
        &[
            "rule",
            "show",
            "lieutenant-starts-drains",
            "--group",
            &group,
        ],
    );
    assert!(show_text.contains("rule         lieutenant-starts-drains, house (standing)"));
    assert!(show_text.contains("workspace    site, docs"));
    assert!(show_text.contains("instead_of   general-starts-drains"));
    let show_json = ok_json(
        &root,
        &[
            "rule",
            "show",
            "no-files-in-home",
            "--group",
            &group,
            "--json",
        ],
    );
    assert_eq!(show_json["enforced_by"], "host sandbox");
    assert_eq!(show_json["for"], "standing");
    assert_eq!(show_json["origin"], "house");

    // Human `rule show` escapes direction marks, separators and controls in the text, source and
    // enforced_by, as `rule list` does for the text; JSON keeps the stored values.
    let compact_text = ok_text(
        &root,
        &["rule", "show", "compact-not-clear", "--group", &group],
    );
    assert!(
        compact_text.contains(r"text         Compact\u{202e} your\u{1b} \u{2066}session."),
        "{compact_text}"
    );
    assert!(
        compact_text.contains(r"source       chief chat\u{2028}\u{202e} 2026-12-07"),
        "{compact_text}"
    );
    assert!(
        compact_text.contains(r"enforced_by  review\u{202e} log"),
        "{compact_text}"
    );
    assert!(
        !compact_text.contains(['\u{1b}', '\u{202e}', '\u{2028}', '\u{2066}']),
        "{compact_text}"
    );
    let compact_json = ok_json(
        &root,
        &[
            "rule",
            "show",
            "compact-not-clear",
            "--group",
            &group,
            "--json",
        ],
    );
    assert_eq!(
        compact_json["rule"],
        "Compact\u{202e} your\u{1b} \u{2066}session."
    );
    assert_eq!(
        compact_json["source"],
        "chief chat\u{2028}\u{202e} 2026-12-07"
    );
    assert_eq!(compact_json["enforced_by"], "review\u{202e} log");

    assert_eq!(
        err_code(&root, &["rule", "show", "missing", "--group", &group], None),
        "unknown_rule"
    );
    assert_eq!(
        err_code(
            &root,
            &["rule", "list", "--group", &group, "--seat", "nobody"],
            None
        ),
        "unknown_seat"
    );
}

#[test]
fn cross_group_list_shows_a_scoped_exception_in_human_and_json_modes() {
    let (root, group) = setup_group();
    let doc = json!({
        "version": 2,
        "subjects": [{"name": "drain", "covers": "Drains"}],
        "rules": [
            {
                "id": "wide-drains",
                "to": ["colonel"],
                "about": ["drain"],
                "rule": "Start drains yourself.",
                "source": "chat 2026-12-07"
            },
            {
                "id": "site-drains",
                "to": ["colonel"],
                "workspace": ["site"],
                "about": ["drain"],
                "rule": "Ask the site lieutenant to start drains.",
                "source": "chat 2026-12-07",
                "instead_of": ["wide-drains"]
            }
        ]
    });
    assert!(house_load(&root, &group, &doc).status.success());

    let text = ok_text(
        &root,
        &["rule", "list", "--group", &group, "--seat", "0-colonel"],
    );
    assert!(text.starts_with("wide-drains  "), "{text}");
    assert!(
        text.contains("\nsite:\nsite-drains  Ask the site lieutenant"),
        "{text}"
    );
    assert!(text.contains("\n  not here: wide-drains\n"), "{text}");

    let json_list = ok_json(
        &root,
        &[
            "rule",
            "list",
            "--group",
            &group,
            "--seat",
            "0-colonel",
            "--json",
        ],
    );
    let ids: Vec<&str> = json_list["rules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["wide-drains", "site-drains"]);
    assert_eq!(json_list["by_workspace"]["site"][0]["id"], "site-drains");
    assert_eq!(
        json_list["suppressed_by_workspace"]["site"],
        json!(["wide-drains"])
    );

    let site = ok_json(
        &root,
        &[
            "rule",
            "list",
            "--group",
            &group,
            "--seat",
            "0-colonel",
            "--workspace",
            "site",
            "--json",
        ],
    );
    assert_eq!(site["rules"][0]["id"], "site-drains");
    assert_eq!(site["rules"].as_array().unwrap().len(), 1);
    let orbit = ok_json(
        &root,
        &[
            "rule",
            "list",
            "--group",
            &group,
            "--seat",
            "0-colonel",
            "--workspace",
            "orbit",
            "--json",
        ],
    );
    assert_eq!(orbit["rules"][0]["id"], "wide-drains");
    assert_eq!(orbit["rules"].as_array().unwrap().len(), 1);
}

#[test]
fn cross_group_list_joins_every_rule_a_workspace_replaces_on_one_line() {
    let (root, group) = setup_group();
    let doc = json!({
        "version": 2,
        "subjects": [{"name": "drain", "covers": "Drains"}],
        "rules": [
            {
                "id": "wide-drains",
                "to": ["colonel"],
                "about": ["drain"],
                "rule": "Start drains yourself.",
                "source": "chat 2026-12-07"
            },
            {
                "id": "wide-drains-too",
                "to": ["colonel"],
                "about": ["drain"],
                "rule": "Check the drain log.",
                "source": "chat 2026-12-07"
            },
            {
                "id": "site-drains",
                "to": ["colonel"],
                "workspace": ["site"],
                "about": ["drain"],
                "rule": "Ask the site lieutenant to start drains.",
                "source": "chat 2026-12-07",
                "instead_of": ["wide-drains", "wide-drains-too"]
            }
        ]
    });
    assert!(house_load(&root, &group, &doc).status.success());

    let text = ok_text(
        &root,
        &["rule", "list", "--group", &group, "--seat", "0-colonel"],
    );
    // Only the workspace with a rule of its own or a replaced rule gets a section.
    let sections: Vec<&str> = text.lines().filter(|line| line.ends_with(':')).collect();
    assert_eq!(sections, ["site:"], "{text}");
    assert!(
        text.contains("\nsite:\nsite-drains  Ask the site lieutenant"),
        "{text}"
    );
    // Both replaced rules share one suppression line, joined by commas.
    assert!(
        text.contains("\n  not here: wide-drains, wide-drains-too\n"),
        "{text}"
    );
}

#[test]
fn house_load_warns_past_32_rules_or_8_kb_and_permits_no_stage_2_surface() {
    let (root, group) = setup_group();

    // 33 short rules on the same subject for colonel: loads cleanly (NO stage 2 overlap refusal!)
    // and warns for `0-colonel` because count > 32.
    let rules_33: Vec<Value> = (1..=33)
        .map(|index| {
            json!({
                "id": format!("colonel-rule-{index:02}"),
                "to": ["colonel"],
                "about": ["drain"],
                "rule": format!("Standing direction number {index}."),
                "source": "chat 2026-12-07"
            })
        })
        .collect();
    let doc_33 = json!({
        "version": 2,
        "subjects": [{"name": "drain", "covers": "Drains"}],
        "rules": rules_33
    });
    let out_33 = house_load(&root, &group, &doc_33);
    assert!(out_33.status.success());
    let stderr_33 = String::from_utf8(out_33.stderr).unwrap();
    assert!(stderr_33.contains("warning: seat 0-colonel rule list has 33 rules"));
    let json_33: Value = serde_json::from_slice(&out_33.stdout).unwrap();
    assert_eq!(json_33["warnings"].as_array().unwrap().len(), 1);
    assert_eq!(json_33["warnings"][0]["seat"], "0-colonel");
    assert_eq!(json_33["warnings"][0]["rules"], 33);

    // 32 long rules (240 chars each) -> count is 32 (<= 32) but rendered bytes > 8192 -> warns!
    let long = "a".repeat(240);
    let rules_8kb: Vec<Value> = (1..=32)
        .map(|index| {
            json!({
                "id": format!("heavy-rule-{index:02}"),
                "to": ["colonel"],
                "about": ["drain"],
                "rule": long,
                "source": "chat 2026-12-07"
            })
        })
        .collect();
    let doc_8kb = json!({
        "version": 2,
        "subjects": [{"name": "drain", "covers": "Drains"}],
        "rules": rules_8kb
    });
    let out_8kb = house_load(&root, &group, &doc_8kb);
    assert!(out_8kb.status.success());
    let stderr_8kb = String::from_utf8(out_8kb.stderr).unwrap();
    assert!(stderr_8kb.contains("warning: seat 0-colonel rule list has 32 rules"));
    let json_8kb: Value = serde_json::from_slice(&out_8kb.stdout).unwrap();
    assert!(json_8kb["warnings"][0]["bytes"].as_u64().unwrap() > 8192);

    // A rule permits nothing (design §12).
    let permissive_rule = json!({
        "version": 2,
        "subjects": [{"name": "landing", "covers": "Landing pull requests"}],
        "rules": [{
            "id": "sgt-land-text",
            "to": ["sergeant"],
            "about": ["landing"],
            "rule": "A sergeant may land reviewed pull requests.",
            "source": "chat 2026-12-07"
        }]
    });
    assert!(house_load(&root, &group, &permissive_rule).status.success());
    assert_eq!(
        err_code(
            &root,
            &[
                "grant",
                "check",
                "--group",
                &group,
                "--seat",
                "orbit-1-sgt",
                "--class",
                "land"
            ],
            None
        ),
        "not_authorized"
    );

    // Stage 2 subcommands do not exist (exit 2 clap usage error).
    for sub in ["add", "retire"] {
        let out = run(&root, &["rule", sub], None);
        assert_eq!(
            out.status.code(),
            Some(2),
            "`rule {sub}` must not ship in stage 1"
        );
    }
}

#[test]
fn rule_commands_refuse_a_group_without_an_applied_roster() {
    let root = TempRoot::new("FORMATION").unwrap();
    let group = "g-1".to_owned();
    staffed::join(&home(&root), &group, "0-colonel", None);
    assert_eq!(
        err_code(&root, &["rule", "list", "--group", &group], None),
        "no_roster"
    );
    assert_eq!(
        err_code(&root, &["rule", "show", "any", "--group", &group], None),
        "no_roster"
    );
    let bytes = serde_json::to_vec(&catalog_v2()).unwrap();
    assert_eq!(
        err_code(
            &root,
            &["house", "load", "--group", &group, "--as", "0-colonel"],
            Some(&bytes)
        ),
        "no_roster"
    );
}

#[test]
fn multi_workspace_rule_preserves_scope_and_bounds_group_width() {
    let (root, group) = setup_group();
    let mut workspaces = vec!["site".to_owned(), "docs".to_owned()];
    for index in 3..=MAX_RULE_WORKSPACES {
        workspaces.push(format!("ws-{index:02}"));
    }

    let doc = json!({
        "version": 2,
        "subjects": [{"name": "drain", "covers": "Drains"}],
        "rules": [
            {
                "id": "general-starts-drains",
                "to": ["lieutenant", "colonel"],
                "about": ["drain"],
                "rule": "The general starts drains.",
                "source": "chat 2026-12-07"
            },
            {
                "id": "multi-ws-drains",
                "to": ["lieutenant", "colonel"],
                "workspace": workspaces,
                "about": ["drain"],
                "rule": "Coordinate workspace drains locally.",
                "source": "chat 2026-12-07",
                "instead_of": ["general-starts-drains"]
            }
        ]
    });

    let check_bytes = serde_json::to_vec(&doc).unwrap();
    assert!(
        run(&root, &["house", "check"], Some(&check_bytes))
            .status
            .success()
    );
    let out = house_load(&root, &group, &doc);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let loaded: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(loaded["warnings"].as_array().unwrap().len(), 1);
    assert_eq!(loaded["warnings"][0]["seat"], "0-colonel");
    assert_eq!(loaded["warnings"][0]["rules"], 2);
    assert!(loaded["warnings"][0]["bytes"].as_u64().unwrap() > 8192);

    // Scope correctness for unit seats and filtered colonel queries.
    let site_capt = ok_json(
        &root,
        &[
            "rule", "list", "--group", &group, "--seat", "site-lt", "--json",
        ],
    );
    assert_eq!(site_capt["rules"].as_array().unwrap().len(), 1);
    assert_eq!(site_capt["rules"][0]["id"], "multi-ws-drains");

    let orbit_capt = ok_json(
        &root,
        &[
            "rule", "list", "--group", &group, "--seat", "orbit-lt", "--json",
        ],
    );
    assert_eq!(orbit_capt["rules"].as_array().unwrap().len(), 1);
    assert_eq!(orbit_capt["rules"][0]["id"], "general-starts-drains");

    let colonel_site = ok_json(
        &root,
        &[
            "rule",
            "list",
            "--group",
            &group,
            "--seat",
            "0-colonel",
            "--workspace",
            "site",
            "--json",
        ],
    );
    assert_eq!(colonel_site["rules"].as_array().unwrap().len(), 1);
    assert_eq!(colonel_site["rules"][0]["id"], "multi-ws-drains");

    let colonel_orbit = ok_json(
        &root,
        &[
            "rule",
            "list",
            "--group",
            &group,
            "--seat",
            "0-colonel",
            "--workspace",
            "orbit",
            "--json",
        ],
    );
    assert_eq!(colonel_orbit["rules"].as_array().unwrap().len(), 1);
    assert_eq!(colonel_orbit["rules"][0]["id"], "general-starts-drains");

    // Unfiltered cross-group list preserves unique rules, workspace groups, and suppressions.
    let colonel = ok_json(
        &root,
        &[
            "rule",
            "list",
            "--group",
            &group,
            "--seat",
            "0-colonel",
            "--json",
        ],
    );
    let rule_ids: Vec<&str> = colonel["rules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["id"].as_str().unwrap())
        .collect();
    assert_eq!(rule_ids, ["general-starts-drains", "multi-ws-drains"]);
    assert_eq!(
        colonel["by_workspace"].as_object().unwrap().len(),
        MAX_RULE_WORKSPACES
    );
    assert_eq!(
        colonel["suppressed_by_workspace"]["ws-32"],
        json!(["general-starts-drains"])
    );

    let shown = ok_json(
        &root,
        &[
            "rule",
            "show",
            "multi-ws-drains",
            "--group",
            &group,
            "--json",
        ],
    );
    assert_eq!(shown["workspace"], json!(workspaces));
}

#[test]
fn toml_and_json_catalogs_share_check_load_and_refusal_semantics() {
    let (root, group) = setup_group();
    ok_json(
        &root,
        &[
            "grant",
            "add",
            "--group",
            &group,
            "--as",
            "0-colonel",
            "--to",
            "orbit-lt",
            "--class",
            "operator",
            "--workspace",
            "orbit",
            "--source",
            "shift",
        ],
    );
    for version in [1, 2] {
        let mut document = json!({"version": version, "grants": [
            {"effect":"withhold", "to":"colonel", "class":"release", "source":"synthetic"},
            {"effect":"withhold", "to":"lieutenant", "class":"land",
             "workspace":"site", "source":"synthetic"}
        ]});
        let mut toml = format!(
            "version = {version}\n[[grants]]\neffect = 'withhold'\nto = 'colonel'\nclass = 'release'\nsource = 'synthetic'\n[[grants]]\neffect = 'withhold'\nto = 'lieutenant'\nclass = 'land'\nworkspace = 'site'\nsource = 'synthetic'\n"
        );
        if version == 2 {
            document["subjects"] = json!([{"name":"example", "covers":"Example scope"}]);
            document["rules"] = json!([{
                "id":"example-rule", "rule":"Review the example.", "to":["lieutenant"],
                "workspace":["site", "docs"], "about":["example"], "source":"synthetic"
            }]);
            toml.push_str(concat!(
                "[[subjects]]\nname = 'example'\ncovers = 'Example scope'\n",
                "[[rules]]\nid = 'example-rule'\nrule = 'Review the example.'\n",
                "to = ['lieutenant']\nworkspace = ['site', 'docs']\n",
                "about = ['example']\nsource = 'synthetic'\n"
            ));
        }
        let json_bytes = serde_json::to_vec(&document).unwrap();
        let check_json = run(&root, &["house", "check", "--json"], Some(&json_bytes));
        let check_toml = run(&root, &["house", "check", "--json"], Some(toml.as_bytes()));
        assert!(check_json.status.success(), "{:?}", check_json);
        assert!(check_toml.status.success(), "{:?}", check_toml);
        assert_eq!(check_json.stdout, check_toml.stdout);
        let loaded = run(
            &root,
            &["house", "load", "--group", &group, "--as", "0-colonel"],
            Some(&json_bytes),
        );
        assert!(loaded.status.success(), "{:?}", loaded);
        let grants = ok_json(&root, &["grant", "list", "--group", &group, "--json"]);
        let rules = ok_json(&root, &["rule", "list", "--group", &group, "--json"]);
        let reload = run(
            &root,
            &["house", "load", "--group", &group, "--as", "0-colonel"],
            Some(toml.as_bytes()),
        );
        assert!(reload.status.success(), "{:?}", reload);
        assert_eq!(
            serde_json::from_slice::<Value>(&reload.stdout).unwrap()["unchanged"],
            true
        );
        assert_eq!(
            ok_json(&root, &["grant", "list", "--group", &group, "--json"]),
            grants
        );
        assert_eq!(
            ok_json(&root, &["rule", "list", "--group", &group, "--json"]),
            rules
        );
        assert!(
            grants["grants"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["origin"] == "room" && item["source"] == "shift")
        );
        if version == 2 {
            assert_eq!(rules["rules"][0]["workspace"], json!(["site", "docs"]));
        }
        let reload_json = run(
            &root,
            &["house", "load", "--group", &group, "--as", "0-colonel"],
            Some(&json_bytes),
        );
        assert_eq!(
            serde_json::from_slice::<Value>(&reload_json.stdout).unwrap()["unchanged"],
            true
        );
    }
    let grants = ok_json(&root, &["grant", "list", "--group", &group, "--json"]);
    let rules = ok_json(&root, &["rule", "list", "--group", &group, "--json"]);
    let oversized = vec![b' '; 256 * 1024 + 1];
    for input in [
        b"version = [".as_slice(),
        b"version = 4".as_slice(),
        b"version = 2\nversion = 2".as_slice(),
        concat!(
            "version = 2\n[[subjects]]\nname = 'x'\ncovers = 'x'\n",
            "[[subjects]]\nname = 'x'\ncovers = 'x'"
        )
        .as_bytes(),
        oversized.as_slice(),
    ] {
        for args in [
            vec!["house", "check", "--json"],
            vec!["house", "load", "--group", &group, "--as", "0-colonel"],
        ] {
            let out = run(&root, &args, Some(input));
            assert!(!out.status.success(), "{args:?}");
            assert_eq!(
                ok_json(&root, &["grant", "list", "--group", &group, "--json"]),
                grants
            );
            assert_eq!(
                ok_json(&root, &["rule", "list", "--group", &group, "--json"]),
                rules
            );
        }
    }
}

#[test]
fn house_check_and_load_read_version_three_and_refuse_procedure_sections() {
    let (root, group) = setup_group();
    let mut v3 = catalog_v2();
    v3["version"] = json!(3);
    let v3_bytes = serde_json::to_vec(&v3).unwrap();

    let check_human = run(&root, &["house", "check"], Some(&v3_bytes));
    assert!(check_human.status.success());
    assert_eq!(
        String::from_utf8(check_human.stdout).unwrap(),
        "version 3: 1 classes, 3 subjects, 1 grants, 6 rules\n"
    );
    let check_json = run(&root, &["house", "check", "--json"], Some(&v3_bytes));
    assert!(check_json.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&check_json.stdout).unwrap(),
        json!({"version": 3, "classes": 1, "subjects": 3, "grants": 1, "rules": 6})
    );

    let loaded_out = house_load(&root, &group, &v3);
    assert!(loaded_out.status.success());
    let loaded: Value = serde_json::from_slice(&loaded_out.stdout).unwrap();
    assert_eq!(loaded["version"], 3);
    assert_eq!(loaded["unchanged"], false);
    assert!(loaded.get("procedures").is_none(), "{loaded}");
    let reloaded: Value = serde_json::from_slice(&house_load(&root, &group, &v3).stdout).unwrap();
    assert_eq!(reloaded["unchanged"], true);

    // A catalog that still carries the removed procedure sections is refused whole.
    let grants = ok_json(&root, &["grant", "list", "--group", &group, "--json"]);
    let mut with_steps = v3;
    with_steps["procedure_steps"] = json!([
        {"id": "handoff", "instructions": "Record remaining work.", "evidence": "self_report"}
    ]);
    let with_steps = serde_json::to_vec(&with_steps).unwrap();
    for args in [
        vec!["house", "check"],
        vec!["house", "load", "--group", &group, "--as", "0-colonel"],
    ] {
        assert_eq!(
            err_code(&root, &args, Some(&with_steps)),
            "invalid_grants_file",
            "{args:?}"
        );
    }
    let toml = concat!(
        "version = 3\n[[procedures]]\nrole = \"colonel\"\nphase = \"close\"\n",
        "scope = \"seat\"\nsteps = [\"handoff\"]\n",
    );
    assert_eq!(
        err_code(&root, &["house", "check"], Some(toml.as_bytes())),
        "invalid_grants_file"
    );
    assert_eq!(
        ok_json(&root, &["grant", "list", "--group", &group, "--json"]),
        grants
    );
}

fn page_group(rules: &[PageRule]) -> TempRoot {
    let root = TempRoot::new("FORMATION").unwrap();
    staffed::apply(&home(&root), "shift", &roster());
    add_page_rules(&root, rules);
    root
}

fn add_page_rules(root: &TempRoot, rules: &[PageRule]) {
    let words =
        |text: &str| -> Vec<String> { text.split_whitespace().map(str::to_owned).collect() };
    staffed::write(&home(root), "shift", |tx| {
        for rule in rules {
            tx.rules().insert(&NewRule {
                id: rule.id,
                rule: rule.text,
                to: &words(rule.to),
                workspaces: &words(rule.workspaces),
                about: &words(rule.about),
                source: "a test",
                supersedes: &[],
                instead_of: &words(rule.instead_of),
                beside: &[],
                enforced_by: None,
                lifetime: RuleLifetime::Standing,
                origin: rule.origin,
                entered_by: None,
                entered_at: 1,
                entered_at_ns: 0,
            })?;
        }
        Ok(())
    });
}

fn page(root: &TempRoot, args: &[&str], columns: u16) -> support::OnTerminal {
    let mut cmd = root.command(env!("CARGO_BIN_EXE_formation"));
    cmd.env("FORMATION_HOME", home(root))
        .args(["rule", "list", "--group", "shift"])
        .args(args);
    let page = support::on_terminal_sized(cmd, columns);
    assert!(page.status.success(), "{args:?}: {}", page.stderr);
    page
}

/// `text` with every whitespace character removed, so a wrapped line break does not matter.
fn unspaced(text: &str) -> String {
    text.chars()
        .filter(|character| !character.is_whitespace())
        .collect()
}

#[cfg(unix)]
#[test]
fn rule_list_on_a_terminal_puts_full_text_under_each_subject() {
    let root = page_group(&[
        PageRule {
            id: "ask-first",
            text: "Ask before you start a drain, and say what it will do and when it will end.",
            ..PAGE_RULE
        },
        PageRule {
            id: "site-drains",
            text: "Start your own drain.",
            to: "lieutenant",
            workspaces: "site",
            about: "drain wake",
            origin: RuleOrigin::Day,
            instead_of: "ask-first",
        },
        PageRule {
            id: "loose-end",
            text: "Close what you open.\u{202e}",
            about: "",
            ..PAGE_RULE
        },
        PageRule {
            id: "ask-again",
            text: "Say when it ended.",
            about: "aftercare",
            ..PAGE_RULE
        },
    ]);

    let group = page(&root, &[], 60);
    assert_eq!(
        group.stdout,
        "\
aftercare
  ask-again
      Say when it ended.

drain
  ask-first
      Ask before you start a drain, and say what it will do
      and when it will end.
  site-drains
      Start your own drain.
      (entered for the day; for lieutenant; in site; instead
      of ask-first; also about wake)

no subject
  loose-end
      Close what you open.\\u{202e}
"
    );
    assert_eq!(
        group.stderr,
        "4 active rules in shift, from the house catalog unless
noted, for every seat unless noted


A rule's source and date: formation rule show <id>
"
    );

    // One seat's list leaves the audience out, because every rule on it binds the seat.
    let seat = page(&root, &["--seat", "site-lt", "--about", "drain"], 200);
    assert_eq!(
        seat.stdout,
        "drain\n  site-drains\n      Start your own drain.\n      \
         (instead of ask-first; also about wake)\n"
    );
    assert!(
        seat.stderr.starts_with(
            "1 active rule for site-lt in shift about drain, entered for the day, in site\n"
        ),
        "{}",
        seat.stderr
    );

    for columns in [6, 60, 80, 200] {
        let shown = page(&root, &[], columns).stdout;
        assert!(
            shown
                .lines()
                .all(|line| UnicodeWidthStr::width(line) <= columns.into()),
            "{shown}"
        );
        // A narrow page breaks words across lines, so the rule is compared without its spaces.
        assert!(
            unspaced(&shown).contains(&unspaced(
                "Ask before you start a drain, and say what it will do and when it will end."
            )),
            "{shown}"
        );
    }

    // A double-width glyph takes two columns, so on a two-column page it must still stand whole
    // on a line of its own, with no indent left to push it past the edge.
    let wide = page_group(&[PageRule {
        id: "wide",
        text: "界界界 界",
        ..PAGE_RULE
    }]);
    for columns in [2, 3, 6] {
        let shown = page(&wide, &[], columns).stdout;
        assert!(
            shown
                .lines()
                .all(|line| UnicodeWidthStr::width(line) <= columns.into()),
            "{shown}"
        );
        assert!(unspaced(&shown).contains("界界界界"), "{shown}");
    }

    let retired = page(&root, &["--retired"], 80);
    assert_eq!(
        (retired.stdout.as_str(), retired.stderr.as_str()),
        ("", "No retired rules in this group.\n")
    );
}

#[cfg(unix)]
#[test]
fn rule_list_heading_says_what_every_rule_shares() {
    let root = page_group(&[
        PageRule {
            id: "one",
            text: "First.",
            ..PAGE_RULE
        },
        PageRule {
            id: "two",
            text: "Second.",
            ..PAGE_RULE
        },
    ]);
    let shared = page(&root, &[], 80);
    assert_eq!(
        shared.stdout,
        "drain\n  one\n      First.\n  two\n      Second.\n"
    );
    let heading = "2 active rules in shift, from the house catalog, for every seat\n";
    assert!(shared.stderr.starts_with(heading), "{}", shared.stderr);

    // Seats read the list through a pipe, so the page never replaces it there.
    for format in ["auto", "human"] {
        let args = ["rule", "list", "--group", "shift"];
        let piped = run_env(&root, &args, None, &[("FORMATION_FORMAT", format)]);
        let lines = "one  to: all  First.  [drain]  house\ntwo  to: all  Second.  [drain]  house\n";
        assert_eq!(String::from_utf8(piped.stdout).unwrap(), lines, "{format}");
        assert!(piped.stderr.is_empty(), "{format}");
    }
}

/// The colonel works across workspaces, so its page says where each rule is in force.
#[cfg(unix)]
#[test]
fn a_colonels_rule_page_shows_each_record_once_and_where_it_applies() {
    let root = page_group(&[
        PageRule {
            id: "everywhere",
            text: "Ask first.",
            ..PAGE_RULE
        },
        PageRule {
            id: "two-places",
            text: "Report at noon.",
            workspaces: "orbit docs",
            about: "report",
            ..PAGE_RULE
        },
        PageRule {
            id: "both-kept",
            text: "Keep notes.",
            to: "colonel",
            workspaces: "orbit docs",
            about: "report",
            ..PAGE_RULE
        },
        PageRule {
            id: "orbit-own",
            text: "Report at six.",
            workspaces: "orbit",
            about: "clock",
            origin: RuleOrigin::Day,
            instead_of: "everywhere two-places",
            ..PAGE_RULE
        },
    ]);
    let seat = |extra: &[&str]| page(&root, &[&["--seat", "0-colonel"], extra].concat(), 200);
    let all = seat(&[]);
    assert_eq!(
        all.stdout,
        "\
clock
  orbit-own
      Report at six.
      (entered for the day; in orbit; instead of everywhere, two-places)

drain
  everywhere
      Ask first.
      (replaced in orbit)

report
  two-places
      Report at noon.
      (in docs; replaced in orbit)
  both-kept
      Keep notes.
      (in orbit, docs)
"
    );
    let first = |page: &support::OnTerminal| page.stderr.lines().next().unwrap().to_owned();
    assert_eq!(
        first(&all),
        "4 active rules for 0-colonel in shift, from the house catalog unless noted"
    );

    // The filter leaves out the section with the replacement, which still counts.
    let about = seat(&["--about", "report"]);
    assert!(
        about.stdout.contains("(in docs; replaced in orbit)"),
        "{}",
        about.stdout
    );
    assert_eq!(
        first(&about),
        "2 active rules for 0-colonel in shift about report, from the house catalog"
    );

    let orbit = seat(&["--workspace", "orbit"]);
    assert!(!orbit.stdout.contains("two-places\n"), "{}", orbit.stdout);
    assert!(!orbit.stdout.contains("in orbit"), "{}", orbit.stdout);
    assert_eq!(
        first(&orbit),
        "2 active rules for 0-colonel in shift, in orbit, from the house catalog unless noted"
    );

    // `everywhere` is replaced in orbit, which this list does not mark. The heading says only
    // what the rules declare, so it does not claim they hold in every workspace.
    let every = seat(&["--workspace", "all"]);
    assert_eq!(every.stdout, "drain\n  everywhere\n      Ask first.\n");
    assert_eq!(
        first(&every),
        "1 active rule for 0-colonel in shift, declared for all workspaces, from the house catalog"
    );
    let lieutenant = page(&root, &["--seat", "orbit-lt", "--workspace", "all"], 200);
    assert_eq!(
        first(&lieutenant),
        "1 active rule for orbit-lt in shift, declared for all workspaces, from the house catalog"
    );

    let group = page(&root, &["--workspace", "docs"], 200);
    assert_eq!(
        first(&group),
        "3 active rules in shift, in docs, from the house catalog, for every seat unless noted"
    );
}

#[cfg(unix)]
#[test]
fn retired_records_that_share_an_id_all_stand_on_a_seats_page() {
    let root = page_group(&[]);
    for (at, id, text, workspaces) in [
        (1, "ctl", "Old words.", "all"),
        (2, "ctl", "New words.", "all"),
        (3, "twin", "Same words.", "orbit docs"),
        (3, "twin", "Same words.", "orbit docs"),
        // Shares its ID with the two wider rules, and replaces neither of them.
        (4, "ctl", "Orbit words.", "orbit"),
    ] {
        add_page_rules(
            &root,
            &[PageRule {
                id,
                text,
                workspaces,
                ..PAGE_RULE
            }],
        );
        staffed::write(&home(&root), "shift", |tx| {
            tx.rules()
                .replace_house_rules(&[], Some("general"), at)
                .map(|_| ())
        });
    }
    let expected = [
        ("Old words.", 1),
        ("New words.", 1),
        ("Same words.", 2),
        ("Orbit words.", 1),
    ];
    let shown = page(&root, &["--seat", "0-colonel", "--retired"], 80);
    for (text, count) in expected {
        assert_eq!(
            shown.stdout.matches(text).count(),
            count,
            "{}",
            shown.stdout
        );
    }
    assert!(
        shown.stdout.contains("Orbit words.\n      (in orbit)\n"),
        "{}",
        shown.stdout
    );
    assert!(!shown.stdout.contains("replaced in"), "{}", shown.stdout);
    assert!(
        shown.stderr.starts_with("5 retired rules for 0-colonel"),
        "{}",
        shown.stderr
    );
    // `rule show <id>` reads one record per ID, the active one first and then the newest. Two
    // retired records share `ctl`, so the page must not point a reader there for a source or date.
    assert!(
        !shown.stderr.contains("formation rule show"),
        "{}",
        shown.stderr
    );
    let group = page(&root, &["--retired"], 80);
    assert!(
        !group.stderr.contains("formation rule show"),
        "{}",
        group.stderr
    );

    // Through a pipe, which is how a seat reads the list, and in JSON, the same five records.
    let piped = run(
        &root,
        &[
            "rule",
            "list",
            "--group",
            "shift",
            "--seat",
            "0-colonel",
            "--retired",
        ],
        None,
    );
    assert!(piped.status.success());
    let piped = String::from_utf8(piped.stdout).unwrap();
    // Each workspace section names every record it holds, so each twin stands under both.
    for (text, count) in [
        ("Old words.", 1),
        ("New words.", 1),
        ("Same words.", 4),
        ("Orbit words.", 1),
    ] {
        assert_eq!(piped.matches(text).count(), count, "{piped}");
    }
    let json = ok_json(
        &root,
        &[
            "rule",
            "list",
            "--group",
            "shift",
            "--seat",
            "0-colonel",
            "--retired",
            "--json",
        ],
    );
    let texts: Vec<&str> = json["rules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|rule| rule["rule"].as_str().unwrap())
        .collect();
    assert_eq!(texts.len(), 5, "{json}");
    for (text, count) in expected {
        assert_eq!(
            texts.iter().filter(|shown| **shown == text).count(),
            count,
            "{json}"
        );
    }
}
