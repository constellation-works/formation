//! Integration tests for `formation house load`: the house grants file in a group.
#![allow(
    clippy::unwrap_used,
    reason = "integration tests panic on unexpected setup errors"
)]
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a test runs the built binary and opens a directory as stdin; production code may not"
)]

#[allow(dead_code, reason = "this test uses only the bounded input fixture")]
mod support;

use cw_testkit::TempRoot;
use serde_json::{Value, json};
use std::fs::File;
use std::io::Write;
use std::process::{Output, Stdio};

use support::staffed;

/// The session the opening colonel `0-colonel` joins and applies the roster from.
const COLONEL_SESSION: (&str, &str) = ("CLAUDE_CODE_SESSION_ID", "sess-0-colonel");

fn home(root: &TempRoot) -> std::path::PathBuf {
    root.path().join("formation-home")
}

fn run(root: &TempRoot, args: &[&str], stdin: Option<&[u8]>) -> Output {
    run_env(root, args, stdin, &[])
}

fn run_env(root: &TempRoot, args: &[&str], stdin: Option<&[u8]>, env: &[(&str, &str)]) -> Output {
    let mut command = root.command(env!("CARGO_BIN_EXE_formation"));
    command.env("FORMATION_HOME", home(root));
    for (key, value) in env {
        command.env(key, value);
    }
    let mut child = command
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut pipe = child.stdin.take().unwrap();
    if let Some(bytes) = stdin {
        pipe.write_all(bytes).unwrap();
    }
    drop(pipe);
    child.wait_with_output().unwrap()
}

fn run_with_format(root: &TempRoot, args: &[&str], stdin: &[u8], format: &str) -> Output {
    let mut child = root
        .command(env!("CARGO_BIN_EXE_formation"))
        .env("FORMATION_HOME", home(root))
        .args(args)
        .env("FORMATION_FORMAT", format)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(stdin).unwrap();
    child.wait_with_output().unwrap()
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
    assert!(out.status.success(), "{args:?} failed");
    String::from_utf8(out.stdout).unwrap()
}

fn err_code(root: &TempRoot, args: &[&str]) -> String {
    let out = run(root, args, None);
    assert_eq!(out.status.code(), Some(1), "{args:?} should be refused");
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
            }
        ],
        "routes": []
    })
}

fn setup_group() -> (TempRoot, String) {
    let root = TempRoot::new("FORMATION").unwrap();
    let group = "g-1".to_owned();
    staffed::join(&home(&root), &group, "0-colonel", Some(COLONEL_SESSION.1));
    for seat in ["orbit-lt", "site-lt"] {
        staffed::join(&home(&root), &group, seat, None);
    }
    staffed::apply(&home(&root), &group, &roster());
    (root, group)
}

fn load_args(group: &str) -> Vec<&str> {
    vec!["house", "load", "--group", group, "--as", "0-colonel"]
}

fn load(root: &TempRoot, group: &str, file: &Value) -> Output {
    let bytes = serde_json::to_vec(file).unwrap();
    run(root, &load_args(group), Some(&bytes))
}

fn load_ok(root: &TempRoot, group: &str, file: &Value) -> Value {
    let out = load(root, group, file);
    assert!(
        out.status.success(),
        "load failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

fn load_code(root: &TempRoot, group: &str, file: &Value) -> String {
    let out = load(root, group, file);
    assert_eq!(out.status.code(), Some(1), "load should be refused");
    let doc: Value = serde_json::from_slice(&out.stderr).unwrap();
    doc["code"].as_str().unwrap().to_owned()
}

fn grants(root: &TempRoot, group: &str) -> Vec<Value> {
    let doc = ok_json(root, &["grant", "list", "--group", group, "--json"]);
    doc["grants"].as_array().unwrap().clone()
}

fn seat_entry(root: &TempRoot, group: &str, seat: &str, class: &str, key: &str) -> Option<Value> {
    let doc = ok_json(
        root,
        &["grant", "list", "--group", group, "--seat", seat, "--json"],
    );
    doc[key]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["class"] == class)
        .cloned()
}

fn file() -> Value {
    json!({
        "version": 1,
        "grants": [
            {
                "effect": "withhold",
                "to": "colonel",
                "class": "direction",
                "workspace": "all",
                "limit": "a setting a later change can undo",
                "source": "advisor chat 2026-11-27"
            },
            {
                "effect": "withhold",
                "to": "lieutenant",
                "class": "land",
                "workspace": "site",
                "source": "colonel chat 2026-11-27"
            }
        ]
    })
}

#[test]
fn load_stores_house_entries_listed_below_a_day_entry_and_above_the_catalog() {
    let (root, group) = setup_group();
    let loaded = load_ok(&root, &group, &file());
    assert_eq!(loaded["loaded"], true);
    assert_eq!(loaded["grants"], 2);
    assert_eq!(loaded["unchanged"], false);

    let listed = grants(&root, &group);
    assert_eq!(listed.len(), 2);
    for entry in &listed {
        assert_eq!(entry["origin"], "house_file");
        assert_eq!(entry["for"], "standing");
        assert_eq!(entry["entered_by"], "0-colonel");
        assert_eq!(entry["self_entered"], false);
    }
    assert_eq!(listed[0]["source"], "advisor chat 2026-11-27");
    let text = ok_text(&root, &["grant", "list", "--group", &group]);
    assert!(text.contains("house file"), "{text}");
    assert!(text.contains("standing"), "{text}");

    // The house entry beats the catalog default for the same seat, class and workspace.
    let withheld = seat_entry(&root, &group, "site-lt", "land", "withheld").unwrap();
    assert_eq!(withheld["origin"], "house_file");
    assert_eq!(withheld["from"], "withhold");
    assert!(seat_entry(&root, &group, "site-lt", "land", "settles").is_none());
    assert!(
        ok_text(
            &root,
            &["grant", "list", "--group", &group, "--seat", "site-lt"]
        )
        .contains("house withhold")
    );
    let direction = seat_entry(&root, &group, "0-colonel", "direction", "withheld").unwrap();
    assert_eq!(direction["origin"], "house_file");
    assert_eq!(direction["limit"], "a setting a later change can undo");

    // A rejected reload must not disturb existing restrictions.
    for version in [1, 2, 3] {
        let mut invalid = file();
        invalid["version"] = json!(version);
        invalid["grants"][1]["effect"] = json!("grant");
        assert_eq!(load_code(&root, &group, &invalid), "standing_grant_removed");
        assert_eq!(grants(&root, &group), listed);
    }

    // A day entry for the same seat, class and workspace beats the house entry.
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
            "lieutenant",
            "--class",
            "land",
            "--workspace",
            "site",
            "--source",
            "chat 2",
        ],
    );
    let day = seat_entry(&root, &group, "site-lt", "land", "settles").unwrap();
    assert_eq!(day["origin"], "room");
    assert!(seat_entry(&root, &group, "site-lt", "land", "withheld").is_none());
}

#[test]
fn loading_the_same_file_twice_leaves_one_copy_and_a_changed_file_replaces_house_entries() {
    let (root, group) = setup_group();
    let day = ok_json(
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
            "chat 1",
        ],
    );
    let day_id = day["id"].as_i64().unwrap();

    load_ok(&root, &group, &file());
    let first = grants(&root, &group);
    let again = load_ok(&root, &group, &file());
    assert_eq!(again["unchanged"], true);
    assert_eq!(again["replaced"], 0);
    assert_eq!(grants(&root, &group), first);

    // A file that repeats an entry still stores one copy of it.
    let mut doubled = file();
    let entry = doubled["grants"][0].clone();
    doubled["grants"].as_array_mut().unwrap().push(entry);
    assert_eq!(load_ok(&root, &group, &doubled)["unchanged"], true);

    let changed = json!({
        "version": 1,
        "grants": [{
            "effect": "withhold",
            "to": "colonel",
            "class": "staffing",
            "workspace": "all",
            "source": "advisor chat 2026-11-28"
        }]
    });
    let replaced = load_ok(&root, &group, &changed);
    assert_eq!(replaced["replaced"], 2);
    assert_eq!(replaced["unchanged"], false);
    let listed = grants(&root, &group);
    let house: Vec<_> = listed
        .iter()
        .filter(|entry| entry["origin"] == "house_file")
        .collect();
    assert_eq!(house.len(), 1);
    assert_eq!(house[0]["class"], "staffing");
    let kept: Vec<_> = listed
        .iter()
        .filter(|entry| entry["origin"] == "room")
        .collect();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0]["id"], day_id);
    assert_eq!(kept[0]["source"], "chat 1");

    // A new row that still denies staffing is safe. Dropping it would widen the writer.
    let mut retained = changed.clone();
    retained["grants"][0]["source"] = json!("reconfirmed");
    let retained_load = load_ok(&root, &group, &retained);
    assert_eq!(retained_load["replaced"], 1);
    let before = grants(&root, &group);
    let empty = json!({"version": 1});
    let mail = || staffed::unread(&home(&root), &group, "0-colonel");
    let receipts = mail();
    assert_eq!(load_code(&root, &group, &empty), "own_authority");
    assert_eq!(mail(), receipts);
    assert_eq!(grants(&root, &group), before);

    let mut command = root.command(env!("CARGO_BIN_EXE_formation"));
    command
        .env("FORMATION_HOME", home(&root))
        .args(["house", "load", "--group", &group]);
    let loaded =
        support::on_terminal_with_input(command, root.path(), &serde_json::to_vec(&empty).unwrap());
    assert!(loaded.status.success(), "{}", loaded.stderr);
    let listed = grants(&root, &group);
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0]["id"], day_id);
}

#[test]
fn empty_history_only_writes_a_document_in_json_mode() {
    let (root, group) = setup_group();
    let args = ["grant", "list", "--history", "--group", &group];
    let mut json_args = args.to_vec();
    json_args.push("--json");
    for (format, output) in [
        ("auto", run(&root, &args, None)),
        (
            "human",
            run_env(&root, &args, None, &[("FORMATION_FORMAT", "human")]),
        ),
        ("json", run(&root, &json_args, None)),
    ] {
        assert!(output.status.success(), "{format}: {output:?}");
        assert_eq!(output.stderr, b"No grant history in this group.\n");
        if format == "json" {
            let doc: Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(doc, json!({"grants": []}));
        } else {
            assert!(output.stdout.is_empty(), "{format}: {output:?}");
        }
    }
}

/// A changed catalog is a diff. A later loader must not take credit for a carried row.
#[cfg(unix)]
#[test]
fn history_distinguishes_a_terminal_writer_from_the_seat_removing_a_withhold() {
    let (root, group) = setup_group();
    let terminal_load = || {
        let mut command = root.command(env!("CARGO_BIN_EXE_formation"));
        command
            .env("FORMATION_HOME", home(&root))
            .args(["house", "load", "--group", &group]);
        let loaded = support::on_terminal_with_input(
            command,
            root.path(),
            &serde_json::to_vec(&file()).unwrap(),
        );
        assert!(loaded.status.success(), "{}", loaded.stderr);
    };
    terminal_load();
    let before = grants(&root, &group);
    assert_eq!(before[0]["entered_by"], "general");

    let mut changed = file();
    changed["grants"][1]["workspace"] = json!("orbit");
    let carried = changed["grants"][0].clone();
    changed["grants"].as_array_mut().unwrap().push(carried);
    let result = load_ok(&root, &group, &changed);
    assert_eq!(result["replaced"], 1);
    assert!(
        !result["notified"]
            .as_array()
            .unwrap()
            .contains(&json!("0-colonel"))
    );
    let active = grants(&root, &group);
    assert_eq!(active.len(), 2);
    assert_eq!(active[0], before[0]);
    assert_eq!(active[1]["entered_by"], "0-colonel");
    assert_eq!(active[1]["workspace"], "orbit");
    let history = ok_json(
        &root,
        &["grant", "list", "--history", "--group", &group, "--json"],
    );
    let rows = history["grants"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0]["revoked"], false);
    assert_eq!(rows[1]["id"], before[1]["id"]);
    assert_eq!(rows[1]["workspace"], "site");
    assert_eq!(rows[1]["entered_by"], "general");
    assert_eq!(rows[1]["entered_via"], "terminal");
    assert_eq!(rows[1]["revoked_by"], "0-colonel");
    assert_eq!(rows[1]["revoked_via"], "relay");
    assert!(rows[1]["revoked_at"].is_string());
    assert_eq!(rows[2]["id"], active[1]["id"]);
    assert_eq!(rows[2]["entered_via"], "relay");
    let text = ok_text(&root, &["grant", "list", "--history", "--group", &group]);
    assert!(
        text.contains("ENTERED BY") && text.contains("REVOKED BY"),
        "{text}"
    );
    assert!(
        text.lines().any(
            |line| ["site", "land", "general (terminal)", "0-colonel (relay)"]
                .iter()
                .all(|part| line.contains(part))
        ),
        "{text}"
    );

    terminal_load();
    let restored = ok_json(
        &root,
        &["grant", "list", "--history", "--group", &group, "--json"],
    );
    let rows = restored["grants"].as_array().unwrap();
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0]["revoked"], false);
    assert_eq!(rows[2]["entered_by"], "0-colonel");
    assert_eq!(rows[2]["revoked_by"], "general");
    assert_eq!(rows[2]["revoked_via"], "terminal");
    assert_eq!(rows[3]["entered_via"], "terminal");
}

#[test]
fn a_file_the_rules_refuse_changes_nothing() {
    let (root, group) = setup_group();
    load_ok(&root, &group, &file());
    let before = grants(&root, &group);

    let entry = |class: &str| {
        json!({
            "version": 1,
            "grants": [{"effect": "withhold", "to": "colonel", "class": class, "source": "chat"}]
        })
    };
    let refused = [
        (entry("grant"), "class_not_grantable"),
        (entry("credentials"), "class_not_grantable"),
        (entry("nonesuch"), "unknown_class"),
        (
            json!({"version": 1, "remove_classes": ["release"]}),
            "class_not_removable",
        ),
        (
            json!({"version": 1, "classes": [{"name": "release", "covers": "x"}]}),
            "class_exists",
        ),
        (
            json!({"version": 1, "classes": [
                {"name": "wording", "covers": "x"}, {"name": "wording", "covers": "y"}
            ]}),
            "class_exists",
        ),
        (
            json!({"version": 4, "grants": []}),
            "unknown_grants_version",
        ),
        (json!({"grants": []}), "unknown_grants_version"),
        (
            json!({"version": 1, "grants": [
                {"effect": "withhold", "to": "bad seat!", "class": "ship", "source": "chat"}
            ]}),
            "unknown_holder",
        ),
        (
            json!({"version": 1, "grants": [
                {"effect": "withhold", "to": "nobody-here", "class": "ship", "source": "chat"}
            ]}),
            "unknown_holder",
        ),
        (
            json!({"version": 1, "grants": [
                {"effect": "withhold", "to": "colonel", "class": "ship"}
            ]}),
            "invalid_grants_file",
        ),
        (json!({"version": 1, "extra": true}), "invalid_grants_file"),
    ];
    for (document, code) in refused {
        assert_eq!(load_code(&root, &group, &document), code, "{document}");
        assert_eq!(grants(&root, &group), before, "{document}");
    }

    let class_list = [
        "grant", "list", "--group", &group, "--by", "class", "--json",
    ];
    let before_classes = ok_json(&root, &class_list);
    for holder in ["boss", "admiral"] {
        let document =
            format!("version = 1\n[[classes]]\nname = 'w'\ncovers = 'x'\nholder = \"{holder}\"\n");
        for args in [vec!["house", "check", "--json"], load_args(&group)] {
            let out = run(&root, &args, Some(document.as_bytes()));
            assert_eq!(out.status.code(), Some(1), "{args:?}, holder {holder}");
            assert!(out.stdout.is_empty());
            let doc: Value = serde_json::from_slice(&out.stderr).unwrap();
            assert_eq!(doc["code"], "invalid_class");
            assert_eq!(
                doc["error"],
                format!("class `w` names holder `{holder}`; use `general` or `nobody`")
            );
        }
        assert_eq!(grants(&root, &group), before, "holder {holder}");
        assert_eq!(
            ok_json(&root, &class_list),
            before_classes,
            "holder {holder}"
        );
    }

    let out = run(&root, &load_args(&group), Some(b"not json"));
    assert_eq!(out.status.code(), Some(1));
    let doc: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(doc["code"], "invalid_grants_file");
    assert_eq!(grants(&root, &group), before);

    // A house entry is changed through the file only.
    let id = before[0]["id"].as_i64().unwrap().to_string();
    assert_eq!(
        err_code(
            &root,
            &[
                "grant",
                "revoke",
                &id,
                "--group",
                &group,
                "--as",
                "0-colonel"
            ]
        ),
        "grant_standing"
    );
    assert_eq!(grants(&root, &group), before);
    assert_eq!(
        err_code(
            &root,
            &[
                "grant",
                "add",
                "--group",
                &group,
                "--as",
                "0-colonel",
                "--to",
                "colonel",
                "--class",
                "ship",
                "--for",
                "standing",
                "--source",
                "chat"
            ]
        ),
        "invalid_lifetime"
    );
}

#[test]
fn the_two_fixed_classes_stay_ungrantable_with_the_file_loaded_or_not() {
    let (root, group) = setup_group();
    for loaded in [false, true] {
        if loaded {
            load_ok(&root, &group, &file());
        }
        for class in ["grant", "credentials"] {
            assert_eq!(
                err_code(
                    &root,
                    &[
                        "grant",
                        "add",
                        "--group",
                        &group,
                        "--as",
                        "0-colonel",
                        "--to",
                        "colonel",
                        "--class",
                        class,
                        "--source",
                        "chat"
                    ]
                ),
                "class_not_grantable"
            );
        }
    }
}

#[test]
fn a_class_the_file_adds_is_granted_checked_listed_and_settled_like_a_catalog_class() {
    let (root, group) = setup_group();
    let check = |seat: &str| {
        run(
            &root,
            &[
                "grant", "check", "--group", &group, "--seat", seat, "--class", "wording",
            ],
            None,
        )
    };
    assert_eq!(check("0-colonel").status.code(), Some(1));

    let classes = json!({
        "version": 1,
        "classes": [{
            "name": "wording",
            "covers": "A wording fix to documents several repositories share",
            "holder": "nobody",
            "note": "changes no version"
        }],
        "grants": [{
            "effect": "withhold",
            "to": "lieutenant",
            "class": "wording",
            "workspace": "orbit",
            "source": "chat 2026-11-27"
        }]
    });
    let loaded = load_ok(&root, &group, &classes);
    assert_eq!(loaded["classes"], 1);

    // The catalog cannot delegate the new class to any seat.
    for name in ["0-colonel", "orbit-lt", "site-lt"] {
        assert_eq!(check(name).status.code(), Some(1));
    }
    assert!(seat_entry(&root, &group, "0-colonel", "wording", "settles").is_none());

    // A day grant for the class works, then a request in the class is opened and settled.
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
            "site-lt",
            "--class",
            "wording",
            "--workspace",
            "site",
            "--source",
            "chat 3",
        ],
    );
    assert!(check("site-lt").status.success());
    let mut command = root.command(env!("CARGO_BIN_EXE_formation"));
    command.env("FORMATION_HOME", home(&root)).args([
        "grant",
        "add",
        "--group",
        &group,
        "--to",
        "colonel",
        "--class",
        "wording",
        "--source",
        "approved for this shift",
        "--json",
    ]);
    support::general::json_of(&support::on_terminal(command));
    let opened = ok_json(
        &root,
        &[
            "request",
            "open",
            "--group",
            &group,
            "--as",
            "orbit-lt",
            "--class",
            "wording",
            "--record",
            "doc-1",
            "--ask",
            "Fix the heading?",
            "--option",
            "a: yes",
            "--option",
            "b: no",
            "--recommend",
            "a",
            "--json",
        ],
    );
    let id = opened["id"].as_str().unwrap();
    let settled = ok_json(
        &root,
        &[
            "request",
            "settle",
            id,
            "--group",
            &group,
            "--as",
            "0-colonel",
            "--option",
            "a",
            "--json",
        ],
    );
    assert_eq!(settled["settlement"]["seat"], "0-colonel");

    // Withdrawing the class from the file takes it from the catalog; the day grant stays.
    load_ok(&root, &group, &json!({"version": 1}));
    assert!(check("0-colonel").status.success());
    assert!(check("site-lt").status.success());
}

#[test]
fn reloading_a_house_class_replaces_its_definition_and_omitting_it_withdraws_it() {
    let (root, group) = setup_group();
    let check = |seat: &str| {
        run(
            &root,
            &[
                "grant", "check", "--group", &group, "--seat", seat, "--class", "wording",
            ],
            None,
        )
    };
    let with_holder = |holder: &str| {
        json!({
            "version": 1,
            "classes": [{
                "name": "wording",
                "covers": "A wording fix to documents several repositories share",
                "holder": holder
            }]
        })
    };

    assert_eq!(
        load_code(&root, &group, &with_holder("colonel")),
        "standing_grant_removed"
    );
    load_ok(&root, &group, &with_holder("general"));
    assert_eq!(check("0-colonel").status.code(), Some(1));

    // Listing the class again replaces its definition: nobody holds it now.
    let redefined = load_ok(&root, &group, &with_holder("nobody"));
    assert_eq!(redefined["classes"], 1);
    assert_eq!(redefined["unchanged"], false);
    assert_eq!(check("0-colonel").status.code(), Some(1));

    // Omitting the class withdraws it, so it is unknown again.
    load_ok(&root, &group, &json!({"version": 1}));
    assert_eq!(
        err_code(
            &root,
            &[
                "grant",
                "add",
                "--group",
                &group,
                "--as",
                "0-colonel",
                "--to",
                "colonel",
                "--class",
                "wording",
                "--source",
                "chat"
            ]
        ),
        "unknown_class"
    );
}

#[test]
fn an_explicit_removal_naming_a_house_class_is_refused_and_changes_nothing() {
    let (root, group) = setup_group();
    let check = |seat: &str| {
        run(
            &root,
            &[
                "grant", "check", "--group", &group, "--seat", seat, "--class", "wording",
            ],
            None,
        )
    };
    let seat_list = |seat: &str| {
        ok_json(
            &root,
            &["grant", "list", "--group", &group, "--seat", seat, "--json"],
        )
    };
    load_ok(
        &root,
        &group,
        &json!({
            "version": 1,
            "classes": [{
                "name": "wording",
                "covers": "A wording fix to documents several repositories share",
                "holder": "nobody"
            }],
            "grants": [{
                "effect": "withhold",
                "to": "lieutenant",
                "class": "wording",
                "workspace": "orbit",
                "source": "chat 2026-11-27"
            }]
        }),
    );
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
            "site-lt",
            "--class",
            "wording",
            "--workspace",
            "site",
            "--source",
            "chat 3",
        ],
    );
    let grants_before = grants(&root, &group);
    let colonel_before = seat_list("0-colonel");
    let lieutenant_before = seat_list("site-lt");

    // A nonempty `remove_classes` list is refused whole, even when it names a house class the
    // group already holds. The class, its holder and the day grant all stay as they were.
    let removal = json!({"version": 1, "remove_classes": ["wording"]});
    assert_eq!(load_code(&root, &group, &removal), "class_not_removable");
    assert_eq!(grants(&root, &group), grants_before);
    assert_eq!(seat_list("0-colonel"), colonel_before);
    assert_eq!(seat_list("site-lt"), lieutenant_before);
    assert_eq!(check("0-colonel").status.code(), Some(1));
    assert!(check("site-lt").status.success());
}

#[test]
fn load_refuses_a_group_with_no_roster_and_a_caller_with_no_seat() {
    let root = TempRoot::new("FORMATION").unwrap();
    let group = "g-1".to_owned();
    staffed::join(&home(&root), &group, "0-colonel", None);
    assert_eq!(load_code(&root, &group, &file()), "no_roster");

    let (root, group) = setup_group();
    let bytes = serde_json::to_vec(&file()).unwrap();
    let out = run(&root, &["house", "load", "--group", &group], Some(&bytes));
    assert_eq!(out.status.code(), Some(1));
    assert!(grants(&root, &group).is_empty());
}

#[test]
fn load_mails_each_joined_seat_whose_reach_changed_once() {
    let (root, group) = setup_group();
    let inbox_count = |seat: &str| -> usize {
        let doc = ok_json(&root, &["mail", "inbox", "--group", &group, "--as", seat]);
        doc["messages"].as_array().unwrap().len()
    };
    let loaded = load_ok(&root, &group, &file());
    assert_eq!(loaded["notified"], json!(["0-colonel", "site-lt"]));
    assert_eq!(inbox_count("0-colonel"), 1);
    assert_eq!(inbox_count("site-lt"), 1);
    assert_eq!(inbox_count("orbit-lt"), 0);

    // The same file again changes nothing and mails no one.
    let again = load_ok(&root, &group, &file());
    assert_eq!(again["notified"], json!([]));
    assert_eq!(inbox_count("0-colonel"), 1);
}

#[test]
fn invalid_holder_controls_are_safe_in_human_and_preserved_in_json() {
    let (root, group) = setup_group();
    let args = load_args(&group);
    let holder = "bad\u{7}\t\u{1b}\u{7f}\u{85}\u{2028}name";
    let bytes = serde_json::to_vec(&json!({
        "version": 1,
        "classes": [{"name": "wording", "covers": "words", "holder": holder}]
    }))
    .unwrap();

    let human = run_with_format(&root, &args, &bytes, "human");
    assert_eq!(human.status.code(), Some(1));
    assert!(human.stdout.is_empty());
    assert_eq!(
        human.stderr,
        concat!(
            "error: class `wording` names holder `bad\\u{7}\\t\\u{1b}\\u{7f}  name`; ",
            "use `general` or `nobody`\n"
        )
        .as_bytes()
    );

    let machine = run_with_format(&root, &args, &bytes, "json");
    assert_eq!(machine.status.code(), Some(1));
    assert!(machine.stdout.is_empty());
    let doc: Value = serde_json::from_slice(&machine.stderr).unwrap();
    assert_eq!(doc["code"], "invalid_class");
    assert!(doc["error"].as_str().unwrap().contains(holder));
}

#[test]
fn grants_file_read_refusals_follow_output_mode() {
    let (root, group) = setup_group();
    let args = load_args(&group);
    let oversized = vec![b' '; 256 * 1024 + 1];

    // Piped stdout is the machine form: one JSON object with a stable code.
    let machine = run(&root, &args, Some(&oversized));
    assert_eq!(machine.status.code(), Some(1));
    assert!(machine.stdout.is_empty());
    let doc: Value = serde_json::from_slice(&machine.stderr).unwrap();
    assert_eq!(doc["code"], "house_input");
    assert_eq!(doc["error"], "house catalog exceeds 256 KiB");

    // FORMATION_FORMAT=human gives the readable first line.
    let human = run_with_format(&root, &args, &oversized, "human");
    assert_eq!(human.status.code(), Some(1));
    assert!(human.stdout.is_empty());
    assert_eq!(
        String::from_utf8(human.stderr).unwrap(),
        "error: house catalog exceeds 256 KiB\n"
    );

    // Unreadable stdin, here a directory, is coded in machine mode too.
    let directory = File::open(root.path()).unwrap();
    let unreadable = root
        .command(env!("CARGO_BIN_EXE_formation"))
        .args(&args)
        .stdin(Stdio::from(directory))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    assert_eq!(unreadable.status.code(), Some(1));
    assert!(unreadable.stdout.is_empty());
    let doc: Value = serde_json::from_slice(&unreadable.stderr).unwrap();
    assert_eq!(doc["code"], "house_input");
    assert!(!doc["error"].as_str().unwrap().is_empty());
}

#[test]
fn house_commands_accept_a_catalog_at_the_stdin_limit() {
    let (root, group) = setup_group();
    let mut catalog = serde_json::to_vec(&file()).unwrap();
    catalog.resize(256 * 1024, b' ');
    for args in [vec!["house", "check"], load_args(&group)] {
        let out = run(&root, &args, Some(&catalog));
        assert!(out.status.success(), "{args:?}: {out:?}");
    }
}

#[test]
fn house_load_renders_human_summary_and_preserves_json_and_piped_modes() {
    let (root, group) = setup_group();
    let args = load_args(&group);
    let first_bytes = serde_json::to_vec(&file()).unwrap();

    // Human mode renders a concise summary instead of raw JSON.
    let human = run_with_format(&root, &args, &first_bytes, "human");
    assert!(human.status.success(), "{human:?}");
    let text = String::from_utf8(human.stdout).unwrap();
    assert!(
        text.contains("house catalog version 1 loaded: 0 classes, 0 subjects, 2 grants, 0 rules"),
        "{text}"
    );
    assert!(text.contains("notified: 0-colonel, site-lt"), "{text}");
    assert!(!text.trim_start().starts_with('{'), "{text}");

    // Idempotent rerun reports unchanged in human mode.
    let unchanged = run_with_format(&root, &args, &first_bytes, "human");
    assert!(unchanged.status.success(), "{unchanged:?}");
    let unchanged_text = String::from_utf8(unchanged.stdout).unwrap();
    assert!(
        unchanged_text.contains(
            "house catalog version 1 unchanged: 0 classes, 0 subjects, 2 grants, 0 rules"
        ),
        "{unchanged_text}"
    );
    assert!(!unchanged_text.contains("notified:"), "{unchanged_text}");

    // Explicit `--json` overrides `FORMATION_FORMAT=human`.
    let mut json_args = load_args(&group);
    json_args.push("--json");
    let explicit = run_with_format(&root, &json_args, &first_bytes, "human");
    assert!(explicit.status.success(), "{explicit:?}");
    let explicit_doc: Value = serde_json::from_slice(&explicit.stdout).unwrap();
    assert_eq!(explicit_doc["loaded"], true);
    assert_eq!(explicit_doc["unchanged"], true);

    // Replacing with a v2 catalog naming an unstaffed workspace reports replaced + unstaffed
    // workspace names in human mode, while piped stdout without `--json` preserves JSON.
    let v2 = json!({
        "version": 2,
        "subjects": [{"name": "land", "covers": "Landing changes"}],
        "rules": [
            {
                "id": "r-ghost",
                "to": ["lieutenant"],
                "workspace": ["ghost-ws"],
                "about": ["land"],
                "rule": "Keep changes small.",
                "source": "house test"
            }
        ]
    });
    let v2_bytes = serde_json::to_vec(&v2).unwrap();
    let replaced_human = run_with_format(&root, &args, &v2_bytes, "human");
    assert!(replaced_human.status.success(), "{replaced_human:?}");
    let replaced_text = String::from_utf8(replaced_human.stdout).unwrap();
    assert!(
        replaced_text.contains("replaced 2 grants, 0 rules"),
        "{replaced_text}"
    );
    assert!(
        replaced_text.contains("unstaffed workspaces: ghost-ws"),
        "{replaced_text}"
    );

    let piped = run(&root, &args, Some(&v2_bytes));
    assert!(piped.status.success(), "{piped:?}");
    let piped_doc: Value = serde_json::from_slice(&piped.stdout).unwrap();
    assert_eq!(piped_doc["loaded"], true);
    assert_eq!(piped_doc["unchanged"], true);
}
