//! Integration tests for `formation house load`, `formation house check`, `formation rule list`
//! and `formation rule show`.
#![allow(
    clippy::unwrap_used,
    reason = "integration tests panic on unexpected setup errors"
)]

mod support;

use cw_testkit::TempRoot;
use formation_core::app::grant::MAX_RULE_WORKSPACES;
use serde_json::{Value, json};
use std::process::Output;
use std::time::Duration;

use support::SpawnedChild;

/// Runs the built binary through the bounded owner, which reaps the child on
/// unwind and caps the wait and the capture. Input arrives as a file when the
/// command reads stdin and as no standard input otherwise.
/// The session the opening chief `0-chief` joins and applies the roster from.
const CHIEF_SESSION: (&str, &str) = ("CLAUDE_CODE_SESSION_ID", "sess-0-chief");

fn run(root: &TempRoot, args: &[&str], stdin: Option<&[u8]>) -> Output {
    run_env(root, args, stdin, &[])
}

fn run_env(root: &TempRoot, args: &[&str], stdin: Option<&[u8]>, env: &[(&str, &str)]) -> Output {
    let mut cmd = root.command(env!("CARGO_BIN_EXE_formation"));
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
            {"name": "0-chief", "role": "chief", "host": "claude-desktop"},
            {
                "name": "orbit-capt",
                "role": "captain",
                "workspace": "orbit",
                "host": "codex-desktop",
                "reports_to": "0-chief"
            },
            {
                "name": "site-capt",
                "role": "captain",
                "workspace": "site",
                "host": "codex-desktop",
                "reports_to": "0-chief"
            },
            {
                "name": "docs-capt",
                "role": "captain",
                "workspace": "docs",
                "host": "codex-desktop",
                "reports_to": "0-chief"
            },
            {
                "name": "orbit-1-sgt",
                "role": "sergeant",
                "workspace": "orbit",
                "host": "codex-desktop",
                "reports_to": "orbit-capt"
            }
        ],
        "routes": []
    })
}

fn setup_room() -> (TempRoot, String) {
    let root = TempRoot::new("FORMATION").unwrap();
    let room = root.path().join("room").to_str().unwrap().to_owned();
    let joined = run_env(
        &root,
        &["mail", "join", "0-chief", "--room", &room],
        None,
        &[CHIEF_SESSION],
    );
    assert!(joined.status.success());
    for seat in ["orbit-capt", "site-capt", "docs-capt", "orbit-1-sgt"] {
        ok_json(&root, &["mail", "join", seat, "--room", &room]);
    }
    let bytes = serde_json::to_vec(&roster()).unwrap();
    let out = run_env(
        &root,
        &["roster", "apply", "--room", &room],
        Some(&bytes),
        &[CHIEF_SESSION],
    );
    assert!(out.status.success());
    (root, room)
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
                "to": "chief",
                "class": "direction",
                "workspace": "all",
                "limit": "reversible workspace settings",
                "source": "advisor chat 2026-12-07"
            }
        ],
        "rules": [
            {
                "id": "admiral-starts-drains",
                "to": ["captain", "chief"],
                "about": ["drain"],
                "rule": "The admiral starts and restarts drains; say once that one is needed.",
                "source": "chief chat 2026-12-07"
            },
            {
                "id": "captain-starts-drains",
                "to": ["captain"],
                "workspace": ["site", "docs"],
                "about": ["drain"],
                "rule": "Start and restart your workspace drain yourself; tell the chief.",
                "source": "chief chat 2026-12-07",
                "instead_of": ["admiral-starts-drains"]
            },
            {
                "id": "compact-not-clear",
                "to": ["chief"],
                "about": ["refresh"],
                "rule": "Compact your session; never clear it.",
                "source": "chief chat 2026-12-07",
                "beside": ["refresh-without-asking"]
            },
            {
                "id": "chief-site-deploy",
                "to": ["chief"],
                "workspace": ["site"],
                "about": ["drain"],
                "rule": "Coordinate site drains with release windows.",
                "source": "chief chat 2026-12-07"
            },
            {
                "id": "no-files-in-home",
                "to": "all",
                "about": ["files"],
                "rule": "Write no scratch files in the home directory.",
                "source": "chief chat 2026-12-07",
                "enforced_by": "host sandbox"
            },
            {
                "id": "future-ws-rule",
                "to": ["captain"],
                "workspace": ["archived"],
                "about": ["files"],
                "rule": "Archive logs before closing.",
                "source": "chief chat 2026-12-07"
            }
        ]
    })
}

fn house_load(root: &TempRoot, room: &str, doc: &Value) -> Output {
    let bytes = serde_json::to_vec(doc).unwrap();
    run(
        root,
        &["house", "load", "--room", room, "--as", "0-chief"],
        Some(&bytes),
    )
}

#[test]
fn house_load_replaces_all_four_and_supports_v1_and_grant_load_alias() {
    let (root, room) = setup_room();

    // No catalog loaded yet: rule list reports an empty list cleanly.
    let empty = ok_json(&root, &["rule", "list", "--room", &room, "--json"]);
    assert_eq!(empty["rules"], json!([]));

    // Add a day grant to verify house loads leave day grants untouched.
    ok_json(
        &root,
        &[
            "grant",
            "add",
            "--room",
            &room,
            "--as",
            "0-chief",
            "--to",
            "orbit-capt",
            "--class",
            "operator",
            "--workspace",
            "orbit",
            "--source",
            "day chat",
        ],
    );

    // Load v2 catalog via `formation house load`.
    let out = house_load(&root, &room, &catalog_v2());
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
    let again = house_load(&root, &room, &catalog_v2());
    assert!(again.status.success());
    let again_json: Value = serde_json::from_slice(&again.stdout).unwrap();
    assert_eq!(again_json["unchanged"], true);
    assert_eq!(again_json["replaced"], 0);
    assert_eq!(again_json["rules_replaced"], 0);

    // Replace with a v1 grants file via `formation grant load` alias: clears v2 rules & subjects
    // and replaces house grants/classes while keeping day grants intact.
    let v1 = json!({
        "version": 1,
        "grants": [
            {
                "effect": "withhold",
                "to": "chief",
                "class": "release",
                "workspace": "all",
                "source": "v1 chat"
            }
        ]
    });
    let v1_bytes = serde_json::to_vec(&v1).unwrap();
    let v1_out = run(
        &root,
        &["grant", "load", "--room", &room, "--as", "0-chief"],
        Some(&v1_bytes),
    );
    assert!(v1_out.status.success());
    let v1_loaded: Value = serde_json::from_slice(&v1_out.stdout).unwrap();
    assert_eq!(v1_loaded["version"], 1);
    assert_eq!(v1_loaded["grants"], 1);
    assert_eq!(v1_loaded["rules"], 0);
    assert_eq!(v1_loaded["replaced"], 1);
    assert_eq!(v1_loaded["rules_replaced"], 6);

    let active_rules = ok_json(&root, &["rule", "list", "--room", &room, "--json"]);
    assert_eq!(active_rules["rules"], json!([]));
    let retired_rules = ok_json(
        &root,
        &["rule", "list", "--room", &room, "--retired", "--json"],
    );
    assert_eq!(retired_rules["rules"].as_array().unwrap().len(), 6);

    // Day grant survived; house grant was replaced; house class `wording` was withdrawn.
    let grants = ok_json(&root, &["grant", "list", "--room", &room, "--json"]);
    assert_eq!(grants["grants"].as_array().unwrap().len(), 2);
    assert_eq!(
        err_code(
            &root,
            &[
                "grant", "check", "--room", &room, "--seat", "0-chief", "--class", "wording"
            ],
            None
        ),
        "unknown_class"
    );

    // `formation grant load` also loads a version 2 catalog as an alias.
    let v2_bytes = serde_json::to_vec(&catalog_v2()).unwrap();
    let alias_out = run(
        &root,
        &["grant", "load", "--room", &room, "--as", "0-chief"],
        Some(&v2_bytes),
    );
    assert!(alias_out.status.success());
    let alias_json: Value = serde_json::from_slice(&alias_out.stdout).unwrap();
    assert_eq!(alias_json["version"], 2);
    assert_eq!(alias_json["rules"], 6);
}

#[test]
fn closed_room_refuses_house_and_grant_load_without_changes_or_mail() {
    let (root, room) = setup_room();
    assert!(house_load(&root, &room, &catalog_v2()).status.success());

    let closed = run_env(
        &root,
        &["roster", "close", "--room", &room],
        None,
        &[CHIEF_SESSION],
    );
    assert!(
        closed.status.success(),
        "{}",
        String::from_utf8_lossy(&closed.stderr)
    );

    let grants_before = ok_json(&root, &["grant", "list", "--room", &room, "--json"]);
    let classes_before = ok_json(
        &root,
        &["grant", "list", "--room", &room, "--by", "class", "--json"],
    );
    let rules_before = ok_json(&root, &["rule", "list", "--room", &room, "--json"]);
    let retired_before = ok_json(
        &root,
        &["rule", "list", "--room", &room, "--retired", "--json"],
    );
    let procedures_before = ok_json(&root, &["procedure", "list", "--room", &room, "--json"]);
    let seats = [
        "0-chief",
        "orbit-capt",
        "site-capt",
        "docs-capt",
        "orbit-1-sgt",
    ];
    let inboxes_before: Vec<_> = seats
        .iter()
        .map(|seat| ok_json(&root, &["mail", "inbox", "--room", &room, "--as", seat]))
        .collect();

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

    for command in ["house", "grant"] {
        assert_eq!(
            err_code(
                &root,
                &[command, "load", "--room", &room, "--as", "0-chief"],
                Some(&replacement),
            ),
            "room_closed",
            "{command} load must refuse a closed room",
        );
    }

    assert_eq!(
        ok_json(&root, &["grant", "list", "--room", &room, "--json"]),
        grants_before
    );
    assert_eq!(
        ok_json(
            &root,
            &["grant", "list", "--room", &room, "--by", "class", "--json"]
        ),
        classes_before
    );
    assert_eq!(
        ok_json(&root, &["rule", "list", "--room", &room, "--json"]),
        rules_before
    );
    assert_eq!(
        ok_json(
            &root,
            &["rule", "list", "--room", &room, "--retired", "--json"]
        ),
        retired_before
    );
    assert_eq!(
        ok_json(&root, &["procedure", "list", "--room", &room, "--json"]),
        procedures_before
    );
    let inboxes_after: Vec<_> = seats
        .iter()
        .map(|seat| ok_json(&root, &["mail", "inbox", "--room", &room, "--as", seat]))
        .collect();
    assert_eq!(inboxes_after, inboxes_before);
}

#[test]
fn partial_reload_preserves_other_sections_and_notifies_only_for_authority_changes() {
    let (root, room) = setup_room();
    let mut catalog = catalog_v2();
    assert!(house_load(&root, &room, &catalog).status.success());
    let grants_before = ok_json(&root, &["grant", "list", "--room", &room, "--json"]);
    let inbox_before = ok_json(
        &root,
        &["mail", "inbox", "--room", &room, "--as", "0-chief"],
    );

    catalog["rules"][0]["rule"] = json!("The admiral alone starts drains.");
    let out = house_load(&root, &room, &catalog);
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
        ok_json(&root, &["grant", "list", "--room", &room, "--json"]),
        grants_before
    );
    assert_eq!(
        ok_json(
            &root,
            &["mail", "inbox", "--room", &room, "--as", "0-chief"]
        ),
        inbox_before
    );
    let rule_before = ok_json(
        &root,
        &[
            "rule",
            "show",
            "admiral-starts-drains",
            "--room",
            &room,
            "--json",
        ],
    );
    assert_eq!(rule_before["rule"], "The admiral alone starts drains.");

    catalog["subjects"][0]["covers"] = json!("Drain operations and lifecycle");
    let out = house_load(&root, &room, &catalog);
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
        ok_json(&root, &["grant", "list", "--room", &room, "--json"]),
        grants_before
    );
    assert_eq!(
        ok_json(
            &root,
            &["mail", "inbox", "--room", &room, "--as", "0-chief"]
        ),
        inbox_before
    );
    assert_eq!(
        ok_json(
            &root,
            &[
                "rule",
                "show",
                "admiral-starts-drains",
                "--room",
                &room,
                "--json"
            ]
        ),
        rule_before
    );

    catalog["grants"][0]["class"] = json!("release");
    let bytes = serde_json::to_vec(&catalog).unwrap();
    let out = run(
        &root,
        &["house", "load", "--room", &room, "--as", "0-chief"],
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
    assert_eq!(result["notified"], json!(["0-chief"]));
    assert_ne!(
        ok_json(&root, &["grant", "list", "--room", &room, "--json"]),
        grants_before
    );
    assert_eq!(
        ok_json(
            &root,
            &[
                "rule",
                "show",
                "admiral-starts-drains",
                "--room",
                &room,
                "--json"
            ]
        ),
        rule_before
    );
}

#[test]
fn house_check_and_load_share_structural_refusals() {
    let (root, room) = setup_room();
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

    // Load a valid catalog first so we can verify every refused load leaves the room unchanged.
    assert!(house_load(&root, &room, &catalog_v2()).status.success());
    let before = ok_json(&root, &["rule", "list", "--room", &room, "--json"]);
    let grants_before = ok_json(&root, &["grant", "list", "--room", &room, "--json"]);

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
                "rules": [{"id": "self", "to": ["chief"], "about": ["drain"],
                    "rule": "One.", "source": "s", "instead_of": ["self"]}]}),
            "invalid_rule",
        ),
        (
            json!({"version": 2, "subjects": [{"name": "drain", "covers": "x"}],
                "rules": [{"id": "empty", "to": ["chief"], "workspace": [],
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
                "effect": "withhold", "to": "admiral", "class": "direction", "source": "s"
            }]}),
            "unknown_holder",
        ),
        (
            json!({"version": 2, "grants": [{
                "effect": "withhold", "to": "admiral", "class": "direction", "source": "s"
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
                        "to": ["chief"],
                        "about": ["drain"],
                        "rule": "One.",
                        "source": "s"
                    },
                    {
                        "id": "dup",
                        "to": ["chief"],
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
                    "to": ["chief"],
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
                    "id": "admiral-rank",
                    "to": ["admiral"],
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
                    "to": ["chief"],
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
                    "to": ["chief"],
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
                    "to": ["chief"],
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
                &["house", "load", "--room", &room, "--as", "0-chief"],
                Some(&bytes)
            ),
            expected,
            "house load: {document}"
        );
        assert_eq!(
            ok_json(&root, &["rule", "list", "--room", &room, "--json"]),
            before
        );
        assert_eq!(
            ok_json(&root, &["grant", "list", "--room", &room, "--json"]),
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
            &["house", "load", "--room", &room, "--as", "0-chief"],
            Some(&bytes)
        ),
        "unknown_holder"
    );
    assert_eq!(
        ok_json(&root, &["rule", "list", "--room", &room, "--json"]),
        before
    );
    assert_eq!(
        ok_json(&root, &["grant", "list", "--room", &room, "--json"]),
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
fn admiral_targets_are_refused_as_reserved_not_as_a_roster_gap() {
    let (root, room) = setup_room();
    let grant = json!({"version": 2, "grants": [{
        "effect": "withhold", "to": "admiral", "class": "direction", "source": "s"
    }]});
    let rule = json!({
        "version": 2,
        "subjects": [{"name": "drain", "covers": "x"}],
        "rules": [{
            "id": "admiral-rank", "to": ["admiral"], "about": ["drain"],
            "rule": "One.", "source": "s"
        }]
    });
    for (document, code) in [(grant, "unknown_holder"), (rule, "unknown_rank")] {
        let bytes = serde_json::to_vec(&document).unwrap();
        let load = ["house", "load", "--room", &room, "--as", "0-chief"];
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
    let (root, room) = setup_room();
    let mut catalog = catalog_v2();
    catalog["grants"][0]["to"] = json!("site-capt");
    catalog["rules"][0]["to"] = json!(["site-capt"]);
    let bytes = serde_json::to_vec(&catalog).unwrap();
    assert!(
        run(&root, &["house", "check"], Some(&bytes))
            .status
            .success()
    );
    assert!(house_load(&root, &room, &catalog).status.success());

    let v1 = json!({"version": 1, "grants": catalog["grants"]});
    let v1_bytes = serde_json::to_vec(&v1).unwrap();
    assert!(
        run(&root, &["house", "check"], Some(&v1_bytes))
            .status
            .success()
    );
    assert!(house_load(&root, &room, &v1).status.success());

    let (other, other_room) = setup_room();
    assert!(
        house_load(&other, &other_room, &catalog_v2())
            .status
            .success()
    );
    let mut without_seat = roster();
    without_seat["seats"]
        .as_array_mut()
        .unwrap()
        .retain(|seat| seat["name"] != "site-capt");
    let roster_bytes = serde_json::to_vec(&without_seat).unwrap();
    assert!(
        run_env(
            &other,
            &["roster", "apply", "--room", &other_room],
            Some(&roster_bytes),
            &[CHIEF_SESSION]
        )
        .status
        .success()
    );
    let rules_before = ok_json(&other, &["rule", "list", "--room", &other_room, "--json"]);
    let grants_before = ok_json(&other, &["grant", "list", "--room", &other_room, "--json"]);
    for document in [&catalog, &v1] {
        let input = serde_json::to_vec(document).unwrap();
        assert_eq!(
            err_code(
                &other,
                &["house", "load", "--room", &other_room, "--as", "0-chief"],
                Some(&input)
            ),
            "unknown_holder"
        );
    }
    catalog["grants"][0]["to"] = json!("chief");
    let rule_only = serde_json::to_vec(&catalog).unwrap();
    assert_eq!(
        err_code(
            &other,
            &["house", "load", "--room", &other_room, "--as", "0-chief"],
            Some(&rule_only)
        ),
        "unknown_rank"
    );
    assert_eq!(
        ok_json(&other, &["rule", "list", "--room", &other_room, "--json"]),
        rules_before
    );
    assert_eq!(
        ok_json(&other, &["grant", "list", "--room", &other_room, "--json"]),
        grants_before
    );
    let reloaded = house_load(&other, &other_room, &catalog_v2());
    assert!(reloaded.status.success());
    let result: Value = serde_json::from_slice(&reloaded.stdout).unwrap();
    assert_eq!(result["unchanged"], true);
}

#[test]
fn rule_list_and_show_bind_filter_and_format_per_design() {
    let (root, room) = setup_room();
    assert!(house_load(&root, &room, &catalog_v2()).status.success());

    let seat_ids = |seat: &str, extra: &[&str]| -> Vec<String> {
        let mut args = vec!["rule", "list", "--room", &room, "--seat", seat, "--json"];
        args.extend_from_slice(extra);
        let doc = ok_json(&root, &args);
        doc["rules"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["id"].as_str().unwrap().to_owned())
            .collect()
    };

    // Design §12: rule for captains in [site, docs] with instead_of binds site-capt & docs-capt
    // and replaces admiral-starts-drains there; orbit-capt keeps admiral-starts-drains.
    assert_eq!(
        seat_ids("site-capt", &[]),
        ["captain-starts-drains", "no-files-in-home"]
    );
    assert_eq!(
        seat_ids("docs-capt", &[]),
        ["captain-starts-drains", "no-files-in-home"]
    );
    assert_eq!(
        seat_ids("orbit-capt", &[]),
        ["admiral-starts-drains", "no-files-in-home"]
    );
    assert_eq!(seat_ids("orbit-1-sgt", &[]), ["no-files-in-home"]);

    // `--about` narrows to matching subject.
    assert_eq!(
        seat_ids("site-capt", &["--about", "drain"]),
        ["captain-starts-drains"]
    );
    assert_eq!(
        seat_ids("orbit-capt", &["--about", "drain"]),
        ["admiral-starts-drains"]
    );

    // Cross-room seat (`0-chief`) lists workspace-specific rules under the workspace name, and
    // `--workspace` narrows to one.
    let chief_text = ok_text(
        &root,
        &["rule", "list", "--room", &room, "--seat", "0-chief"],
    );
    assert!(chief_text.contains("admiral-starts-drains"), "{chief_text}");
    assert!(chief_text.contains("compact-not-clear"), "{chief_text}");
    assert!(
        chief_text.contains("\nsite:\nchief-site-deploy"),
        "{chief_text}"
    );
    assert!(
        !chief_text.contains("captain-starts-drains"),
        "{chief_text}"
    );

    let chief_site = seat_ids("0-chief", &["--workspace", "site"]);
    assert_eq!(
        chief_site,
        [
            "admiral-starts-drains",
            "compact-not-clear",
            "chief-site-deploy",
            "no-files-in-home"
        ]
    );
    let chief_orbit = seat_ids("0-chief", &["--workspace", "orbit"]);
    assert_eq!(
        chief_orbit,
        [
            "admiral-starts-drains",
            "compact-not-clear",
            "no-files-in-home"
        ]
    );

    // `rule show <id>` prints one rule's full record in human and JSON modes.
    let show_text = ok_text(
        &root,
        &["rule", "show", "captain-starts-drains", "--room", &room],
    );
    assert!(show_text.contains("rule         captain-starts-drains, house (standing)"));
    assert!(show_text.contains("workspace    site, docs"));
    assert!(show_text.contains("instead_of   admiral-starts-drains"));
    let show_json = ok_json(
        &root,
        &[
            "rule",
            "show",
            "no-files-in-home",
            "--room",
            &room,
            "--json",
        ],
    );
    assert_eq!(show_json["enforced_by"], "host sandbox");
    assert_eq!(show_json["for"], "standing");
    assert_eq!(show_json["origin"], "house");

    assert_eq!(
        err_code(&root, &["rule", "show", "missing", "--room", &room], None),
        "unknown_rule"
    );
    assert_eq!(
        err_code(
            &root,
            &["rule", "list", "--room", &room, "--seat", "nobody"],
            None
        ),
        "unknown_seat"
    );
}

#[test]
fn cross_room_list_shows_a_scoped_exception_in_human_and_json_modes() {
    let (root, room) = setup_room();
    let doc = json!({
        "version": 2,
        "subjects": [{"name": "drain", "covers": "Drains"}],
        "rules": [
            {
                "id": "wide-drains",
                "to": ["chief"],
                "about": ["drain"],
                "rule": "Start drains yourself.",
                "source": "chat 2026-12-07"
            },
            {
                "id": "site-drains",
                "to": ["chief"],
                "workspace": ["site"],
                "about": ["drain"],
                "rule": "Ask the site captain to start drains.",
                "source": "chat 2026-12-07",
                "instead_of": ["wide-drains"]
            }
        ]
    });
    assert!(house_load(&root, &room, &doc).status.success());

    let text = ok_text(
        &root,
        &["rule", "list", "--room", &room, "--seat", "0-chief"],
    );
    assert!(text.starts_with("wide-drains  "), "{text}");
    assert!(
        text.contains("\nsite:\nsite-drains  Ask the site captain"),
        "{text}"
    );
    assert!(text.contains("\n  not here: wide-drains\n"), "{text}");

    let json_list = ok_json(
        &root,
        &[
            "rule", "list", "--room", &room, "--seat", "0-chief", "--json",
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
            "--room",
            &room,
            "--seat",
            "0-chief",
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
            "--room",
            &room,
            "--seat",
            "0-chief",
            "--workspace",
            "orbit",
            "--json",
        ],
    );
    assert_eq!(orbit["rules"][0]["id"], "wide-drains");
    assert_eq!(orbit["rules"].as_array().unwrap().len(), 1);
}

#[test]
fn house_load_warns_past_32_rules_or_8_kb_and_permits_no_stage_2_surface() {
    let (root, room) = setup_room();

    // 33 short rules on the same subject for chief: loads cleanly (NO stage 2 overlap refusal!)
    // and warns for `0-chief` because count > 32.
    let rules_33: Vec<Value> = (1..=33)
        .map(|index| {
            json!({
                "id": format!("chief-rule-{index:02}"),
                "to": ["chief"],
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
    let out_33 = house_load(&root, &room, &doc_33);
    assert!(out_33.status.success());
    let stderr_33 = String::from_utf8(out_33.stderr).unwrap();
    assert!(stderr_33.contains("warning: seat 0-chief rule list has 33 rules"));
    let json_33: Value = serde_json::from_slice(&out_33.stdout).unwrap();
    assert_eq!(json_33["warnings"].as_array().unwrap().len(), 1);
    assert_eq!(json_33["warnings"][0]["seat"], "0-chief");
    assert_eq!(json_33["warnings"][0]["rules"], 33);

    // 32 long rules (240 chars each) -> count is 32 (<= 32) but rendered bytes > 8192 -> warns!
    let long = "a".repeat(240);
    let rules_8kb: Vec<Value> = (1..=32)
        .map(|index| {
            json!({
                "id": format!("heavy-rule-{index:02}"),
                "to": ["chief"],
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
    let out_8kb = house_load(&root, &room, &doc_8kb);
    assert!(out_8kb.status.success());
    let stderr_8kb = String::from_utf8(out_8kb.stderr).unwrap();
    assert!(stderr_8kb.contains("warning: seat 0-chief rule list has 32 rules"));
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
    assert!(house_load(&root, &room, &permissive_rule).status.success());
    assert_eq!(
        err_code(
            &root,
            &[
                "grant",
                "check",
                "--room",
                &room,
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
fn rule_commands_refuse_a_room_without_an_applied_roster() {
    let root = TempRoot::new("FORMATION").unwrap();
    let room = root.path().join("room").to_str().unwrap().to_owned();
    ok_json(&root, &["mail", "join", "0-chief", "--room", &room]);
    assert_eq!(
        err_code(&root, &["rule", "list", "--room", &room], None),
        "no_roster"
    );
    assert_eq!(
        err_code(&root, &["rule", "show", "any", "--room", &room], None),
        "no_roster"
    );
    let bytes = serde_json::to_vec(&catalog_v2()).unwrap();
    assert_eq!(
        err_code(
            &root,
            &["house", "load", "--room", &room, "--as", "0-chief"],
            Some(&bytes)
        ),
        "no_roster"
    );
}

#[test]
fn multi_workspace_rule_preserves_scope_and_bounds_group_width() {
    let (root, room) = setup_room();
    let mut workspaces = vec!["site".to_owned(), "docs".to_owned()];
    for index in 3..=MAX_RULE_WORKSPACES {
        workspaces.push(format!("ws-{index:02}"));
    }

    let doc = json!({
        "version": 2,
        "subjects": [{"name": "drain", "covers": "Drains"}],
        "rules": [
            {
                "id": "admiral-starts-drains",
                "to": ["captain", "chief"],
                "about": ["drain"],
                "rule": "The admiral starts drains.",
                "source": "chat 2026-12-07"
            },
            {
                "id": "multi-ws-drains",
                "to": ["captain", "chief"],
                "workspace": workspaces,
                "about": ["drain"],
                "rule": "Coordinate workspace drains locally.",
                "source": "chat 2026-12-07",
                "instead_of": ["admiral-starts-drains"]
            }
        ]
    });

    let check_bytes = serde_json::to_vec(&doc).unwrap();
    assert!(
        run(&root, &["house", "check"], Some(&check_bytes))
            .status
            .success()
    );
    let out = house_load(&root, &room, &doc);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let loaded: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(loaded["warnings"].as_array().unwrap().len(), 1);
    assert_eq!(loaded["warnings"][0]["seat"], "0-chief");
    assert_eq!(loaded["warnings"][0]["rules"], 2);
    assert!(loaded["warnings"][0]["bytes"].as_u64().unwrap() > 8192);

    // Scope correctness for unit seats and filtered chief queries.
    let site_capt = ok_json(
        &root,
        &[
            "rule",
            "list",
            "--room",
            &room,
            "--seat",
            "site-capt",
            "--json",
        ],
    );
    assert_eq!(site_capt["rules"].as_array().unwrap().len(), 1);
    assert_eq!(site_capt["rules"][0]["id"], "multi-ws-drains");

    let orbit_capt = ok_json(
        &root,
        &[
            "rule",
            "list",
            "--room",
            &room,
            "--seat",
            "orbit-capt",
            "--json",
        ],
    );
    assert_eq!(orbit_capt["rules"].as_array().unwrap().len(), 1);
    assert_eq!(orbit_capt["rules"][0]["id"], "admiral-starts-drains");

    let chief_site = ok_json(
        &root,
        &[
            "rule",
            "list",
            "--room",
            &room,
            "--seat",
            "0-chief",
            "--workspace",
            "site",
            "--json",
        ],
    );
    assert_eq!(chief_site["rules"].as_array().unwrap().len(), 1);
    assert_eq!(chief_site["rules"][0]["id"], "multi-ws-drains");

    let chief_orbit = ok_json(
        &root,
        &[
            "rule",
            "list",
            "--room",
            &room,
            "--seat",
            "0-chief",
            "--workspace",
            "orbit",
            "--json",
        ],
    );
    assert_eq!(chief_orbit["rules"].as_array().unwrap().len(), 1);
    assert_eq!(chief_orbit["rules"][0]["id"], "admiral-starts-drains");

    // Unfiltered cross-room list preserves unique rules, workspace groups, and suppressions.
    let chief = ok_json(
        &root,
        &[
            "rule", "list", "--room", &room, "--seat", "0-chief", "--json",
        ],
    );
    let rule_ids: Vec<&str> = chief["rules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["id"].as_str().unwrap())
        .collect();
    assert_eq!(rule_ids, ["admiral-starts-drains", "multi-ws-drains"]);
    assert_eq!(
        chief["by_workspace"].as_object().unwrap().len(),
        MAX_RULE_WORKSPACES
    );
    assert_eq!(
        chief["suppressed_by_workspace"]["ws-32"],
        json!(["admiral-starts-drains"])
    );

    let shown = ok_json(
        &root,
        &["rule", "show", "multi-ws-drains", "--room", &room, "--json"],
    );
    assert_eq!(shown["workspace"], json!(workspaces));
}

#[test]
fn toml_and_json_catalogs_share_check_load_and_refusal_semantics() {
    let (root, room) = setup_room();
    ok_json(
        &root,
        &[
            "grant",
            "add",
            "--room",
            &room,
            "--as",
            "0-chief",
            "--to",
            "orbit-capt",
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
            {"effect":"withhold", "to":"chief", "class":"release", "source":"synthetic"},
            {"effect":"withhold", "to":"captain", "class":"land",
             "workspace":"site", "source":"synthetic"}
        ]});
        let mut toml = format!(
            "version = {version}\n[[grants]]\neffect = 'withhold'\nto = 'chief'\nclass = 'release'\nsource = 'synthetic'\n[[grants]]\neffect = 'withhold'\nto = 'captain'\nclass = 'land'\nworkspace = 'site'\nsource = 'synthetic'\n"
        );
        if version == 2 {
            document["subjects"] = json!([{"name":"example", "covers":"Example scope"}]);
            document["rules"] = json!([{
                "id":"example-rule", "rule":"Review the example.", "to":["captain"],
                "workspace":["site", "docs"], "about":["example"], "source":"synthetic"
            }]);
            toml.push_str(concat!(
                "[[subjects]]\nname = 'example'\ncovers = 'Example scope'\n",
                "[[rules]]\nid = 'example-rule'\nrule = 'Review the example.'\n",
                "to = ['captain']\nworkspace = ['site', 'docs']\n",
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
            &["house", "load", "--room", &room, "--as", "0-chief"],
            Some(&json_bytes),
        );
        assert!(loaded.status.success(), "{:?}", loaded);
        let grants = ok_json(&root, &["grant", "list", "--room", &room, "--json"]);
        let rules = ok_json(&root, &["rule", "list", "--room", &room, "--json"]);
        let reload = run(
            &root,
            &["grant", "load", "--room", &room, "--as", "0-chief"],
            Some(toml.as_bytes()),
        );
        assert!(reload.status.success(), "{:?}", reload);
        assert_eq!(
            serde_json::from_slice::<Value>(&reload.stdout).unwrap()["unchanged"],
            true
        );
        assert_eq!(
            ok_json(&root, &["grant", "list", "--room", &room, "--json"]),
            grants
        );
        assert_eq!(
            ok_json(&root, &["rule", "list", "--room", &room, "--json"]),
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
            &["house", "load", "--room", &room, "--as", "0-chief"],
            Some(&json_bytes),
        );
        assert_eq!(
            serde_json::from_slice::<Value>(&reload_json.stdout).unwrap()["unchanged"],
            true
        );
    }
    let grants = ok_json(&root, &["grant", "list", "--room", &room, "--json"]);
    let rules = ok_json(&root, &["rule", "list", "--room", &room, "--json"]);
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
            vec!["house", "load", "--room", &room, "--as", "0-chief"],
            vec!["grant", "load", "--room", &room, "--as", "0-chief"],
        ] {
            let out = run(&root, &args, Some(input));
            assert!(!out.status.success(), "{args:?}");
            assert_eq!(
                ok_json(&root, &["grant", "list", "--room", &room, "--json"]),
                grants
            );
            assert_eq!(
                ok_json(&root, &["rule", "list", "--room", &room, "--json"]),
                rules
            );
        }
    }
}

#[test]
fn house_check_and_load_accept_version_three_toml_and_json() {
    let (root, room) = setup_room();
    let toml_v3 = concat!(
        "version = 3\n",
        "[[procedure_steps]]\n",
        "id = \"inspect-workspace\"\n",
        "instructions = \"Inspect the assigned workspace.\"\n",
        "evidence = \"independent_reader\"\n",
        "reader = \"workspace-health\"\n",
        "[[procedure_steps]]\n",
        "id = \"handoff\"\n",
        "instructions = \"Record remaining work.\"\n",
        "evidence = \"self_report\"\n",
        "[[procedures]]\n",
        "role = \"captain\"\n",
        "phase = \"start\"\n",
        "scope = \"assigned_workspaces\"\n",
        "steps = [\"inspect-workspace\"]\n",
        "[[procedures]]\n",
        "role = \"chief\"\n",
        "phase = \"close\"\n",
        "scope = \"seat\"\n",
        "steps = [\"handoff\"]\n",
    );

    let check_human = run(&root, &["house", "check"], Some(toml_v3.as_bytes()));
    assert!(check_human.status.success());
    assert_eq!(
        String::from_utf8(check_human.stdout).unwrap(),
        "version 3: 0 classes, 0 subjects, 0 grants, 0 rules, 2 procedure steps, 2 procedures\n"
    );

    let check_json = run(
        &root,
        &["house", "check", "--json"],
        Some(toml_v3.as_bytes()),
    );
    assert!(check_json.status.success());
    let checked: Value = serde_json::from_slice(&check_json.stdout).unwrap();
    assert_eq!(
        checked,
        json!({
            "version": 3,
            "classes": 0,
            "subjects": 0,
            "grants": 0,
            "rules": 0,
            "procedure_steps": 2,
            "procedures": 2
        })
    );

    let loaded_out = run(
        &root,
        &["house", "load", "--room", &room, "--as", "0-chief"],
        Some(toml_v3.as_bytes()),
    );
    assert!(loaded_out.status.success());
    let loaded: Value = serde_json::from_slice(&loaded_out.stdout).unwrap();
    assert_eq!(loaded["version"], 3);
    assert_eq!(loaded["procedure_steps"], 2);
    assert_eq!(loaded["procedures"], 2);
    assert_eq!(loaded["replaced"], 0);
    assert_eq!(loaded["rules_replaced"], 0);
    assert_eq!(loaded["procedure_steps_replaced"], 0);
    assert_eq!(loaded["procedures_replaced"], 0);
    assert_eq!(loaded["unchanged"], false);

    // Reloading identical JSON catalog is unchanged.
    let json_v3 = json!({
        "version": 3,
        "procedure_steps": [
            {
                "id": "inspect-workspace",
                "instructions": "Inspect the assigned workspace.",
                "evidence": "independent_reader",
                "reader": "workspace-health"
            },
            {
                "id": "handoff",
                "instructions": "Record remaining work.",
                "evidence": "self_report"
            }
        ],
        "procedures": [
            {
                "role": "captain",
                "phase": "start",
                "scope": "assigned_workspaces",
                "steps": ["inspect-workspace"]
            },
            {
                "role": "chief",
                "phase": "close",
                "scope": "seat",
                "steps": ["handoff"]
            }
        ]
    });
    let reload = house_load(&root, &room, &json_v3);
    assert!(reload.status.success());
    let reloaded: Value = serde_json::from_slice(&reload.stdout).unwrap();
    assert_eq!(reloaded["unchanged"], true);
    assert_eq!(reloaded["replaced"], 0);
    assert_eq!(reloaded["rules_replaced"], 0);
    assert_eq!(reloaded["procedure_steps_replaced"], 0);
    assert_eq!(reloaded["procedures_replaced"], 0);

    // Changing the v3 procedure catalog reports both previous section lengths.
    let mut changed_v3 = json_v3;
    changed_v3["procedure_steps"][0]["instructions"] = json!("Inspect and report.");
    let changed_out = house_load(&root, &room, &changed_v3);
    assert!(changed_out.status.success());
    let changed: Value = serde_json::from_slice(&changed_out.stdout).unwrap();
    assert_eq!(changed["unchanged"], false);
    assert_eq!(changed["replaced"], 0);
    assert_eq!(changed["rules_replaced"], 0);
    assert_eq!(changed["procedure_steps_replaced"], 2);
    assert_eq!(changed["procedures_replaced"], 2);
}
