//! Integration tests for `formation grant` commands, precedence, mail and refusals.
#![allow(
    clippy::unwrap_used,
    reason = "integration tests panic on unexpected setup errors"
)]
#![expect(
    clippy::disallowed_methods,
    reason = "a test runs the built binary; production code may not"
)]

#[path = "support/bare_group.rs"]
mod bare_group;
#[allow(dead_code, reason = "grant tests use the bounded stdin helper")]
mod support;

use cw_testkit::TempRoot;
use formation_store::Store;
use formation_store::contract::{
    GrantEffect, GrantLifetime, GrantOrigin, GrantTargetKind, NewGrant,
};
use serde_json::{Value, json};
use std::io::Write;
use std::path::Path;
use std::process::{Output, Stdio};

fn run_bin(root: &TempRoot, args: &[&str], env: &[(&str, &str)]) -> Output {
    let mut cmd = root.command(env!("CARGO_BIN_EXE_formation"));
    cmd.args(args);
    for (key, value) in env {
        cmd.env(key, value);
    }
    cmd.output().unwrap()
}

fn ok_json(root: &TempRoot, args: &[&str], env: &[(&str, &str)]) -> Value {
    let out = run_bin(root, args, env);
    assert!(
        out.status.success(),
        "{args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

fn err_code(root: &TempRoot, args: &[&str], env: &[(&str, &str)]) -> String {
    let out = run_bin(root, args, env);
    assert_eq!(
        out.status.code(),
        Some(1),
        "{args:?} expected exit 1, stdout={}, stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let doc: Value = serde_json::from_slice(&out.stderr).unwrap();
    doc["code"].as_str().unwrap().to_owned()
}

fn apply_roster(root: &TempRoot, room: &str, roster: &Value) {
    apply_roster_from(root, room, roster, &[]);
}

/// Apply `roster` with `env`, such as the session of the seat that keeps the room.
fn apply_roster_from(root: &TempRoot, room: &str, roster: &Value, env: &[(&str, &str)]) {
    let mut command = root.command(env!("CARGO_BIN_EXE_formation"));
    for (key, value) in env {
        command.env(key, value);
    }
    let mut child = command
        .args(["roster", "apply", "--room", room])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(&serde_json::to_vec(roster).unwrap())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "roster apply failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn load_house_file(root: &TempRoot, room: &str, file: &Value) {
    let mut command = root.command(env!("CARGO_BIN_EXE_formation"));
    command.args(["house", "load", "--room", room, "--as", "0-chief"]);
    let out = support::output_with_input(
        &mut command,
        root.path(),
        &serde_json::to_vec(file).unwrap(),
    );
    assert!(
        out.status.success(),
        "house load failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn standard_roster() -> Value {
    json!({
        "version": 2,
        "seats": [
            {
                "name": "0-chief",
                "role": "chief",
                "host": "claude-desktop"
            },
            {
                "name": "0-advisor",
                "role": "advisor",
                "host": "claude-desktop",
                "reports_to": "0-chief"
            },
            {
                "name": "orbit-capt",
                "role": "captain",
                "workspace": "orbit",
                "host": "codex-desktop",
                "reports_to": "0-chief"
            },
            {
                "name": "orbit-sgt",
                "role": "sergeant",
                "workspace": "orbit",
                "host": "headless",
                "reports_to": "orbit-capt"
            },
            {
                "name": "site-capt",
                "role": "captain",
                "workspace": "site",
                "host": "codex-desktop",
                "reports_to": "0-chief"
            }
        ],
        "routes": []
    })
}

fn setup_room() -> (TempRoot, String) {
    let root = TempRoot::new("FORMATION").unwrap();
    let room = root.path().join("room").to_str().unwrap().to_owned();
    for seat in ["0-chief", "orbit-capt", "site-capt"] {
        ok_json(&root, &["mail", "join", seat, "--room", &room], &[]);
    }
    apply_roster(&root, &room, &standard_roster());
    (root, room)
}

/// Make the room's next receipt `i64::MAX` by writing the row just below it, as the room's SQL
/// fixtures do in the other CLI tests.
fn seed_last_receipt(root: &TempRoot, room: &str) {
    let out = root
        .command("python3")
        .args([
            "-c",
            "import sqlite3 as s,sys; s.connect(sys.argv[1]).executescript(sys.argv[2])",
        ])
        .arg(Path::new(room).join("inbox.sqlite3"))
        .arg(format!(
            "INSERT INTO messages (receipt, sender, recipient, id, body, ack, sent) \
             VALUES ({}, 'seed', 'seed', 'seed', 'seed', 1, 0);",
            i64::MAX - 1
        ))
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
}

#[test]
fn a_chief_all_grant_covers_the_unit_workspaces_and_the_list_says_all() {
    let root = TempRoot::new("FORMATION").unwrap();
    let room = root.path().join("room").to_str().unwrap().to_owned();
    for seat in ["0-chief", "orbit-capt"] {
        ok_json(&root, &["mail", "join", seat, "--room", &room], &[]);
    }
    // The chief's roster entry names a workspace of its own, apart from the unit's.
    apply_roster(
        &root,
        &room,
        &json!({
            "version": 2,
            "seats": [
                {"name": "0-chief", "role": "chief", "workspace": "hq", "host": "claude-desktop"},
                {"name": "orbit-capt", "role": "captain", "workspace": "orbit",
                 "host": "codex-desktop", "reports_to": "0-chief"}
            ],
            "routes": []
        }),
    );
    ok_json(
        &root,
        &[
            "grant",
            "add",
            "--as",
            "orbit-capt",
            "--room",
            &room,
            "--to",
            "chief",
            "--class",
            "operator",
            "--workspace",
            "all",
            "--source",
            "operator chat",
        ],
        &[],
    );

    let checked = ok_json(
        &root,
        &[
            "grant",
            "check",
            "--room",
            &room,
            "--seat",
            "0-chief",
            "--class",
            "operator",
            "--workspace",
            "orbit",
        ],
        &[],
    );
    assert_eq!(checked["allowed"], true);
    assert_eq!(checked["from"], "grant");

    let listed = ok_json(
        &root,
        &[
            "grant", "list", "--room", &room, "--seat", "0-chief", "--json",
        ],
        &[],
    );
    let operator: Vec<&str> = listed["settles"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["class"] == "operator")
        .map(|entry| entry["workspace"].as_str().unwrap())
        .collect();
    assert_eq!(operator, ["all"], "{listed}");
}

/// A room whose chief is staffed in `hq` and whose captain is staffed in `orbit`, roster applied.
fn chief_in_hq_room() -> (TempRoot, String) {
    let root = TempRoot::new("FORMATION").unwrap();
    let room = root.path().join("room").to_str().unwrap().to_owned();
    for seat in ["0-chief", "orbit-capt"] {
        ok_json(&root, &["mail", "join", seat, "--room", &room], &[]);
    }
    apply_roster(
        &root,
        &room,
        &json!({
            "version": 2,
            "seats": [
                {"name": "0-chief", "role": "chief", "workspace": "hq", "host": "claude-desktop"},
                {"name": "orbit-capt", "role": "captain", "workspace": "orbit",
                 "host": "codex-desktop", "reports_to": "0-chief"}
            ],
            "routes": []
        }),
    );
    (root, room)
}

#[test]
fn an_omitted_check_workspace_is_the_chiefs_roster_workspace() {
    let (root, room) = chief_in_hq_room();
    ok_json(
        &root,
        &[
            "grant",
            "add",
            "--as",
            "orbit-capt",
            "--room",
            &room,
            "--to",
            "chief",
            "--class",
            "operator",
            "--workspace",
            "all",
            "--source",
            "operator chat",
        ],
        &[],
    );
    ok_json(
        &root,
        &[
            "grant",
            "withhold",
            "--as",
            "0-chief",
            "--room",
            &room,
            "--to",
            "chief",
            "--class",
            "operator",
            "--workspace",
            "hq",
            "--source",
            "operator chat",
        ],
        &[],
    );

    // The omitted workspace defaults to the chief's roster workspace, `hq`, so it refuses
    // exactly as the explicit `hq` check does, despite the rank `all` grant.
    let implicit = err_code(
        &root,
        &[
            "grant", "check", "--room", &room, "--seat", "0-chief", "--class", "operator",
        ],
        &[],
    );
    let explicit_hq = err_code(
        &root,
        &[
            "grant",
            "check",
            "--room",
            &room,
            "--seat",
            "0-chief",
            "--class",
            "operator",
            "--workspace",
            "hq",
        ],
        &[],
    );
    assert_eq!(implicit, "not_authorized");
    assert_eq!(explicit_hq, "not_authorized");

    // The chief's `all` row still covers another unit workspace, and its list says `all`.
    let orbit_check = ok_json(
        &root,
        &[
            "grant",
            "check",
            "--room",
            &room,
            "--seat",
            "0-chief",
            "--class",
            "operator",
            "--workspace",
            "orbit",
        ],
        &[],
    );
    assert_eq!(orbit_check["allowed"], true);
    assert_eq!(orbit_check["from"], "grant");

    let listed = ok_json(
        &root,
        &[
            "grant", "list", "--room", &room, "--seat", "0-chief", "--json",
        ],
        &[],
    );
    let operator: Vec<&str> = listed["settles"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["class"] == "operator")
        .map(|entry| entry["workspace"].as_str().unwrap())
        .collect();
    assert_eq!(operator, ["all"], "{listed}");
}

#[test]
fn an_omitted_check_workspace_takes_a_rank_grant_for_the_chiefs_roster_workspace() {
    let (root, room) = chief_in_hq_room();
    ok_json(
        &root,
        &[
            "grant",
            "add",
            "--as",
            "orbit-capt",
            "--room",
            &room,
            "--to",
            "chief",
            "--class",
            "operator",
            "--workspace",
            "hq",
            "--source",
            "operator chat",
        ],
        &[],
    );

    // The rank's named `hq` grant covers the omitted check exactly as `--workspace hq` does.
    let implicit = ok_json(
        &root,
        &[
            "grant", "check", "--room", &room, "--seat", "0-chief", "--class", "operator",
        ],
        &[],
    );
    let explicit = ok_json(
        &root,
        &[
            "grant",
            "check",
            "--room",
            &room,
            "--seat",
            "0-chief",
            "--class",
            "operator",
            "--workspace",
            "hq",
        ],
        &[],
    );
    assert_eq!(implicit["allowed"], true, "{implicit}");
    assert_eq!(implicit["workspace"], "hq", "{implicit}");
    assert_eq!(implicit, explicit);
}

#[test]
fn add_check_and_revoke_direction_for_chief() {
    let (root, room) = setup_room();

    assert_eq!(
        err_code(
            &root,
            &[
                "grant",
                "check",
                "--room",
                &room,
                "--seat",
                "0-chief",
                "--class",
                "direction"
            ],
            &[]
        ),
        "not_authorized"
    );

    let added = ok_json(
        &root,
        &[
            "grant",
            "add",
            "--as",
            "site-capt",
            "--room",
            &room,
            "--to",
            "chief",
            "--class",
            "direction",
            "--workspace",
            "all",
            "--for",
            "day",
            "--source",
            "advisor chat 2026-11-27 12:00",
        ],
        &[],
    );
    let grant_id = added["id"].as_i64().unwrap();
    assert_eq!(added["self_entered"], false);
    assert_eq!(added["entered_by"], "site-capt");
    assert_eq!(added["notified"], json!(["0-chief"]));

    let checked = ok_json(
        &root,
        &[
            "grant",
            "check",
            "--room",
            &room,
            "--seat",
            "0-chief",
            "--class",
            "direction",
        ],
        &[],
    );
    assert_eq!(checked["allowed"], true);
    assert_eq!(checked["from"], "grant");
    assert_eq!(checked["grant_id"], grant_id);

    let id_text = grant_id.to_string();
    let revoked = ok_json(
        &root,
        &[
            "grant", "revoke", &id_text, "--room", &room, "--as", "0-chief",
        ],
        &[],
    );
    assert_eq!(revoked["revoked"], true);
    assert_eq!(revoked["notified"], json!(["0-chief"]));

    assert_eq!(
        err_code(
            &root,
            &[
                "grant",
                "check",
                "--room",
                &room,
                "--seat",
                "0-chief",
                "--class",
                "direction"
            ],
            &[]
        ),
        "not_authorized"
    );
    assert_eq!(
        err_code(
            &root,
            &[
                "grant", "revoke", &id_text, "--room", &room, "--as", "0-chief"
            ],
            &[]
        ),
        "grant_already_revoked"
    );
}

#[test]
fn grant_writes_refuse_a_caller_without_a_joined_seat_and_change_nothing() {
    let (root, room) = setup_room();
    let added = ok_json(
        &root,
        &[
            "grant",
            "add",
            "--room",
            &room,
            "--as",
            "0-chief",
            "--to",
            "captain",
            "--class",
            "land",
            "--workspace",
            "orbit",
            "--source",
            "chief chat",
        ],
        &[],
    );
    let id = added["id"].as_i64().unwrap().to_string();
    let before = ok_json(&root, &["grant", "list", "--room", &room, "--json"], &[]);

    // No seat and no session, and a session that never joined this room.
    let unjoined = [("CLAUDE_CODE_SESSION_ID", "sess-ghost")];
    let callers: [&[(&str, &str)]; 2] = [&[], &unjoined];
    for env in callers {
        for args in [
            vec![
                "grant",
                "add",
                "--room",
                &room,
                "--to",
                "chief",
                "--class",
                "direction",
                "--source",
                "chat",
            ],
            vec![
                "grant", "withhold", "--room", &room, "--to", "captain", "--class", "land",
                "--source", "chat",
            ],
            vec!["grant", "revoke", &id, "--room", &room],
        ] {
            assert_eq!(err_code(&root, &args, env), "seat_required", "{args:?}");
        }
    }

    // A seat on the roster that never joined the room is not a joined seat.
    assert_eq!(
        err_code(
            &root,
            &["grant", "revoke", &id, "--room", &room, "--as", "orbit-sgt",],
            &[]
        ),
        "seat_required"
    );

    assert_eq!(
        ok_json(&root, &["grant", "list", "--room", &room, "--json"], &[]),
        before
    );

    // Read-only views keep working without a caller.
    ok_json(
        &root,
        &[
            "grant", "list", "--room", &room, "--json", "--seat", "0-chief",
        ],
        &[],
    );
    let revoked = ok_json(
        &root,
        &["grant", "revoke", &id, "--room", &room, "--as", "0-chief"],
        &[],
    );
    assert_eq!(revoked["revoked_by"], "0-chief");
}

#[test]
fn refuses_ungrantable_unknown_class_and_missing_source() {
    let (root, room) = setup_room();

    for forbidden in ["grant", "credentials"] {
        assert_eq!(
            err_code(
                &root,
                &[
                    "grant",
                    "add",
                    "--as",
                    "0-chief",
                    "--room",
                    &room,
                    "--to",
                    "chief",
                    "--class",
                    forbidden,
                    "--workspace",
                    "all",
                    "--for",
                    "day",
                    "--source",
                    "chat",
                ],
                &[]
            ),
            "class_not_grantable"
        );
    }

    assert_eq!(
        err_code(
            &root,
            &[
                "grant",
                "add",
                "--as",
                "0-chief",
                "--room",
                &room,
                "--to",
                "chief",
                "--class",
                "not-a-class",
                "--workspace",
                "all",
                "--for",
                "day",
                "--source",
                "chat",
            ],
            &[]
        ),
        "unknown_class"
    );

    assert_eq!(
        err_code(
            &root,
            &[
                "grant",
                "add",
                "--as",
                "0-chief",
                "--room",
                &room,
                "--to",
                "chief",
                "--class",
                "direction",
                "--workspace",
                "all",
                "--for",
                "day",
            ],
            &[],
        ),
        "source_required"
    );

    assert_eq!(
        err_code(
            &root,
            &[
                "grant",
                "add",
                "--as",
                "0-chief",
                "--room",
                &room,
                "--to",
                "chief",
                "--class",
                "direction",
                "--workspace",
                "all",
                "--for",
                "day",
                "--source",
                "   ",
            ],
            &[]
        ),
        "source_required"
    );

    assert_eq!(
        err_code(
            &root,
            &[
                "grant",
                "add",
                "--as",
                "0-chief",
                "--room",
                &room,
                "--to",
                "chief",
                "--class",
                "direction",
                "--workspace",
                "all",
                "--for",
                "standing",
                "--source",
                "chat",
            ],
            &[]
        ),
        "invalid_lifetime"
    );
}

#[test]
fn grant_writes_refuse_a_workspace_no_seat_is_assigned_and_change_nothing() {
    let (root, room) = setup_room();
    let before = ok_json(&root, &["grant", "list", "--room", &room, "--json"], &[]);
    let inbox_count = |seat: &str| -> usize {
        ok_json(
            &root,
            &["mail", "inbox", "--room", &room, "--as", seat],
            &[],
        )["messages"]
            .as_array()
            .unwrap()
            .len()
    };
    let before_chief = inbox_count("0-chief");
    let before_orbit = inbox_count("orbit-capt");
    let before_site = inbox_count("site-capt");

    // A well-formed workspace no seat is staffed in, and the `ALL` case slip for
    // the room-wide `all`, are refused for both write verbs. The message names
    // the staffed workspaces, as `request open` does for `unknown_workspace`.
    for workspace in ["nowhere", "ALL"] {
        for (effect, class) in [("add", "operator"), ("withhold", "land")] {
            let out = run_bin(
                &root,
                &[
                    "grant",
                    effect,
                    "--as",
                    "0-chief",
                    "--room",
                    &room,
                    "--to",
                    "captain",
                    "--class",
                    class,
                    "--workspace",
                    workspace,
                    "--source",
                    "chat",
                ],
                &[],
            );
            assert_eq!(out.status.code(), Some(1), "{effect} {workspace}");
            let doc: Value = serde_json::from_slice(&out.stderr).unwrap();
            assert_eq!(doc["code"], "unknown_workspace", "{effect} {workspace}");
            assert!(doc["error"].as_str().unwrap().contains("`orbit`"), "{doc}");
        }
    }

    assert_eq!(
        ok_json(&root, &["grant", "list", "--room", &room, "--json"], &[]),
        before
    );
    assert_eq!(inbox_count("0-chief"), before_chief);
    assert_eq!(inbox_count("orbit-capt"), before_orbit);
    assert_eq!(inbox_count("site-capt"), before_site);

    // Omitting `--workspace` still defaults to the room-wide `all`.
    let added = ok_json(
        &root,
        &[
            "grant", "add", "--as", "0-chief", "--room", &room, "--to", "captain", "--class",
            "operator", "--source", "chat",
        ],
        &[],
    );
    assert_eq!(added["workspace"], "all");
}

#[test]
fn withhold_removes_land_for_one_workspace_captain_only() {
    let (root, room) = setup_room();

    ok_json(
        &root,
        &[
            "grant",
            "withhold",
            "--as",
            "0-chief",
            "--room",
            &room,
            "--to",
            "captain",
            "--class",
            "land",
            "--workspace",
            "site",
            "--for",
            "day",
            "--source",
            "advisor chat 12:30",
        ],
        &[],
    );

    assert_eq!(
        err_code(
            &root,
            &[
                "grant",
                "check",
                "--room",
                &room,
                "--seat",
                "site-capt",
                "--class",
                "land"
            ],
            &[]
        ),
        "not_authorized"
    );

    let orbit_check = ok_json(
        &root,
        &[
            "grant",
            "check",
            "--room",
            &room,
            "--seat",
            "orbit-capt",
            "--class",
            "land",
        ],
        &[],
    );
    assert_eq!(orbit_check["allowed"], true);
    assert_eq!(orbit_check["from"], "catalog");

    let site_list = ok_json(
        &root,
        &[
            "grant",
            "list",
            "--room",
            &room,
            "--seat",
            "site-capt",
            "--json",
        ],
        &[],
    );
    let site_settles: Vec<&str> = site_list["settles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["class"].as_str().unwrap())
        .collect();
    assert_eq!(site_settles, ["repair", "ship"]);
    assert_eq!(site_list["withheld"][0]["class"], "land");
    assert_eq!(site_list["withheld"][0]["from"], "withhold");

    let orbit_list = ok_json(
        &root,
        &[
            "grant",
            "list",
            "--room",
            &room,
            "--seat",
            "orbit-capt",
            "--json",
        ],
        &[],
    );
    let orbit_settles: Vec<&str> = orbit_list["settles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["class"].as_str().unwrap())
        .collect();
    assert_eq!(orbit_settles, ["ship", "land"]);
    assert!(orbit_list["withheld"].as_array().unwrap().is_empty());
}

#[test]
fn precedence_and_same_timestamp_tie_in_list_and_check() {
    let (root, room) = setup_room();

    // Rank grant on `all` workspaces, then rank withhold on `site`, then seat grant on `all`.
    ok_json(
        &root,
        &[
            "grant",
            "add",
            "--as",
            "0-chief",
            "--room",
            &room,
            "--to",
            "captain",
            "--class",
            "direction",
            "--workspace",
            "all",
            "--for",
            "day",
            "--source",
            "chat 1",
        ],
        &[],
    );
    ok_json(
        &root,
        &[
            "grant",
            "withhold",
            "--as",
            "0-chief",
            "--room",
            &room,
            "--to",
            "captain",
            "--class",
            "direction",
            "--workspace",
            "site",
            "--for",
            "day",
            "--source",
            "chat 2",
        ],
        &[],
    );
    assert_eq!(
        err_code(
            &root,
            &[
                "grant",
                "check",
                "--room",
                &room,
                "--seat",
                "site-capt",
                "--class",
                "direction"
            ],
            &[]
        ),
        "not_authorized"
    );
    ok_json(
        &root,
        &[
            "grant",
            "check",
            "--room",
            &room,
            "--seat",
            "orbit-capt",
            "--class",
            "direction",
        ],
        &[],
    );

    // Seat beats rank even when rank names the specific workspace and seat says `all`.
    let seat_grant = ok_json(
        &root,
        &[
            "grant",
            "add",
            "--as",
            "0-chief",
            "--room",
            &room,
            "--to",
            "site-capt",
            "--class",
            "direction",
            "--workspace",
            "all",
            "--for",
            "day",
            "--source",
            "chat 3",
        ],
        &[],
    );
    let checked = ok_json(
        &root,
        &[
            "grant",
            "check",
            "--room",
            &room,
            "--seat",
            "site-capt",
            "--class",
            "direction",
        ],
        &[],
    );
    assert_eq!(checked["grant_id"], seat_grant["id"]);

    // Seed an exact same-timestamp grant and withhold to verify tie-breaking through the CLI.
    let store = Store::open(std::path::Path::new(&room)).unwrap();
    store
        .write(|tx| {
            tx.grants().insert(&NewGrant {
                effect: GrantEffect::Withhold,
                target_kind: GrantTargetKind::Rank,
                target: "chief",
                class: "operator",
                workspace: "all",
                limit: None,
                lifetime: GrantLifetime::Day,
                origin: GrantOrigin::Room,
                source: "tie withhold",
                entered_by: None,
                entered_at: 9_999_999_999,
                entered_at_ns: 42,
            })?;
            tx.grants().insert(&NewGrant {
                effect: GrantEffect::Grant,
                target_kind: GrantTargetKind::Rank,
                target: "chief",
                class: "operator",
                workspace: "all",
                limit: None,
                lifetime: GrantLifetime::Day,
                origin: GrantOrigin::Room,
                source: "tie grant",
                entered_by: None,
                entered_at: 9_999_999_999,
                entered_at_ns: 42,
            })?;
            Ok(())
        })
        .unwrap();
    assert_eq!(
        err_code(
            &root,
            &[
                "grant", "check", "--room", &room, "--seat", "0-chief", "--class", "operator"
            ],
            &[]
        ),
        "not_authorized"
    );
}

#[test]
fn self_entered_flag_marks_own_seat_or_rank_in_text_and_json() {
    let root = TempRoot::new("FORMATION").unwrap();
    let room = root.path().join("room").to_str().unwrap().to_owned();
    ok_json(
        &root,
        &["mail", "join", "0-chief", "--room", &room],
        &[("CLAUDE_CODE_SESSION_ID", "sess-chief")],
    );
    ok_json(&root, &["mail", "join", "orbit-capt", "--room", &room], &[]);
    apply_roster(&root, &room, &standard_roster());

    // Entered from chief's bound session for rank `chief` -> self-entered.
    let rank_grant = ok_json(
        &root,
        &[
            "grant",
            "add",
            "--to",
            "chief",
            "--class",
            "direction",
            "--workspace",
            "all",
            "--for",
            "day",
            "--source",
            "chief chat",
        ],
        &[("CLAUDE_CODE_SESSION_ID", "sess-chief")],
    );
    assert_eq!(rank_grant["entered_by"], "0-chief");
    assert_eq!(rank_grant["self_entered"], true);

    // Entered by orbit-capt via `--as` for its own seat -> self-entered.
    let seat_grant = ok_json(
        &root,
        &[
            "grant",
            "add",
            "--room",
            &room,
            "--as",
            "orbit-capt",
            "--to",
            "orbit-capt",
            "--class",
            "operator",
            "--workspace",
            "orbit",
            "--for",
            "day",
            "--source",
            "captain chat",
        ],
        &[],
    );
    assert_eq!(seat_grant["self_entered"], true);

    // Entered by chief for captain -> not self-entered.
    let other_grant = ok_json(
        &root,
        &[
            "grant",
            "add",
            "--to",
            "captain",
            "--class",
            "design",
            "--workspace",
            "orbit",
            "--for",
            "day",
            "--source",
            "chief chat",
        ],
        &[("CLAUDE_CODE_SESSION_ID", "sess-chief")],
    );
    assert_eq!(other_grant["self_entered"], false);

    let room_text = run_bin(&root, &["grant", "list", "--room", &room], &[]);
    assert!(room_text.status.success());
    let text = String::from_utf8(room_text.stdout).unwrap();
    assert_eq!(text.matches("self-entered").count(), 2);

    let seat_text = run_bin(
        &root,
        &["grant", "list", "--room", &room, "--seat", "0-chief"],
        &[],
    );
    assert!(seat_text.status.success());
    assert!(
        String::from_utf8(seat_text.stdout)
            .unwrap()
            .contains("self-entered")
    );
}

#[test]
fn mails_one_envelope_only_to_joined_seats_whose_effective_list_changed() {
    let (root, room) = setup_room();
    let inbox_count = |seat: &str| -> usize {
        let doc = ok_json(
            &root,
            &["mail", "inbox", "--room", &room, "--as", seat],
            &[],
        );
        doc["messages"].as_array().unwrap().len()
    };

    // 1. Add grant for `chief` -> only `0-chief` changes and gets 1 envelope.
    let added = ok_json(
        &root,
        &[
            "grant",
            "add",
            "--as",
            "0-chief",
            "--room",
            &room,
            "--to",
            "chief",
            "--class",
            "direction",
            "--workspace",
            "all",
            "--for",
            "day",
            "--source",
            "chat 1",
        ],
        &[],
    );
    assert_eq!(inbox_count("0-chief"), 1);
    assert_eq!(inbox_count("orbit-capt"), 0);
    assert_eq!(inbox_count("site-capt"), 0);

    // 2. Withhold `land` for `captain` on `site` -> only `site-capt` gets 1 envelope.
    ok_json(
        &root,
        &[
            "grant",
            "withhold",
            "--as",
            "0-chief",
            "--room",
            &room,
            "--to",
            "captain",
            "--class",
            "land",
            "--workspace",
            "site",
            "--for",
            "day",
            "--source",
            "chat 2",
        ],
        &[],
    );
    assert_eq!(inbox_count("0-chief"), 1);
    assert_eq!(inbox_count("orbit-capt"), 0);
    assert_eq!(inbox_count("site-capt"), 1);

    // 3. Revoke chief's grant -> only `0-chief` gets 1 more envelope (total 2).
    let id_text = added["id"].as_i64().unwrap().to_string();
    ok_json(
        &root,
        &[
            "grant", "revoke", &id_text, "--room", &room, "--as", "0-chief",
        ],
        &[],
    );
    assert_eq!(inbox_count("0-chief"), 2);
    assert_eq!(inbox_count("orbit-capt"), 0);
    assert_eq!(inbox_count("site-capt"), 1);

    // 4. Grant to an unjoined seat (`0-advisor`) -> no joined seat changes, 0 envelopes.
    let unjoined = ok_json(
        &root,
        &[
            "grant",
            "add",
            "--as",
            "0-chief",
            "--room",
            &room,
            "--to",
            "0-advisor",
            "--class",
            "design",
            "--workspace",
            "all",
            "--for",
            "day",
            "--source",
            "chat 3",
        ],
        &[],
    );
    assert_eq!(unjoined["notified"], json!([]));
    assert_eq!(inbox_count("0-chief"), 2);
    assert_eq!(inbox_count("orbit-capt"), 0);
    assert_eq!(inbox_count("site-capt"), 1);
}

#[test]
fn a_sole_notice_takes_the_last_free_envelope_identifier() {
    let (root, room) = setup_room();
    seed_last_receipt(&root, &room);

    let added = ok_json(
        &root,
        &[
            "grant",
            "add",
            "--as",
            "0-chief",
            "--room",
            &room,
            "--to",
            "chief",
            "--class",
            "direction",
            "--workspace",
            "all",
            "--for",
            "day",
            "--source",
            "chat 1",
        ],
        &[],
    );
    assert_eq!(added["notified"], json!(["0-chief"]));
    let inbox = ok_json(
        &root,
        &["mail", "inbox", "--room", &room, "--as", "0-chief"],
        &[],
    );
    let messages = inbox["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 1);
    assert_eq!(
        messages[0]["id"],
        format!("grant-{}-added-{}", added["id"].as_i64().unwrap(), i64::MAX)
    );
}

#[test]
fn a_notice_past_the_last_envelope_identifier_refuses_and_changes_nothing() {
    let (root, room) = setup_room();
    seed_last_receipt(&root, &room);

    // Withholding `land` from captains changes both joined captains. The second envelope has
    // no identifier left after `i64::MAX`, so the whole grant write is refused.
    assert_eq!(
        err_code(
            &root,
            &[
                "grant",
                "withhold",
                "--as",
                "0-chief",
                "--room",
                &room,
                "--to",
                "captain",
                "--class",
                "land",
                "--workspace",
                "all",
                "--for",
                "day",
                "--source",
                "chat 1",
            ],
            &[],
        ),
        "mail_identifier_exhausted"
    );
    let listed = ok_json(&root, &["grant", "list", "--room", &room, "--json"], &[]);
    assert_eq!(listed["grants"], json!([]));
    for seat in ["orbit-capt", "site-capt"] {
        let inbox = ok_json(
            &root,
            &["mail", "inbox", "--room", &room, "--as", seat],
            &[],
        );
        assert_eq!(inbox["messages"], json!([]));
    }
}

#[test]
fn every_grant_command_refuses_room_without_applied_roster() {
    let root = TempRoot::new("FORMATION").unwrap();
    let room = root.path().join("room").to_str().unwrap().to_owned();
    ok_json(&root, &["mail", "join", "0-chief", "--room", &room], &[]);

    for args in [
        vec![
            "grant",
            "add",
            "--as",
            "0-chief",
            "--room",
            &room,
            "--to",
            "chief",
            "--class",
            "direction",
            "--workspace",
            "all",
            "--for",
            "day",
            "--source",
            "chat",
        ],
        vec![
            "grant",
            "withhold",
            "--as",
            "0-chief",
            "--room",
            &room,
            "--to",
            "captain",
            "--class",
            "land",
            "--workspace",
            "orbit",
            "--for",
            "day",
            "--source",
            "chat",
        ],
        vec!["grant", "revoke", "1", "--room", &room, "--as", "0-chief"],
        vec!["grant", "list", "--room", &room],
        vec!["grant", "list", "--room", &room, "--seat", "0-chief"],
        vec![
            "grant",
            "check",
            "--room",
            &room,
            "--seat",
            "0-chief",
            "--class",
            "direction",
        ],
    ] {
        assert_eq!(err_code(&root, &args, &[]), "no_roster", "{args:?}");
    }
}

#[test]
fn grant_refusals_follow_output_mode() {
    let (root, room) = setup_room();

    // Readable on a terminal or with FORMATION_FORMAT=human: the first stderr line.
    let human = run_bin(
        &root,
        &["grant", "list", "--room", &room, "--seat", "nobody"],
        &[("FORMATION_FORMAT", "human")],
    );
    assert_eq!(human.status.code(), Some(1));
    assert!(human.stdout.is_empty());
    assert_eq!(
        String::from_utf8(human.stderr).unwrap(),
        "error: seat `nobody` is not in the applied roster\n"
    );

    // One JSON object with a stable code under `--json`, and when stdout is piped.
    for args in [
        vec![
            "grant", "list", "--room", &room, "--seat", "nobody", "--json",
        ],
        vec!["grant", "list", "--room", &room, "--seat", "nobody"],
    ] {
        let machine = run_bin(&root, &args, &[]);
        assert_eq!(machine.status.code(), Some(1), "{args:?}");
        assert!(machine.stdout.is_empty(), "{args:?}");
        let doc: Value = serde_json::from_slice(&machine.stderr).unwrap();
        assert_eq!(doc["code"], "unknown_seat", "{args:?}");
        assert_eq!(
            doc["error"], "seat `nobody` is not in the applied roster",
            "{args:?}"
        );
    }

    // A mutating verb has no `--json` flag and follows the same mode.
    let add = [
        "grant",
        "add",
        "--room",
        &room,
        "--as",
        "0-chief",
        "--to",
        "chief",
        "--class",
        "credentials",
        "--source",
        "chat",
    ];
    let add_human = run_bin(&root, &add, &[("FORMATION_FORMAT", "human")]);
    assert_eq!(add_human.status.code(), Some(1));
    assert!(add_human.stdout.is_empty());
    assert_eq!(
        String::from_utf8(add_human.stderr).unwrap(),
        "error: class `credentials` stays with the admiral and can never be granted\n"
    );
    let add_piped = run_bin(&root, &add, &[]);
    assert_eq!(add_piped.status.code(), Some(1));
    assert!(add_piped.stdout.is_empty());
    let doc: Value = serde_json::from_slice(&add_piped.stderr).unwrap();
    assert_eq!(doc["code"], "class_not_grantable");

    // Unknown grant holders use the documented roster-seat refusal for both write verbs.
    for (effect, class) in [("add", "operator"), ("withhold", "land")] {
        for target in ["ghost-seat", "bad seat!"] {
            let args = [
                "grant", effect, "--room", &room, "--as", "0-chief", "--to", target, "--class",
                class, "--source", "chat",
            ];
            assert_eq!(err_code(&root, &args, &[]), "unknown_seat", "{args:?}");
        }
    }

    // A valid target does not repair an unknown explicit caller; use a joined seat as `--as`.
    let invalid_caller = [
        "grant",
        "add",
        "--room",
        &room,
        "--as",
        "ghost-seat",
        "--to",
        "chief",
        "--class",
        "operator",
        "--source",
        "chat",
    ];
    let refused = run_bin(&root, &invalid_caller, &[]);
    assert_eq!(refused.status.code(), Some(1));
    let diagnostic: Value = serde_json::from_slice(&refused.stderr).unwrap();
    assert_eq!(diagnostic["code"], "unknown_seat");
    assert_eq!(
        diagnostic["error"],
        "seat `ghost-seat` is not in the applied roster or joined to this room"
    );

    let recovered = [
        "grant", "add", "--room", &room, "--as", "0-chief", "--to", "chief", "--class", "operator",
        "--source", "chat",
    ];
    assert!(ok_json(&root, &recovered, &[])["id"].is_number());
}

/// `grant add` as the chief with a source, for the authority-view tests.
fn chief_grant(root: &TempRoot, room: &str, effect: &str, to: &str, class: &str, workspace: &str) {
    ok_json(
        root,
        &[
            "grant",
            effect,
            "--room",
            room,
            "--as",
            "0-chief",
            "--to",
            to,
            "--class",
            class,
            "--workspace",
            workspace,
            "--source",
            "operator chat",
        ],
        &[],
    );
}

fn authority(root: &TempRoot, room: &str, flags: &[&str]) -> Value {
    let mut args = vec!["grant", "list", "--room", room, "--json"];
    args.extend_from_slice(flags);
    ok_json(root, &args, &[])
}

fn group<'a>(doc: &'a Value, key: &str) -> &'a Value {
    doc["groups"]
        .as_array()
        .unwrap()
        .iter()
        .find(|group| group["key"] == key)
        .unwrap_or_else(|| panic!("no group `{key}` in {doc}"))
}

fn holders(group: &Value) -> Vec<(&str, &str, &str)> {
    group["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| {
            (
                entry["seat"].as_str().unwrap(),
                entry["workspace"].as_str().unwrap(),
                entry["applies_in"].as_str().unwrap(),
            )
        })
        .collect()
}

#[test]
fn a_class_view_names_each_seat_that_settles_it_and_the_grants_own_scope() {
    let (root, room) = setup_room();
    chief_grant(&root, &room, "add", "captain", "operator", "all");
    chief_grant(&root, &room, "add", "chief", "operator", "all");

    let doc = authority(&root, &room, &["--class", "operator"]);
    assert_eq!(doc["by"], "class");
    assert_eq!(doc["filters"]["class"], "operator");
    assert_eq!(doc["groups"].as_array().unwrap().len(), 1, "{doc}");
    let operator = group(&doc, "operator");
    assert_eq!(operator["default_holder"], "admiral");
    // A grant entered for `all` reads `all` on every seat, whatever the seat's own workspace.
    assert_eq!(
        holders(operator),
        [
            ("0-chief", "all", "all"),
            ("orbit-capt", "all", "orbit"),
            ("site-capt", "all", "site"),
        ]
    );
    let first = &operator["entries"][0];
    assert_eq!(first["rank"], "chief");
    assert_eq!(first["effect"], "grant");
    assert_eq!(first["from"], "grant");
    assert_eq!(first["origin"], "room");
    assert_eq!(first["grant_id"], 2);
    assert_eq!(first["limit"], Value::Null);
}

#[test]
fn every_class_is_listed_by_default_and_a_class_nobody_holds_says_so() {
    let (root, room) = setup_room();
    let doc = authority(&root, &room, &["--by", "class"]);
    let keys: Vec<&str> = doc["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|group| group["key"].as_str().unwrap())
        .collect();
    assert_eq!(&keys[..3], ["repair", "ship", "land"], "{keys:?}");
    assert_eq!(keys.len(), 12, "{keys:?}");
    let land = group(&doc, "land");
    assert_eq!(
        holders(land),
        [
            ("orbit-capt", "orbit", "orbit"),
            ("site-capt", "site", "site")
        ]
    );
    assert_eq!(land["entries"][0]["origin"], "catalog");
    // The sergeant holds repair for orbit, so the captain does not.
    assert_eq!(
        holders(group(&doc, "repair")),
        [
            ("orbit-sgt", "orbit", "orbit"),
            ("site-capt", "site", "site")
        ]
    );
    let override_class = group(&doc, "override");
    assert_eq!(override_class["default_holder"], "nobody");
    assert_eq!(override_class["entries"], json!([]));

    let one = authority(&root, &room, &["--class", "override"]);
    assert_eq!(one["groups"].as_array().unwrap().len(), 1);
    assert_eq!(group(&one, "override")["entries"], json!([]));
}

#[test]
fn a_withdrawn_house_class_with_a_day_grant_has_no_default_holder_in_the_class_view() {
    let (root, room) = setup_room();
    load_house_file(
        &root,
        &room,
        &json!({
            "version": 1,
            "classes": [{
                "name": "wording",
                "covers": "A wording fix to shared documents",
                "holder": "nobody"
            }]
        }),
    );
    chief_grant(&root, &room, "add", "orbit-capt", "wording", "all");

    // Omitting the house class withdraws its definition but leaves its day grant active.
    load_house_file(&root, &room, &json!({"version": 1}));

    let doc = authority(&root, &room, &["--by", "class"]);
    let wording = group(&doc, "wording");
    assert_eq!(wording.get("default_holder"), Some(&Value::Null), "{doc}");
    assert_eq!(wording["entries"].as_array().unwrap().len(), 1, "{doc}");
    assert_eq!(wording["entries"][0]["effect"], "grant", "{doc}");
    assert_eq!(wording["entries"][0]["origin"], "room", "{doc}");
}

#[test]
fn a_withhold_and_a_limit_show_in_the_class_view() {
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
            "site-capt",
            "--class",
            "override",
            "--workspace",
            "site",
            "--limit",
            "own rows only",
            "--source",
            "operator chat",
        ],
        &[],
    );
    chief_grant(&root, &room, "withhold", "captain", "land", "site");

    let doc = authority(&root, &room, &["--class", "override"]);
    let entry = &group(&doc, "override")["entries"][0];
    assert_eq!(entry["seat"], "site-capt");
    assert_eq!(entry["limit"], "own rows only");
    assert_eq!(entry["workspace"], "site");

    let doc = authority(&root, &room, &["--class", "land", "--workspace", "site"]);
    let entries = group(&doc, "land")["entries"].as_array().unwrap().clone();
    assert_eq!(entries.len(), 1, "{doc}");
    assert_eq!(entries[0]["seat"], "site-capt");
    assert_eq!(entries[0]["effect"], "withhold");
    assert_eq!(entries[0]["from"], "withhold");
}

#[test]
fn a_workspace_filter_shows_the_winner_grant_check_selects() {
    let (root, room) = setup_room();
    chief_grant(&root, &room, "add", "0-chief", "operator", "all");
    chief_grant(&root, &room, "withhold", "0-chief", "operator", "site");

    let checked = err_code(
        &root,
        &[
            "grant",
            "check",
            "--room",
            &room,
            "--seat",
            "0-chief",
            "--class",
            "operator",
            "--workspace",
            "site",
        ],
        &[],
    );
    assert_eq!(checked, "not_authorized");

    // The specific withhold is the only row, so the overridden `all` grant is not listed.
    let doc = authority(
        &root,
        &room,
        &[
            "--class",
            "operator",
            "--workspace",
            "site",
            "--seat",
            "0-chief",
        ],
    );
    let entries = group(&doc, "operator")["entries"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(entries.len(), 1, "{doc}");
    assert_eq!(entries[0]["effect"], "withhold");
    assert_eq!(entries[0]["workspace"], "site");
    assert_eq!(entries[0]["applies_in"], "site");

    // Filtering by origin cannot surface the overridden grant as effective.
    let doc = authority(
        &root,
        &room,
        &[
            "--class",
            "operator",
            "--workspace",
            "site",
            "--seat",
            "0-chief",
            "--origin",
            "room",
        ],
    );
    let entries = group(&doc, "operator")["entries"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(entries.len(), 1, "{doc}");
    assert_eq!(entries[0]["effect"], "withhold");

    // The unfiltered view keeps the all-workspaces summary row beside the specific one.
    let doc = authority(&root, &room, &["--class", "operator", "--seat", "0-chief"]);
    let scopes: Vec<(&str, &str)> = group(&doc, "operator")["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| {
            (
                entry["effect"].as_str().unwrap(),
                entry["applies_in"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(scopes, [("grant", "all"), ("withhold", "site")], "{doc}");
}

fn check_args<'a>(room: &'a str, seat: &'a str, workspace: &'a str) -> Vec<&'a str> {
    vec![
        "grant",
        "check",
        "--room",
        room,
        "--seat",
        seat,
        "--class",
        "operator",
        "--workspace",
        workspace,
    ]
}

/// The entries of the `operator` group of a view, as `(seat, workspace, applies_in, effect)`.
fn operator_lines(doc: &Value) -> Vec<(String, String, String, String)> {
    group(doc, "operator")["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| {
            let text = |key: &str| entry[key].as_str().unwrap().to_owned();
            (
                text("seat"),
                text("workspace"),
                text("applies_in"),
                text("effect"),
            )
        })
        .collect()
}

#[test]
fn a_workspace_filter_lists_a_staffed_seats_wildcard_grant_in_another_workspace() {
    let (root, room) = setup_room();
    chief_grant(&root, &room, "add", "orbit-capt", "operator", "all");

    // `grant check` accepts the seat in `site`, whatever workspace it is staffed in.
    let checked = ok_json(&root, &check_args(&room, "orbit-capt", "site"), &[]);
    assert_eq!(checked["grant_id"], 1, "{checked}");

    let doc = authority(
        &root,
        &room,
        &["--class", "operator", "--workspace", "site"],
    );
    assert_eq!(
        operator_lines(&doc),
        [(
            "orbit-capt".into(),
            "all".into(),
            "site".into(),
            "grant".into()
        )],
        "{doc}"
    );
    let entry = &group(&doc, "operator")["entries"][0];
    assert_eq!(entry["grant_id"], checked["grant_id"], "{doc}");
    assert_eq!(entry["seat_workspace"], "orbit");

    // A workspace nobody is staffed in is covered the same way.
    let doc = authority(
        &root,
        &room,
        &["--class", "operator", "--workspace", "elsewhere"],
    );
    assert_eq!(
        operator_lines(&doc),
        [(
            "orbit-capt".into(),
            "all".into(),
            "elsewhere".into(),
            "grant".into()
        )],
        "{doc}"
    );

    // The seat's own workspace and the unfiltered view still read as before.
    let doc = authority(
        &root,
        &room,
        &["--class", "operator", "--workspace", "orbit"],
    );
    assert_eq!(
        operator_lines(&doc),
        [(
            "orbit-capt".into(),
            "all".into(),
            "orbit".into(),
            "grant".into()
        )],
        "{doc}"
    );
    let doc = authority(&root, &room, &["--class", "operator"]);
    assert_eq!(
        operator_lines(&doc),
        [(
            "orbit-capt".into(),
            "all".into(),
            "orbit".into(),
            "grant".into()
        )],
        "{doc}"
    );
}

#[test]
fn a_rank_wildcard_grant_stays_in_the_seats_staffed_workspace() {
    let (root, room) = setup_room();
    chief_grant(&root, &room, "add", "captain", "operator", "all");
    chief_grant(&root, &room, "add", "orbit-capt", "design", "all");

    // The rank grant never reaches another workspace for a staffed captain.
    let refused = err_code(&root, &check_args(&room, "orbit-capt", "site"), &[]);
    assert_eq!(refused, "not_authorized");
    ok_json(&root, &check_args(&room, "site-capt", "site"), &[]);

    let doc = authority(
        &root,
        &room,
        &["--class", "operator", "--workspace", "site"],
    );
    assert_eq!(
        operator_lines(&doc),
        [(
            "site-capt".into(),
            "all".into(),
            "site".into(),
            "grant".into()
        )],
        "{doc}"
    );

    // The seat-targeted grant for another class does reach `site`, beside it.
    let doc = authority(&root, &room, &["--workspace", "site", "--by", "seat"]);
    let design: Vec<_> = group(&doc, "orbit-capt")["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["class"] == "design")
        .map(|entry| entry["applies_in"].as_str().unwrap())
        .collect();
    assert_eq!(design, ["site"], "{doc}");
    assert!(
        group(&doc, "orbit-capt")["entries"]
            .as_array()
            .unwrap()
            .iter()
            .all(|entry| entry["class"] != "operator"),
        "{doc}"
    );
}

#[test]
fn a_workspace_specific_row_overrides_the_wildcard_seat_grant_in_the_filtered_workspace() {
    let (root, room) = setup_room();
    chief_grant(&root, &room, "add", "orbit-capt", "operator", "all");
    chief_grant(&root, &room, "withhold", "orbit-capt", "operator", "site");

    let refused = err_code(&root, &check_args(&room, "orbit-capt", "site"), &[]);
    assert_eq!(refused, "not_authorized");
    ok_json(&root, &check_args(&room, "orbit-capt", "elsewhere"), &[]);

    // The specific withhold wins in `site`; the `all` grant is not listed beside it.
    let doc = authority(
        &root,
        &room,
        &["--class", "operator", "--workspace", "site"],
    );
    assert_eq!(
        operator_lines(&doc),
        [(
            "orbit-capt".into(),
            "site".into(),
            "site".into(),
            "withhold".into()
        )],
        "{doc}"
    );
    // Another workspace still falls to the wildcard grant.
    let doc = authority(
        &root,
        &room,
        &["--class", "operator", "--workspace", "elsewhere"],
    );
    assert_eq!(
        operator_lines(&doc),
        [(
            "orbit-capt".into(),
            "all".into(),
            "elsewhere".into(),
            "grant".into()
        )],
        "{doc}"
    );
}

#[test]
fn a_workspace_filter_keeps_a_seat_wide_grant_that_beats_a_workspace_rank_withhold() {
    let (root, room) = setup_room();
    chief_grant(&root, &room, "withhold", "captain", "direction", "site");
    chief_grant(&root, &room, "add", "site-capt", "direction", "all");

    // `grant check` lets the seat-targeted `all` grant beat the rank's `site` withhold.
    let checked = ok_json(
        &root,
        &[
            "grant",
            "check",
            "--room",
            &room,
            "--seat",
            "site-capt",
            "--class",
            "direction",
            "--workspace",
            "site",
        ],
        &[],
    );
    assert_eq!(checked["allowed"], true, "{checked}");

    // The list shows that one winner, with the scope it was entered for, not the rank withhold.
    for flags in [
        &["--seat", "site-capt"][..],
        &["--seat", "site-capt", "--origin", "room"][..],
    ] {
        let mut args = vec!["--class", "direction", "--workspace", "site"];
        args.extend_from_slice(flags);
        let doc = authority(&root, &room, &args);
        let entries = group(&doc, "direction")["entries"]
            .as_array()
            .unwrap()
            .clone();
        assert_eq!(entries.len(), 1, "{doc}");
        assert_eq!(entries[0]["effect"], "grant", "{doc}");
        assert_eq!(entries[0]["workspace"], "all", "{doc}");
        assert_eq!(entries[0]["applies_in"], "site", "{doc}");
        assert_eq!(entries[0]["grant_id"], checked["grant_id"], "{doc}");
    }

    // The origin filter applies to the resolved winner, so a layer that holds only the
    // overridden withhold shows nothing.
    let doc = authority(
        &root,
        &room,
        &[
            "--class",
            "direction",
            "--workspace",
            "site",
            "--seat",
            "site-capt",
            "--origin",
            "catalog",
        ],
    );
    let entries: Vec<&Value> = doc["groups"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|group| group["entries"].as_array().unwrap())
        .collect();
    assert!(entries.is_empty(), "{doc}");
}

#[test]
fn the_view_groups_by_workspace_seat_rank_and_origin() {
    let (root, room) = setup_room();
    chief_grant(&root, &room, "add", "captain", "operator", "all");
    chief_grant(&root, &room, "add", "site-capt", "design", "site");

    // By workspace: the grant's own scope, with `all` first.
    let doc = authority(&root, &room, &["--by", "workspace", "--workspace", "site"]);
    let keys: Vec<&str> = doc["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|group| group["key"].as_str().unwrap())
        .collect();
    assert_eq!(keys, ["all", "site"], "{doc}");
    // The chief's catalog default (`staffing`) is also scope `all`; the operator grant is the
    // one that reaches the site captain.
    assert_eq!(
        holders(group(&doc, "all")),
        [("0-chief", "all", "all"), ("site-capt", "all", "site")]
    );
    assert!(
        group(&doc, "site")["entries"]
            .as_array()
            .unwrap()
            .iter()
            .all(|entry| entry["seat"] == "site-capt")
    );
    assert!(!keys.contains(&"orbit"));

    // By rank.
    let doc = authority(&root, &room, &["--by", "rank", "--class", "operator"]);
    let keys: Vec<&str> = doc["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|group| group["key"].as_str().unwrap())
        .collect();
    assert_eq!(keys, ["captain"]);
    let doc = authority(&root, &room, &["--rank", "sergeant"]);
    assert!(
        group(&doc, "repair")["entries"]
            .as_array()
            .unwrap()
            .iter()
            .all(|entry| entry["rank"] == "sergeant")
    );

    // By origin: the room's day grants apart from the catalog.
    let doc = authority(&root, &room, &["--by", "origin", "--origin", "room"]);
    assert_eq!(doc["groups"].as_array().unwrap().len(), 1);
    assert_eq!(doc["filters"]["origin"], "room");
    assert_eq!(group(&doc, "room")["entries"].as_array().unwrap().len(), 3);

    // By seat, for one seat, in class order, including a withheld class before a granted one.
    chief_grant(&root, &room, "withhold", "site-capt", "repair", "all");
    let doc = authority(&root, &room, &["--by", "seat", "--seat", "site-capt"]);
    assert_eq!(doc["groups"].as_array().unwrap().len(), 1);
    let entries = group(&doc, "site-capt")["entries"].as_array().unwrap();
    let classes: Vec<&str> = entries
        .iter()
        .map(|entry| entry["class"].as_str().unwrap())
        .collect();
    assert_eq!(classes, ["repair", "ship", "land", "design", "operator"]);
    assert_eq!(
        entries
            .iter()
            .find(|entry| entry["class"] == "repair")
            .unwrap()["effect"],
        "withhold",
        "{doc}"
    );
    assert_eq!(
        entries
            .iter()
            .find(|entry| entry["class"] == "land")
            .unwrap()["effect"],
        "grant",
        "{doc}"
    );
}

#[test]
fn grouped_authority_tables_render_catalog_origin_as_catalog() {
    let (root, room) = setup_room();
    let human_env = [("FORMATION_FORMAT", "human")];

    for flags in [
        &["--by", "class"][..],
        &["--by", "origin"][..],
        &["--origin", "catalog"][..],
        &["--class", "land"][..],
    ] {
        let human = list_with(&root, &room, flags, &human_env);
        assert!(human.status.success(), "{flags:?}: {human:?}");
        let table = String::from_utf8(human.stdout).unwrap();
        let mut json_flags = flags.to_vec();
        json_flags.push("--json");
        let json = list_with(&root, &room, &json_flags, &[]);
        assert!(json.status.success(), "{flags:?}: {json:?}");
        let document: Value = serde_json::from_slice(&json.stdout).unwrap();
        let expected_catalog_rows = document["groups"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|group| group["entries"].as_array().unwrap())
            .filter(|entry| entry["origin"] == "catalog")
            .count();
        assert!(expected_catalog_rows > 0, "{flags:?}: {document}");

        let mut lines = table.lines();
        let header = lines.next().unwrap();
        let origin_column = header.find("ORIGIN").unwrap();
        let actual_catalog_rows = lines
            .filter(|line| {
                line.get(origin_column..)
                    .and_then(|rest| rest.split_whitespace().next())
                    == Some("catalog")
            })
            .count();
        assert_eq!(
            actual_catalog_rows, expected_catalog_rows,
            "{flags:?}: table={table:?}, json={document}"
        );
    }
}

#[test]
fn the_authority_view_prints_one_table_row_per_line() {
    let (root, room) = setup_room();
    chief_grant(&root, &room, "add", "captain", "operator", "all");
    let out = run_bin(
        &root,
        &["grant", "list", "--room", &room, "--class", "operator"],
        &[("NO_COLOR", "1")],
    );
    assert!(out.status.success(), "{out:?}");
    let text = String::from_utf8(out.stdout).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 3, "{text}");
    assert!(lines[0].starts_with("CLASS"), "{text}");
    assert!(
        lines[1].contains("orbit-capt") && lines[1].contains("all"),
        "{text}"
    );
    assert!(lines[1].contains("grant 1"), "{text}");
    assert!(lines[2].contains("site-capt"), "{text}");

    let none = run_bin(
        &root,
        &[
            "grant",
            "list",
            "--room",
            &room,
            "--by",
            "workspace",
            "--class",
            "design",
        ],
        &[],
    );
    assert!(none.status.success());
    assert!(none.stdout.is_empty());
    assert!(String::from_utf8_lossy(&none.stderr).contains("No authority entries match"));
}

#[test]
fn the_grouped_view_prints_its_table_when_piped() {
    let (root, room) = setup_room();
    chief_grant(&root, &room, "add", "captain", "operator", "all");
    // Automatic piped output is the table; only `--json` or `FORMATION_FORMAT=json` asks for JSON.
    let piped = list_with(&root, &room, &["--by", "class"], &[]);
    assert!(piped.status.success(), "{piped:?}");
    let text = String::from_utf8_lossy(&piped.stdout);
    assert!(text.starts_with("CLASS"), "{text}");
    assert!(
        serde_json::from_slice::<Value>(&piped.stdout).is_err(),
        "{text}"
    );
    let human = list_with(
        &root,
        &room,
        &["--by", "class"],
        &[("FORMATION_FORMAT", "human")],
    );
    assert_eq!(human.stdout, piped.stdout);
    let json = list_with(&root, &room, &["--by", "class", "--json"], &[]);
    serde_json::from_slice::<Value>(&json.stdout).unwrap();
}

/// `grant list` for `room` with `flags` and the environment `env`, through a pipe.
fn list_with(root: &TempRoot, room: &str, flags: &[&str], env: &[(&str, &str)]) -> Output {
    let mut args = vec!["grant", "list", "--room", room];
    args.extend_from_slice(flags);
    run_bin(root, &args, env)
}

#[test]
fn the_format_variable_selects_the_grouped_json_document_as_the_json_flag_does() {
    let (root, room) = setup_room();
    chief_grant(&root, &room, "add", "captain", "operator", "all");
    let json_env = [("FORMATION_FORMAT", "json")];
    // Grouped views, a filtered view, and a grouped view with no lines: each prints the same
    // document whether `--json` or the variable asks for it.
    for (flags, expect_empty) in [
        (&["--by", "class"][..], false),
        (&["--class", "operator"][..], false),
        (&["--by", "workspace", "--workspace", "site"][..], false),
        (&["--by", "workspace", "--class", "design"][..], true),
    ] {
        let mut with_flag = flags.to_vec();
        with_flag.push("--json");
        let by_flag = list_with(&root, &room, &with_flag, &[]);
        let by_env = list_with(&root, &room, flags, &json_env);
        assert!(by_flag.status.success(), "{flags:?}: {by_flag:?}");
        assert!(by_env.status.success(), "{flags:?}: {by_env:?}");
        assert_eq!(by_env.stdout, by_flag.stdout, "{flags:?}");
        assert_eq!(by_env.stderr, by_flag.stderr, "{flags:?}");
        let doc: Value = serde_json::from_slice(&by_env.stdout).unwrap();
        if expect_empty {
            assert_eq!(doc["groups"], json!([]), "{doc}");
            assert!(String::from_utf8_lossy(&by_env.stderr).contains("No authority entries match"));
        }
    }
}

#[test]
fn an_explicit_json_flag_overrides_the_human_format_variable_in_the_grouped_view() {
    let (root, room) = setup_room();
    chief_grant(&root, &room, "add", "captain", "operator", "all");
    let human_env = [("FORMATION_FORMAT", "human")];
    let flag = list_with(&root, &room, &["--by", "class", "--json"], &human_env);
    let plain = list_with(&root, &room, &["--by", "class", "--json"], &[]);
    assert!(flag.status.success(), "{flag:?}");
    assert_eq!(flag.stdout, plain.stdout);
    serde_json::from_slice::<Value>(&flag.stdout).unwrap();
    // The same variable without the flag keeps the table.
    let table = list_with(&root, &room, &["--by", "class"], &human_env);
    let text = String::from_utf8(table.stdout).unwrap();
    assert!(text.starts_with("CLASS"), "{text}");
}

#[test]
fn the_room_and_seat_lists_follow_the_resolved_output_mode() {
    let (root, room) = setup_room();
    chief_grant(&root, &room, "add", "captain", "operator", "all");
    let json_env = [("FORMATION_FORMAT", "json")];
    let human_env = [("FORMATION_FORMAT", "human")];
    let cases: [(&[&str], &str); 2] = [(&[], "ID"), (&["--seat", "site-capt"], "CLASS")];
    for (flags, header) in cases {
        // The variable selects JSON; the flag keeps precedence over `human`.
        let json = list_with(&root, &room, flags, &json_env);
        assert!(json.status.success(), "{flags:?}: {json:?}");
        serde_json::from_slice::<Value>(&json.stdout).unwrap();

        let mut with_flag = flags.to_vec();
        with_flag.push("--json");
        let flagged = list_with(&root, &room, &with_flag, &human_env);
        assert!(flagged.status.success(), "{flags:?}: {flagged:?}");
        serde_json::from_slice::<Value>(&flagged.stdout).unwrap();

        // Human and the automatic piped default keep the table.
        for env in [&human_env[..], &[][..]] {
            let table = list_with(&root, &room, flags, env);
            assert!(table.status.success(), "{flags:?}: {table:?}");
            let text = String::from_utf8(table.stdout).unwrap();
            assert!(text.starts_with(header), "{flags:?}: {text}");
        }
    }
}

#[test]
fn the_authority_view_refuses_bad_names_and_accepts_a_well_formed_absent_workspace() {
    let (root, room) = setup_room();
    let base = ["grant", "list", "--room", &room, "--json"];
    for (flags, code) in [
        (["--class", "nonsense"], "unknown_class"),
        (["--rank", "admiral"], "unknown_rank"),
        (["--seat", "ghost"], "unknown_seat"),
    ] {
        // `--seat` alone is the seat list; pair it with a filter so the view validates it too.
        let mut args = base.to_vec();
        args.extend(["--by", "class"]);
        args.extend(flags);
        assert_eq!(err_code(&root, &args, &[]), code, "{flags:?}");
    }
    // A malformed workspace is refused by its spelling: a space, a dot, empty, or 97 bytes.
    let too_long = "a".repeat(97);
    for workspace in ["bad name", "a.b", "", too_long.as_str()] {
        let mut args = base.to_vec();
        args.extend(["--by", "class", "--workspace", workspace]);
        assert_eq!(
            err_code(&root, &args, &[]),
            "invalid_workspace",
            "{workspace:?}"
        );
    }
    // A well-formed workspace is accepted even when no roster seat is staffed in it, and so is
    // `all` and a name at the 96-byte limit. For `nowhere` only the chief's room-wide row survives.
    let longest = "a".repeat(96);
    for workspace in ["all", "site", "nowhere", longest.as_str()] {
        let doc = authority(&root, &room, &["--by", "class", "--workspace", workspace]);
        assert_eq!(doc["filters"]["workspace"], workspace, "{doc}");
    }
    let nowhere = authority(&root, &room, &["--by", "class", "--workspace", "nowhere"]);
    assert_eq!(nowhere["groups"].as_array().unwrap().len(), 1, "{nowhere}");
    assert_eq!(
        holders(group(&nowhere, "staffing")),
        [("0-chief", "all", "all")]
    );
    let out = run_bin(
        &root,
        &[&base[..], &["--origin", "elsewhere"]].concat(),
        &[],
    );
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn a_workspace_filter_keeps_a_room_wide_seat_grant_as_all_for_a_chief() {
    let (root, room) = setup_room();
    chief_grant(&root, &room, "add", "0-chief", "operator", "all");

    // `grant check` accepts the chief in any workspace.
    let checked = ok_json(&root, &check_args(&room, "0-chief", "site"), &[]);
    assert_eq!(checked["grant_id"], 1, "{checked}");

    // The chief serves the room, so the row is retained as `all` rather than rewritten to the
    // filtered workspace, with or without a staffed seat in it.
    for workspace in ["site", "elsewhere"] {
        let doc = authority(
            &root,
            &room,
            &["--class", "operator", "--workspace", workspace],
        );
        assert_eq!(
            operator_lines(&doc),
            [("0-chief".into(), "all".into(), "all".into(), "grant".into())],
            "{doc}"
        );
        let entry = &group(&doc, "operator")["entries"][0];
        assert_eq!(entry["grant_id"], checked["grant_id"], "{doc}");
    }

    // A staffed captain's row for the same grant is evaluated in the filtered workspace.
    chief_grant(&root, &room, "add", "site-capt", "operator", "all");
    let doc = authority(
        &root,
        &room,
        &["--class", "operator", "--workspace", "site"],
    );
    assert_eq!(
        operator_lines(&doc),
        [
            ("0-chief".into(), "all".into(), "all".into(), "grant".into()),
            (
                "site-capt".into(),
                "all".into(),
                "site".into(),
                "grant".into()
            ),
        ],
        "{doc}"
    );
}

#[test]
fn a_chief_wildcard_grant_beating_a_workspace_rank_withhold_lists_the_evaluated_workspace() {
    let (root, room) = setup_room();
    chief_grant(&root, &room, "add", "0-chief", "operator", "all");
    chief_grant(&root, &room, "withhold", "chief", "operator", "site");

    // The seat-targeted grant beats the rank's `site` withhold, so `grant check` selects it in
    // both a staffed workspace and one with no staffed seat.
    for workspace in ["site", "elsewhere"] {
        let checked = ok_json(&root, &check_args(&room, "0-chief", workspace), &[]);
        assert_eq!(checked["allowed"], true, "{workspace}: {checked}");
        assert_eq!(checked["grant_id"], 1, "{workspace}: {checked}");
    }

    // The rank withhold is a lower-precedence contender for `site`, so the list selects the row
    // evaluated for `site`: the same grant, still entered for `all`, with `applies_in` `site`.
    let doc = authority(
        &root,
        &room,
        &[
            "--class",
            "operator",
            "--workspace",
            "site",
            "--seat",
            "0-chief",
        ],
    );
    assert_eq!(
        operator_lines(&doc),
        [(
            "0-chief".into(),
            "all".into(),
            "site".into(),
            "grant".into()
        )],
        "{doc}"
    );
    assert_eq!(
        group(&doc, "operator")["entries"][0]["grant_id"],
        1,
        "{doc}"
    );

    // With no contender entered for a workspace, the room-wide row stays `all`, staffed or not.
    for workspace in ["elsewhere", "nowhere"] {
        let doc = authority(
            &root,
            &room,
            &[
                "--class",
                "operator",
                "--workspace",
                workspace,
                "--seat",
                "0-chief",
            ],
        );
        assert_eq!(
            operator_lines(&doc),
            [("0-chief".into(), "all".into(), "all".into(), "grant".into())],
            "{workspace}: {doc}"
        );
        assert_eq!(
            group(&doc, "operator")["entries"][0]["grant_id"],
            1,
            "{doc}"
        );
    }

    // A write for a workspace no seat is staffed in is refused, so no contender
    // can be entered there and the room-wide row stays `all`.
    assert_eq!(
        err_code(
            &root,
            &[
                "grant",
                "withhold",
                "--room",
                &room,
                "--as",
                "0-chief",
                "--to",
                "chief",
                "--class",
                "operator",
                "--workspace",
                "elsewhere",
                "--source",
                "operator chat",
            ],
            &[],
        ),
        "unknown_workspace"
    );
    let doc = authority(
        &root,
        &room,
        &[
            "--class",
            "operator",
            "--workspace",
            "elsewhere",
            "--seat",
            "0-chief",
        ],
    );
    assert_eq!(
        operator_lines(&doc),
        [("0-chief".into(), "all".into(), "all".into(), "grant".into())],
        "{doc}"
    );
    assert_eq!(
        group(&doc, "operator")["entries"][0]["grant_id"],
        1,
        "{doc}"
    );
}

fn setup_literal_all_captain_room() -> (TempRoot, String) {
    let root = TempRoot::new("FORMATION").unwrap();
    let room = root.path().join("room").to_str().unwrap().to_owned();
    for seat in ["0-chief", "all-capt", "site-capt"] {
        ok_json(&root, &["mail", "join", seat, "--room", &room], &[]);
    }
    apply_roster(
        &root,
        &room,
        &json!({
            "version": 2,
            "seats": [
                {"name": "0-chief", "role": "chief", "host": "claude-desktop"},
                {
                    "name": "all-capt",
                    "role": "captain",
                    "workspace": "all",
                    "host": "codex-desktop",
                    "reports_to": "0-chief"
                },
                {
                    "name": "site-capt",
                    "role": "captain",
                    "workspace": "site",
                    "host": "codex-desktop",
                    "reports_to": "0-chief"
                }
            ],
            "routes": []
        }),
    );
    (root, room)
}

#[test]
fn a_captain_assigned_literal_all_does_not_appear_as_room_wide_authority() {
    let (root, room) = setup_literal_all_captain_room();
    chief_grant(&root, &room, "add", "captain", "operator", "all");

    // Defaults and rank grants for `all-capt` hold only in its literal workspace `all`.
    for class in ["repair", "ship", "land", "operator"] {
        assert_eq!(
            err_code(
                &root,
                &[
                    "grant",
                    "check",
                    "--room",
                    &room,
                    "--seat",
                    "all-capt",
                    "--class",
                    class,
                    "--workspace",
                    "site",
                ],
                &[]
            ),
            "not_authorized",
            "{class}"
        );
        ok_json(
            &root,
            &[
                "grant",
                "check",
                "--room",
                &room,
                "--seat",
                "all-capt",
                "--class",
                class,
                "--workspace",
                "all",
            ],
            &[],
        );
        ok_json(
            &root,
            &[
                "grant",
                "check",
                "--room",
                &room,
                "--seat",
                "site-capt",
                "--class",
                class,
                "--workspace",
                "site",
            ],
            &[],
        );
    }

    // Filtered by another workspace (`site`), only `site-capt` appears for defaults and the rank
    // grant, while `0-chief` keeps genuine room-wide `staffing` authority.
    let site_view = authority(&root, &room, &["--by", "class", "--workspace", "site"]);
    for class in ["repair", "ship", "land", "operator"] {
        assert_eq!(
            holders(group(&site_view, class)),
            [(
                "site-capt",
                if class == "operator" { "all" } else { "site" },
                "site"
            )],
            "{class}: {site_view}"
        );
    }
    assert_eq!(
        holders(group(&site_view, "staffing")),
        [("0-chief", "all", "all")],
        "{site_view}"
    );
    let all_capt_site = authority(
        &root,
        &room,
        &["--seat", "all-capt", "--workspace", "site", "--by", "class"],
    );
    assert_eq!(all_capt_site["groups"], json!([]), "{all_capt_site}");

    // Filtering by `all` itself or viewing unfiltered still shows `all-capt` in literal `all`.
    let all_view = authority(&root, &room, &["--by", "class", "--workspace", "all"]);
    for class in ["repair", "ship", "land", "operator"] {
        assert_eq!(
            holders(group(&all_view, class)),
            [("all-capt", "all", "all")],
            "{class}: {all_view}"
        );
    }
    assert_eq!(
        holders(group(&all_view, "staffing")),
        [("0-chief", "all", "all")],
        "{all_view}"
    );

    let unfiltered = authority(&root, &room, &["--class", "land"]);
    assert_eq!(
        holders(group(&unfiltered, "land")),
        [("all-capt", "all", "all"), ("site-capt", "site", "site")],
        "{unfiltered}"
    );
}

#[test]
fn a_literal_all_captain_keeps_seat_wildcard_grants_beside_room_wide_chief_rows() {
    let (root, room) = setup_literal_all_captain_room();
    chief_grant(&root, &room, "add", "0-chief", "direction", "all");
    chief_grant(&root, &room, "add", "all-capt", "design", "all");
    chief_grant(&root, &room, "add", "all-capt", "land", "all");

    let check_dir = ok_json(
        &root,
        &[
            "grant",
            "check",
            "--room",
            &room,
            "--seat",
            "0-chief",
            "--class",
            "direction",
            "--workspace",
            "site",
        ],
        &[],
    );
    let check_design = ok_json(
        &root,
        &[
            "grant",
            "check",
            "--room",
            &room,
            "--seat",
            "all-capt",
            "--class",
            "design",
            "--workspace",
            "site",
        ],
        &[],
    );
    let check_land = ok_json(
        &root,
        &[
            "grant",
            "check",
            "--room",
            &room,
            "--seat",
            "all-capt",
            "--class",
            "land",
            "--workspace",
            "site",
        ],
        &[],
    );
    assert_eq!(check_dir["grant_id"], 1);
    assert_eq!(check_design["grant_id"], 2);
    assert_eq!(check_land["grant_id"], 3);

    let site_view = authority(&root, &room, &["--by", "class", "--workspace", "site"]);
    assert_eq!(
        holders(group(&site_view, "direction")),
        [("0-chief", "all", "all")],
        "{site_view}"
    );
    assert_eq!(
        group(&site_view, "direction")["entries"][0]["grant_id"],
        check_dir["grant_id"]
    );
    assert_eq!(
        holders(group(&site_view, "design")),
        [("all-capt", "all", "site")],
        "{site_view}"
    );
    assert_eq!(
        group(&site_view, "design")["entries"][0]["grant_id"],
        check_design["grant_id"]
    );
    assert_eq!(
        holders(group(&site_view, "land")),
        [("all-capt", "all", "site"), ("site-capt", "site", "site")],
        "{site_view}"
    );
    assert_eq!(
        group(&site_view, "land")["entries"][0]["grant_id"],
        check_land["grant_id"]
    );
    // Classes with only catalog defaults stay absent for `all-capt` in `site`.
    assert_eq!(
        holders(group(&site_view, "ship")),
        [("site-capt", "site", "site")],
        "{site_view}"
    );

    // A workspace-specific seat withhold overrides the seat wildcard grant in `site` only.
    chief_grant(&root, &room, "withhold", "all-capt", "design", "site");
    assert_eq!(
        err_code(
            &root,
            &[
                "grant",
                "check",
                "--room",
                &room,
                "--seat",
                "all-capt",
                "--class",
                "design",
                "--workspace",
                "site",
            ],
            &[]
        ),
        "not_authorized"
    );
    let site_design = authority(&root, &room, &["--class", "design", "--workspace", "site"]);
    assert_eq!(
        holders(group(&site_design, "design")),
        [("all-capt", "site", "site")],
        "{site_design}"
    );
    assert_eq!(
        group(&site_design, "design")["entries"][0]["effect"],
        "withhold"
    );
    let elsewhere_design = authority(
        &root,
        &room,
        &["--class", "design", "--workspace", "elsewhere"],
    );
    assert_eq!(
        holders(group(&elsewhere_design, "design")),
        [("all-capt", "all", "elsewhere")],
        "{elsewhere_design}"
    );
    assert_eq!(
        group(&elsewhere_design, "design")["entries"][0]["effect"],
        "grant"
    );
}

#[test]
fn a_staffed_seats_seat_wildcard_rows_appear_under_workspace_all_as_grant_check_decides() {
    let (root, room) = setup_literal_all_captain_room();
    chief_grant(&root, &room, "add", "site-capt", "design", "all");
    chief_grant(&root, &room, "withhold", "site-capt", "land", "all");
    // A grant for another workspace and a rank grant stay out of the `all` view.
    chief_grant(&root, &room, "add", "site-capt", "operator", "site");
    chief_grant(&root, &room, "add", "captain", "staffing", "all");

    let all_view = authority(&root, &room, &["--by", "class", "--workspace", "all"]);
    assert_eq!(
        holders(group(&all_view, "design")),
        [("site-capt", "all", "all")],
        "{all_view}"
    );
    let design_id = group(&all_view, "design")["entries"][0]["grant_id"].clone();
    let design_check = ok_json(
        &root,
        &[
            "grant",
            "check",
            "--room",
            &room,
            "--seat",
            "site-capt",
            "--class",
            "design",
            "--workspace",
            "all",
        ],
        &[],
    );
    assert_eq!(design_check["grant_id"], design_id, "{design_check}");

    let land_err = err_code(
        &root,
        &[
            "grant",
            "check",
            "--room",
            &room,
            "--seat",
            "site-capt",
            "--class",
            "land",
            "--workspace",
            "all",
        ],
        &[],
    );
    assert_eq!(land_err, "not_authorized");
    let land = group(&all_view, "land");
    assert_eq!(
        land["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| (entry["seat"].as_str().unwrap(), entry["effect"].as_str()))
            .collect::<Vec<_>>(),
        [("all-capt", Some("grant")), ("site-capt", Some("withhold"))],
        "{all_view}"
    );

    // Defaults, rank grants and other-workspace seat grants of the staffed seat stay omitted,
    // and the literal-`all` captain's own rows remain.
    let site_capt_rows: Vec<_> = all_view["groups"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|group| group["entries"].as_array().unwrap())
        .filter(|entry| entry["seat"] == "site-capt")
        .map(|entry| entry["class"].as_str().unwrap())
        .collect();
    assert_eq!(site_capt_rows, ["land", "design"], "{all_view}");
    assert_eq!(
        holders(group(&all_view, "repair")),
        [("all-capt", "all", "all")],
        "{all_view}"
    );
}

/// Two chiefs: `0-chief-core` commands orbit and scribe, `0-chief-web` commands site. Nobody is
/// staffed in `hq`, where both chiefs sit.
fn divided_room() -> (TempRoot, String) {
    let root = TempRoot::new("FORMATION").unwrap();
    let room = root.path().join("room").to_str().unwrap().to_owned();
    // The core chief opens the room from its session, so it keeps the room.
    let core = [("CLAUDE_CODE_SESSION_ID", "sess-core")];
    ok_json(
        &root,
        &["mail", "join", "0-chief-core", "--room", &room],
        &core,
    );
    for seat in ["0-chief-web", "orbit-capt", "site-capt"] {
        ok_json(&root, &["mail", "join", seat, "--room", &room], &[]);
    }
    apply_roster_from(
        &root,
        &room,
        &json!({
            "version": 2,
            "seats": [
                {"name": "0-chief-core", "role": "chief", "workspace": "hq",
                 "host": "claude-desktop"},
                {"name": "0-chief-web", "role": "chief", "workspace": "hq",
                 "host": "claude-desktop"},
                {"name": "orbit-capt", "role": "captain", "workspace": "orbit",
                 "host": "codex-desktop", "reports_to": "0-chief-core"},
                {"name": "scribe-capt", "role": "captain", "workspace": "scribe",
                 "host": "codex-desktop", "reports_to": "0-chief-core"},
                {"name": "site-capt", "role": "captain", "workspace": "site",
                 "host": "codex-desktop", "reports_to": "0-chief-web"}
            ],
            "routes": []
        }),
        &core,
    );
    (root, room)
}

/// The workspaces among orbit, scribe, site, hq and `all` where `grant check` lets `seat` settle
/// `class`; every other one must refuse with `not_authorized`.
fn checked_in(root: &TempRoot, room: &str, seat: &str, class: &str) -> Vec<&'static str> {
    let mut allowed = Vec::new();
    for workspace in ["orbit", "scribe", "site", "hq", "all"] {
        let args = [
            "grant",
            "check",
            "--room",
            room,
            "--seat",
            seat,
            "--class",
            class,
            "--workspace",
            workspace,
        ];
        let out = run_bin(root, &args, &[]);
        if out.status.success() {
            allowed.push(workspace);
        } else {
            let doc: Value = serde_json::from_slice(&out.stderr).unwrap();
            assert_eq!(doc["code"], "not_authorized", "{seat} {workspace}: {doc}");
        }
    }
    allowed
}

fn add_operator(root: &TempRoot, room: &str, to: &str, workspace: &str) -> String {
    let added = ok_json(
        root,
        &[
            "grant",
            "add",
            "--as",
            "orbit-capt",
            "--room",
            room,
            "--to",
            to,
            "--class",
            "operator",
            "--workspace",
            workspace,
            "--source",
            "admiral chat",
        ],
        &[],
    );
    added["id"].to_string()
}

fn revoke(root: &TempRoot, room: &str, id: &str) {
    ok_json(
        root,
        &[
            "grant",
            "revoke",
            id,
            "--room",
            room,
            "--as",
            "0-chief-core",
        ],
        &[],
    );
}

#[test]
fn a_chief_in_a_divided_room_settles_only_where_it_is_staffed_beneath() {
    let (root, room) = divided_room();
    let (core, web) = ("0-chief-core", "0-chief-web");

    // The catalog default `staffing`.
    assert_eq!(
        checked_in(&root, &room, core, "staffing"),
        ["orbit", "scribe"]
    );
    assert_eq!(checked_in(&root, &room, web, "staffing"), ["site"]);

    // A rank grant for `all`.
    let id = add_operator(&root, &room, "chief", "all");
    assert_eq!(
        checked_in(&root, &room, core, "operator"),
        ["orbit", "scribe"]
    );
    assert_eq!(checked_in(&root, &room, web, "operator"), ["site"]);
    let listed = ok_json(
        &root,
        &["grant", "list", "--room", &room, "--seat", core, "--json"],
        &[],
    );
    let operator: Vec<&str> = listed["settles"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["class"] == "operator")
        .map(|entry| entry["workspace"].as_str().unwrap())
        .collect();
    assert_eq!(operator, ["orbit", "scribe"], "{listed}");
    let by_class = ok_json(
        &root,
        &[
            "grant", "list", "--room", &room, "--class", "operator", "--rank", "chief", "--json",
        ],
        &[],
    );
    let applies: Vec<(&str, &str, &str)> = by_class["groups"][0]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| {
            (
                entry["seat"].as_str().unwrap(),
                entry["workspace"].as_str().unwrap(),
                entry["applies_in"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        applies,
        [
            (core, "all", "orbit"),
            (core, "all", "scribe"),
            (web, "all", "site")
        ]
    );
    revoke(&root, &room, &id);

    // A rank grant for one workspace.
    let id = add_operator(&root, &room, "chief", "site");
    assert!(checked_in(&root, &room, core, "operator").is_empty());
    assert_eq!(checked_in(&root, &room, web, "operator"), ["site"]);
    revoke(&root, &room, &id);

    // A seat grant to one chief, and one to the seat `0-chief` nobody holds.
    let id = add_operator(&root, &room, core, "all");
    assert_eq!(
        checked_in(&root, &room, core, "operator"),
        ["orbit", "scribe"]
    );
    assert!(checked_in(&root, &room, web, "operator").is_empty());
    revoke(&root, &room, &id);
    let refused = err_code(
        &root,
        &[
            "grant",
            "add",
            "--as",
            "orbit-capt",
            "--room",
            &room,
            "--to",
            "0-chief",
            "--class",
            "operator",
            "--source",
            "admiral chat",
        ],
        &[],
    );
    assert_eq!(refused, "unknown_seat");

    // A captain keeps its own workspace.
    let id = add_operator(&root, &room, "captain", "all");
    assert_eq!(checked_in(&root, &room, "site-capt", "operator"), ["site"]);
    revoke(&root, &room, &id);
}

#[test]
fn a_closed_room_ends_its_day_grants_and_refuses_grant_writes() {
    // The chief opens the room from its session, so it keeps the room and may close it.
    let root = TempRoot::new("FORMATION").unwrap();
    let room = root.path().join("room").to_str().unwrap().to_owned();
    let chief = [("CLAUDE_CODE_SESSION_ID", "sess-chief")];
    ok_json(&root, &["mail", "join", "0-chief", "--room", &room], &chief);
    for seat in ["orbit-capt", "site-capt"] {
        ok_json(&root, &["mail", "join", seat, "--room", &room], &[]);
    }
    apply_roster_from(&root, &room, &standard_roster(), &chief);
    let site_check = [
        "grant",
        "check",
        "--room",
        &room,
        "--seat",
        "site-capt",
        "--class",
        "operator",
        "--workspace",
        "site",
    ];
    let site_withhold = [
        "grant",
        "withhold",
        "--room",
        &room,
        "--as",
        "0-chief",
        "--to",
        "captain",
        "--class",
        "land",
        "--workspace",
        "site",
        "--source",
        "chief chat",
    ];
    ok_json(&root, &site_withhold, &[]);
    let added = ok_json(
        &root,
        &[
            "grant",
            "add",
            "--room",
            &room,
            "--as",
            "0-chief",
            "--to",
            "captain",
            "--class",
            "operator",
            "--workspace",
            "site",
            "--source",
            "chief chat",
        ],
        &[],
    );
    let id = added["id"].as_i64().unwrap().to_string();
    let opened = ok_json(
        &root,
        &[
            "request",
            "open",
            "--json",
            "--room",
            &room,
            "--as",
            "site-capt",
            "--class",
            "operator",
            "--record",
            "r1",
            "--ask",
            "Start the drain?",
            "--option",
            "a: yes",
            "--option",
            "b: no",
            "--recommend",
            "a",
        ],
        &[],
    );
    let request = opened["id"].as_str().unwrap();

    // While the room is open the day grant authorizes.
    let checked = ok_json(&root, &site_check, &[]);
    assert_eq!(checked["allowed"], true, "{checked}");
    assert_eq!(checked["grant_id"].to_string(), id, "{checked}");

    ok_json(
        &root,
        &["roster", "close", "--room", &room, "--json"],
        &chief,
    );

    // The day grant ended with the room: the check no longer takes it, and a closed room refuses
    // every request write, delegated settlement included, before it reads the grant.
    assert_eq!(err_code(&root, &site_check, &[]), "not_authorized");
    let settle = [
        "request",
        "settle",
        "--room",
        &room,
        "--as",
        "site-capt",
        "--json",
        request,
        "--option",
        "a",
    ];
    assert_eq!(err_code(&root, &settle, &[]), "room_closed");
    let seat = ok_json(
        &root,
        &[
            "grant",
            "list",
            "--room",
            &room,
            "--seat",
            "site-capt",
            "--json",
        ],
        &[],
    );
    assert!(
        seat["settles"]
            .as_array()
            .unwrap()
            .iter()
            .all(|entry| entry["class"] != "operator"),
        "{seat}"
    );
    // A catalog default and a withhold are not day grants: the withhold still narrows `land`.
    assert_eq!(
        err_code(
            &root,
            &[
                "grant",
                "check",
                "--room",
                &room,
                "--seat",
                "site-capt",
                "--class",
                "land",
                "--workspace",
                "site",
            ],
            &[]
        ),
        "not_authorized"
    );
    ok_json(
        &root,
        &[
            "grant", "check", "--room", &room, "--seat", "0-chief", "--class", "staffing",
        ],
        &[],
    );

    // Grant writes refuse and store and mail nothing. A read as a seat stamps that seat's `seen`
    // with the current second, so the mail comparison leaves `seen` out and keeps the counts.
    let without_seen = |mut mail: Value| {
        for seat in mail["seats"].as_array_mut().unwrap() {
            seat.as_object_mut().unwrap().remove("seen");
        }
        mail
    };
    let grants = ok_json(&root, &["grant", "list", "--room", &room, "--json"], &[]);
    let mail = without_seen(ok_json(
        &root,
        &["mail", "who", "--room", &room, "--as", "0-chief", "--json"],
        &[],
    ));
    let add = [
        "grant",
        "add",
        "--room",
        &room,
        "--as",
        "0-chief",
        "--to",
        "captain",
        "--class",
        "operator",
        "--workspace",
        "orbit",
        "--source",
        "chief chat",
    ];
    let revoke = ["grant", "revoke", "--room", &room, "--as", "0-chief", &id];
    for args in [&add[..], &site_withhold[..], &revoke[..]] {
        assert_eq!(err_code(&root, args, &[]), "room_closed", "{args:?}");
    }
    assert_eq!(
        ok_json(&root, &["grant", "list", "--room", &room, "--json"], &[]),
        grants
    );
    assert_eq!(
        without_seen(ok_json(
            &root,
            &["mail", "who", "--room", &room, "--as", "0-chief", "--json"],
            &[]
        )),
        mail
    );
}

#[test]
fn v2_platoon_grant_defaults_reach_withholds_and_house_bindings() {
    use formation_store::{GroupId, HomeStore, RosterSeat};

    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.path().join("formation-home");
    let group = "g-grants";

    let run = |session: Option<&str>, args: &[&str]| {
        let mut cmd = root.command(env!("CARGO_BIN_EXE_formation"));
        cmd.env("FORMATION_HOME", &home)
            .env_remove("FORMATION_ROOM")
            .env_remove("FORMATION_GROUP")
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .env_remove("CODEX_THREAD_ID")
            .env_remove("ANTIGRAVITY_CONVERSATION_ID");
        if let Some(session) = session {
            cmd.env("CODEX_THREAD_ID", session);
        }
        cmd.args(args);
        support::SpawnedChild::spawn(&mut cmd).wait_within(std::time::Duration::from_secs(30))
    };

    let seat = |name: &str, role: &str, ws: Option<&str>, parent: Option<&str>| RosterSeat {
        name: name.to_owned(),
        role: role.to_owned(),
        workspace: ws.map(str::to_owned),
        workspaces: Vec::new(),
        reports_to: parent.map(str::to_owned),
        model: None,
        effort: None,
        record: None,
    };
    let seats = [
        seat("0-colonel", "colonel", None, Some("general")),
        seat("arch-major", "major", None, Some("0-colonel")),
        seat("tools-capt", "captain", None, Some("0-colonel")),
        seat("orbit-lt", "lieutenant", Some("orbit"), Some("tools-capt")),
        seat("orbit-sgt", "sergeant", Some("orbit"), Some("orbit-lt")),
        seat("canon-lt", "lieutenant", Some("canon"), Some("0-colonel")),
    ];
    bare_group::open(&home, group);
    for entry in &seats {
        let out = run(
            Some(&format!("sess-{}", entry.name)),
            &[
                "--cli-version",
                "2",
                "mail",
                "join",
                &entry.name,
                "--group",
                group,
            ],
        );
        assert!(out.status.success(), "{out:?}");
    }
    let gid = GroupId::try_new(group).unwrap();
    HomeStore::open(&home)
        .unwrap()
        .write_group(&gid, |tx| {
            tx.roster()
                .apply_seats(&seats, 1, Some("0-colonel"), Some(2))
        })
        .unwrap();

    let ok_v2 = |session: Option<&str>, args: &[&str]| -> Value {
        let out = run(session, args);
        assert!(
            out.status.success(),
            "failed: {args:?} -> {}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    };
    let err_v2 = |session: Option<&str>, args: &[&str]| -> String {
        let out = run(session, args);
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        serde_json::from_slice::<Value>(&out.stderr).unwrap()["code"]
            .as_str()
            .unwrap()
            .to_owned()
    };

    // Catalog defaults by v2 rank:
    // - orbit-sgt settles repair in orbit
    // - orbit-lt settles ship & land in orbit (not repair because orbit-sgt exists)
    // - canon-lt settles repair, ship & land in canon (no sergeant in canon)
    // - tools-capt & arch-major have NO catalog defaults
    // - 0-colonel settles staffing across the group
    let sgt_list = ok_v2(
        None,
        &[
            "grant",
            "list",
            "--group",
            group,
            "--seat",
            "orbit-sgt",
            "--json",
        ],
    );
    let sgt_classes: Vec<&str> = sgt_list["settles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["class"].as_str().unwrap())
        .collect();
    assert_eq!(sgt_classes, vec!["repair"]);

    let orbit_lt_list = ok_v2(
        None,
        &[
            "grant", "list", "--group", group, "--seat", "orbit-lt", "--json",
        ],
    );
    let orbit_lt_classes: Vec<&str> = orbit_lt_list["settles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["class"].as_str().unwrap())
        .collect();
    assert_eq!(orbit_lt_classes, vec!["ship", "land"]);

    let canon_lt_list = ok_v2(
        None,
        &[
            "grant", "list", "--group", group, "--seat", "canon-lt", "--json",
        ],
    );
    let canon_lt_classes: Vec<&str> = canon_lt_list["settles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["class"].as_str().unwrap())
        .collect();
    assert_eq!(canon_lt_classes, vec!["repair", "ship", "land"]);

    for empty_seat in ["tools-capt", "arch-major"] {
        let list = ok_v2(
            None,
            &[
                "grant", "list", "--group", group, "--seat", empty_seat, "--json",
            ],
        );
        assert_eq!(list["settles"], json!([]), "{empty_seat}: {list}");
    }

    let col_list = ok_v2(
        None,
        &[
            "grant",
            "list",
            "--group",
            group,
            "--seat",
            "0-colonel",
            "--json",
        ],
    );
    let col_classes: Vec<&str> = col_list["settles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["class"].as_str().unwrap())
        .collect();
    assert_eq!(col_classes, vec!["staffing"]);

    // Grouped view reports `general` as the operator default holder for operator-held classes.
    let by_class = ok_v2(
        None,
        &[
            "grant", "list", "--group", group, "--by", "class", "--class", "design", "--json",
        ],
    );
    assert_eq!(by_class["groups"][0]["default_holder"], "general");

    // Non-grantable classes and reserved/private targets are refused.
    assert_eq!(
        err_v2(
            Some("sess-0-colonel"),
            &[
                "grant",
                "add",
                "--group",
                group,
                "--to",
                "private",
                "--class",
                "repair",
                "--workspace",
                "orbit",
                "--source",
                "chat",
                "--json",
            ],
        ),
        "private_no_seat"
    );
    assert_eq!(
        err_v2(
            Some("sess-0-colonel"),
            &[
                "grant",
                "add",
                "--group",
                group,
                "--to",
                "general",
                "--class",
                "design",
                "--workspace",
                "orbit",
                "--source",
                "chat",
                "--json",
            ],
        ),
        "unknown_seat"
    );
    assert_eq!(
        err_v2(
            Some("sess-0-colonel"),
            &[
                "grant",
                "add",
                "--group",
                group,
                "--to",
                "chief",
                "--class",
                "design",
                "--workspace",
                "orbit",
                "--source",
                "chat",
                "--json",
            ],
        ),
        "unknown_seat"
    );

    // House file with v2 ranks, `general` class holder, and a withhold on lieutenant/land/orbit.
    let house = json!({
        "version": 2,
        "classes": [
            {"name": "wording", "covers": "Shared copy edits", "holder": "general"}
        ],
        "grants": [
            {
                "effect": "withhold",
                "to": "lieutenant",
                "class": "land",
                "workspace": "orbit",
                "source": "general order"
            }
        ],
        "subjects": [
            {"name": "review", "covers": "Review rules"}
        ],
        "rules": [
            {
                "id": "r-colonel",
                "to": ["colonel", "major"],
                "about": ["review"],
                "rule": "Check architecture notes before approving.",
                "source": "general order"
            }
        ]
    });
    let mut load = root.command(env!("CARGO_BIN_EXE_formation"));
    load.env("FORMATION_HOME", &home)
        .env("CODEX_THREAD_ID", "sess-0-colonel")
        .args(["house", "load", "--group", group]);
    let load_out =
        support::output_with_input(&mut load, root.path(), &serde_json::to_vec(&house).unwrap());
    assert!(
        load_out.status.success(),
        "{}",
        String::from_utf8_lossy(&load_out.stderr)
    );

    // House withhold blocks orbit-lt from landing in orbit while canon-lt keeps land in canon.
    assert_eq!(
        err_v2(
            None,
            &[
                "grant",
                "check",
                "--group",
                group,
                "--seat",
                "orbit-lt",
                "--class",
                "land",
                "--workspace",
                "orbit",
                "--json",
            ],
        ),
        "not_authorized"
    );
    let canon_ok = ok_v2(
        None,
        &[
            "grant",
            "check",
            "--group",
            group,
            "--seat",
            "canon-lt",
            "--class",
            "land",
            "--workspace",
            "canon",
            "--json",
        ],
    );
    assert_eq!(canon_ok["class"], "land");

    // House rule binds to colonel & major and is visible to both.
    let col_rules = ok_v2(
        None,
        &[
            "rule",
            "list",
            "--group",
            group,
            "--seat",
            "0-colonel",
            "--json",
        ],
    );
    assert_eq!(col_rules["rules"].as_array().unwrap().len(), 1);
    assert_eq!(col_rules["rules"][0]["id"], "r-colonel");
    let maj_rules = ok_v2(
        None,
        &[
            "rule",
            "list",
            "--group",
            group,
            "--seat",
            "arch-major",
            "--json",
        ],
    );
    assert_eq!(maj_rules["rules"].as_array().unwrap().len(), 1);
    assert_eq!(maj_rules["rules"][0]["id"], "r-colonel");

    // Granting a captain `design` on `all` reaches only its company (`orbit`), not `canon`.
    let mut add = root.command(env!("CARGO_BIN_EXE_formation"));
    add.env("FORMATION_HOME", &home).args([
        "grant",
        "add",
        "--group",
        group,
        "--to",
        "tools-capt",
        "--class",
        "design",
        "--workspace",
        "all",
        "--json",
    ]);
    let add_out = support::on_terminal(add);
    assert!(add_out.status.success(), "{}", add_out.stderr);

    let orbit_check = ok_v2(
        None,
        &[
            "grant",
            "check",
            "--group",
            group,
            "--seat",
            "tools-capt",
            "--class",
            "design",
            "--workspace",
            "orbit",
            "--json",
        ],
    );
    assert_eq!(orbit_check["class"], "design");
    assert_eq!(
        err_v2(
            None,
            &[
                "grant",
                "check",
                "--group",
                group,
                "--seat",
                "tools-capt",
                "--class",
                "design",
                "--workspace",
                "canon",
                "--json",
            ],
        ),
        "not_authorized"
    );
}
