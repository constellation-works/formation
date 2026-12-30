//! Integration tests for `formation grant` commands, precedence, mail and refusals.
#![allow(
    clippy::unwrap_used,
    reason = "integration tests panic on unexpected setup errors"
)]
#![expect(
    clippy::disallowed_methods,
    reason = "a test runs the built binary; production code may not"
)]

#[allow(dead_code, reason = "grant tests use the bounded stdin helper")]
mod support;

use cw_testkit::TempRoot;
use formation_store::contract::{
    GrantEffect, GrantLifetime, GrantOrigin, GrantTargetKind, NewGrant,
};
use serde_json::{Value, json};
use std::process::Output;

use support::{bare_group, staffed};

fn home(root: &TempRoot) -> std::path::PathBuf {
    root.path().join("formation-home")
}

fn run_bin(root: &TempRoot, args: &[&str], env: &[(&str, &str)]) -> Output {
    let mut cmd = root.command(env!("CARGO_BIN_EXE_formation"));
    cmd.env("FORMATION_HOME", home(root)).args(args);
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

fn terminal_grant(root: &TempRoot, args: &[&str]) -> Value {
    let mut cmd = root.command(env!("CARGO_BIN_EXE_formation"));
    cmd.env("FORMATION_HOME", home(root))
        .args(args)
        .arg("--json");
    support::general::json_of(&support::on_terminal(cmd))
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

fn apply_roster(root: &TempRoot, group: &str, roster: &Value) {
    staffed::apply(&home(root), group, roster);
}

fn load_house_file(root: &TempRoot, group: &str, file: &Value) {
    let mut command = root.command(env!("CARGO_BIN_EXE_formation"));
    command.env("FORMATION_HOME", home(root)).args([
        "house",
        "load",
        "--group",
        group,
        "--as",
        "0-colonel",
    ]);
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
                "name": "0-colonel",
                "role": "colonel",
                "host": "claude-desktop"
            },
            {
                "name": "0-major",
                "role": "major",
                "host": "claude-desktop",
                "reports_to": "0-colonel"
            },
            {
                "name": "orbit-lt",
                "role": "lieutenant",
                "workspace": "orbit",
                "host": "codex-desktop",
                "reports_to": "0-colonel"
            },
            {
                "name": "orbit-sgt",
                "role": "sergeant",
                "workspace": "orbit",
                "host": "headless",
                "reports_to": "orbit-lt"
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
    for seat in ["0-colonel", "orbit-lt", "site-lt"] {
        staffed::join(&home(&root), &group, seat, None);
    }
    apply_roster(&root, &group, &standard_roster());
    (root, group)
}

/// Make the group's next receipt `i64::MAX`.
fn seed_last_receipt(root: &TempRoot, group: &str) {
    let out = root
        .command("python3")
        .args([
            "-c",
            "import sqlite3 as s,sys; db = s.connect(sys.argv[1]); \
             db.execute('INSERT OR REPLACE INTO group_sequence (group_id, last_receipt) \
             VALUES (?, ?)', (sys.argv[2], int(sys.argv[3]))); db.commit()",
        ])
        .arg(home(root).join("formation.sqlite3"))
        .args([group, &(i64::MAX - 1).to_string()])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
}

#[test]
fn a_colonel_all_grant_covers_the_unit_workspaces_and_the_list_says_all() {
    let root = TempRoot::new("FORMATION").unwrap();
    let group = "g-1".to_owned();
    for seat in ["0-colonel", "orbit-lt"] {
        staffed::join(&home(&root), &group, seat, None);
    }
    // The colonel's roster entry names a workspace of its own, apart from the unit's.
    apply_roster(
        &root,
        &group,
        &json!({
            "version": 2,
            "seats": [
                {"name": "0-colonel", "role": "colonel", "workspace": "hq",
                 "host": "claude-desktop"},
                {"name": "orbit-lt", "role": "lieutenant", "workspace": "orbit",
                 "host": "codex-desktop", "reports_to": "0-colonel"}
            ],
            "routes": []
        }),
    );
    terminal_grant(
        &root,
        &[
            "grant",
            "add",
            "--group",
            &group,
            "--to",
            "colonel",
            "--class",
            "operator",
            "--workspace",
            "all",
            "--source",
            "operator chat",
        ],
    );

    let checked = ok_json(
        &root,
        &[
            "grant",
            "check",
            "--group",
            &group,
            "--seat",
            "0-colonel",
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
            "grant",
            "list",
            "--group",
            &group,
            "--seat",
            "0-colonel",
            "--json",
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

/// A group with an applied roster: a colonel staffed in `hq` and a lieutenant in `orbit`.
fn colonel_in_hq_group() -> (TempRoot, String) {
    let root = TempRoot::new("FORMATION").unwrap();
    let group = "g-1".to_owned();
    for seat in ["0-colonel", "orbit-lt"] {
        staffed::join(&home(&root), &group, seat, None);
    }
    apply_roster(
        &root,
        &group,
        &json!({
            "version": 2,
            "seats": [
                {"name": "0-colonel", "role": "colonel", "workspace": "hq",
                 "host": "claude-desktop"},
                {"name": "orbit-lt", "role": "lieutenant", "workspace": "orbit",
                 "host": "codex-desktop", "reports_to": "0-colonel"}
            ],
            "routes": []
        }),
    );
    (root, group)
}

#[test]
fn an_omitted_check_workspace_is_the_colonels_roster_workspace() {
    let (root, group) = colonel_in_hq_group();
    terminal_grant(
        &root,
        &[
            "grant",
            "add",
            "--group",
            &group,
            "--to",
            "colonel",
            "--class",
            "operator",
            "--workspace",
            "all",
            "--source",
            "operator chat",
        ],
    );
    ok_json(
        &root,
        &[
            "grant",
            "withhold",
            "--as",
            "0-colonel",
            "--group",
            &group,
            "--to",
            "colonel",
            "--class",
            "operator",
            "--workspace",
            "hq",
            "--source",
            "operator chat",
        ],
        &[],
    );

    // The omitted workspace defaults to the colonel's roster workspace, `hq`, so it refuses
    // exactly as the explicit `hq` check does, despite the rank `all` grant.
    let implicit = err_code(
        &root,
        &[
            "grant",
            "check",
            "--group",
            &group,
            "--seat",
            "0-colonel",
            "--class",
            "operator",
        ],
        &[],
    );
    let explicit_hq = err_code(
        &root,
        &[
            "grant",
            "check",
            "--group",
            &group,
            "--seat",
            "0-colonel",
            "--class",
            "operator",
            "--workspace",
            "hq",
        ],
        &[],
    );
    assert_eq!(implicit, "not_authorized");
    assert_eq!(explicit_hq, "not_authorized");

    // The colonel's `all` row still covers another unit workspace, and its list says `all`.
    let orbit_check = ok_json(
        &root,
        &[
            "grant",
            "check",
            "--group",
            &group,
            "--seat",
            "0-colonel",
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
            "grant",
            "list",
            "--group",
            &group,
            "--seat",
            "0-colonel",
            "--json",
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
fn an_omitted_check_workspace_takes_a_rank_grant_for_the_colonels_roster_workspace() {
    let (root, group) = colonel_in_hq_group();
    terminal_grant(
        &root,
        &[
            "grant",
            "add",
            "--group",
            &group,
            "--to",
            "colonel",
            "--class",
            "operator",
            "--workspace",
            "hq",
            "--source",
            "operator chat",
        ],
    );

    // The rank's named `hq` grant covers the omitted check exactly as `--workspace hq` does.
    let implicit = ok_json(
        &root,
        &[
            "grant",
            "check",
            "--group",
            &group,
            "--seat",
            "0-colonel",
            "--class",
            "operator",
        ],
        &[],
    );
    let explicit = ok_json(
        &root,
        &[
            "grant",
            "check",
            "--group",
            &group,
            "--seat",
            "0-colonel",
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
fn add_check_and_revoke_direction_for_colonel() {
    let (root, group) = setup_group();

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
                "direction"
            ],
            &[]
        ),
        "not_authorized"
    );

    let args = [
        "grant",
        "add",
        "--group",
        &group,
        "--to",
        "0-colonel",
        "--class",
        "direction",
        "--workspace",
        "all",
        "--for",
        "day",
        "--source",
        "advisor chat 2026-11-27 12:00",
    ];
    assert_eq!(
        err_code(&root, &[&args[..], &["--as", "0-colonel"]].concat(), &[]),
        "own_authority"
    );
    assert!(staffed::unread(&home(&root), &group, "0-colonel").is_empty());
    let added = terminal_grant(&root, &args);
    let grant_id = added["id"].as_i64().unwrap();
    assert_eq!(added["self_entered"], false);
    assert_eq!(added["entered_by"], "general");
    assert_eq!(added["notified"], json!(["0-colonel"]));

    let checked = ok_json(
        &root,
        &[
            "grant",
            "check",
            "--group",
            &group,
            "--seat",
            "0-colonel",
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
            "grant",
            "revoke",
            &id_text,
            "--group",
            &group,
            "--as",
            "0-colonel",
        ],
        &[],
    );
    assert_eq!(revoked["revoked"], true);
    assert_eq!(revoked["notified"], json!(["0-colonel"]));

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
                "grant",
                "revoke",
                &id_text,
                "--group",
                &group,
                "--as",
                "0-colonel"
            ],
            &[]
        ),
        "grant_already_revoked"
    );
}

#[test]
fn grant_writes_refuse_a_caller_without_a_joined_seat_and_change_nothing() {
    let (root, group) = setup_group();
    let added = ok_json(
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
            "orbit",
            "--source",
            "colonel chat",
        ],
        &[],
    );
    let id = added["id"].as_i64().unwrap().to_string();
    let before = ok_json(&root, &["grant", "list", "--group", &group, "--json"], &[]);

    // No seat and no session, and a session that never joined this group.
    let unjoined = [("CLAUDE_CODE_SESSION_ID", "sess-ghost")];
    let callers: [(&[(&str, &str)], &str); 2] =
        [(&[], "seat_required"), (&unjoined, "unauthorized_session")];
    for (env, code) in callers {
        for args in [
            vec![
                "grant",
                "add",
                "--group",
                &group,
                "--to",
                "colonel",
                "--class",
                "direction",
                "--source",
                "chat",
            ],
            vec![
                "grant",
                "withhold",
                "--group",
                &group,
                "--to",
                "lieutenant",
                "--class",
                "land",
                "--source",
                "chat",
            ],
            vec!["grant", "revoke", &id, "--group", &group],
        ] {
            assert_eq!(err_code(&root, &args, env), code, "{args:?}");
        }
    }

    // A seat on the roster that never joined the group is not a joined seat, and the refusal
    // names the join that binds it.
    let stranger = run_bin(
        &root,
        &[
            "grant",
            "revoke",
            &id,
            "--group",
            &group,
            "--as",
            "orbit-sgt",
        ],
        &[],
    );
    assert_eq!(stranger.status.code(), Some(1));
    let diagnostic: Value = serde_json::from_slice(&stranger.stderr).unwrap();
    assert_eq!(diagnostic["code"], "seat_required");
    assert_eq!(
        diagnostic["error"],
        format!(
            "seat `orbit-sgt` is not an active seat in group `{group}`; \
             run `formation mail join orbit-sgt --group {group}` from the seat's session first"
        )
    );

    assert_eq!(
        ok_json(&root, &["grant", "list", "--group", &group, "--json"], &[]),
        before
    );

    // Read-only views keep working without a caller.
    ok_json(
        &root,
        &[
            "grant",
            "list",
            "--group",
            &group,
            "--json",
            "--seat",
            "0-colonel",
        ],
        &[],
    );
    let revoked = ok_json(
        &root,
        &[
            "grant",
            "revoke",
            &id,
            "--group",
            &group,
            "--as",
            "0-colonel",
        ],
        &[],
    );
    assert_eq!(revoked["revoked_by"], "0-colonel");
}

#[test]
fn refuses_ungrantable_unknown_class_and_missing_source() {
    let (root, group) = setup_group();

    for forbidden in ["grant", "credentials"] {
        assert_eq!(
            err_code(
                &root,
                &[
                    "grant",
                    "add",
                    "--as",
                    "0-colonel",
                    "--group",
                    &group,
                    "--to",
                    "colonel",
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
                "0-colonel",
                "--group",
                &group,
                "--to",
                "colonel",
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
                "0-colonel",
                "--group",
                &group,
                "--to",
                "colonel",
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
                "0-colonel",
                "--group",
                &group,
                "--to",
                "colonel",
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
                "0-colonel",
                "--group",
                &group,
                "--to",
                "colonel",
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
    let (root, group) = setup_group();
    let before = ok_json(&root, &["grant", "list", "--group", &group, "--json"], &[]);
    let inbox_count = |seat: &str| -> usize {
        ok_json(
            &root,
            &["mail", "inbox", "--group", &group, "--as", seat],
            &[],
        )["messages"]
            .as_array()
            .unwrap()
            .len()
    };
    let before_colonel = inbox_count("0-colonel");
    let before_orbit = inbox_count("orbit-lt");
    let before_site = inbox_count("site-lt");

    // A well-formed workspace no seat is staffed in, and the `ALL` case slip for
    // the group-wide `all`, are refused for both write verbs. The message names
    // the staffed workspaces, as `request open` does for `unknown_workspace`.
    for workspace in ["nowhere", "ALL"] {
        for (effect, class) in [("add", "operator"), ("withhold", "land")] {
            let out = run_bin(
                &root,
                &[
                    "grant",
                    effect,
                    "--as",
                    "0-colonel",
                    "--group",
                    &group,
                    "--to",
                    "lieutenant",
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
        ok_json(&root, &["grant", "list", "--group", &group, "--json"], &[]),
        before
    );
    assert_eq!(inbox_count("0-colonel"), before_colonel);
    assert_eq!(inbox_count("orbit-lt"), before_orbit);
    assert_eq!(inbox_count("site-lt"), before_site);

    // Omitting `--workspace` still defaults to the group-wide `all`.
    let added = ok_json(
        &root,
        &[
            "grant",
            "add",
            "--as",
            "0-colonel",
            "--group",
            &group,
            "--to",
            "lieutenant",
            "--class",
            "operator",
            "--source",
            "chat",
        ],
        &[],
    );
    assert_eq!(added["workspace"], "all");
}

#[test]
fn withhold_removes_land_for_one_workspace_lieutenant_only() {
    let (root, group) = setup_group();

    ok_json(
        &root,
        &[
            "grant",
            "withhold",
            "--as",
            "0-colonel",
            "--group",
            &group,
            "--to",
            "lieutenant",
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
                "grant", "check", "--group", &group, "--seat", "site-lt", "--class", "land"
            ],
            &[]
        ),
        "not_authorized"
    );

    let orbit_check = ok_json(
        &root,
        &[
            "grant", "check", "--group", &group, "--seat", "orbit-lt", "--class", "land",
        ],
        &[],
    );
    assert_eq!(orbit_check["allowed"], true);
    assert_eq!(orbit_check["from"], "catalog");

    let site_list = ok_json(
        &root,
        &[
            "grant", "list", "--group", &group, "--seat", "site-lt", "--json",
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
            "grant", "list", "--group", &group, "--seat", "orbit-lt", "--json",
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
    let (root, group) = setup_group();

    // Rank grant on `all` workspaces, then rank withhold on `site`, then seat grant on `all`.
    ok_json(
        &root,
        &[
            "grant",
            "add",
            "--as",
            "0-colonel",
            "--group",
            &group,
            "--to",
            "lieutenant",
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
            "0-colonel",
            "--group",
            &group,
            "--to",
            "lieutenant",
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
                "--group",
                &group,
                "--seat",
                "site-lt",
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
            "--group",
            &group,
            "--seat",
            "orbit-lt",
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
            "0-colonel",
            "--group",
            &group,
            "--to",
            "site-lt",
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
            "--group",
            &group,
            "--seat",
            "site-lt",
            "--class",
            "direction",
        ],
        &[],
    );
    assert_eq!(checked["grant_id"], seat_grant["id"]);

    // Seed an exact same-timestamp grant and withhold to verify tie-breaking through the CLI.
    staffed::write(&home(&root), &group, |tx| {
        tx.grants().insert(&NewGrant {
            effect: GrantEffect::Withhold,
            target_kind: GrantTargetKind::Rank,
            target: "colonel",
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
            target: "colonel",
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
    });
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
                "operator"
            ],
            &[]
        ),
        "not_authorized"
    );
}

#[test]
fn self_entered_flag_marks_own_seat_or_rank_in_text_and_json() {
    let root = TempRoot::new("FORMATION").unwrap();
    let group = "g-1".to_owned();
    staffed::join(&home(&root), &group, "0-colonel", Some("sess-colonel"));
    staffed::join(&home(&root), &group, "orbit-lt", None);
    apply_roster(&root, &group, &standard_roster());

    // Only stored records from before the keeper rule can carry self-entered grants.
    staffed::write(&home(&root), &group, |tx| {
        for (target_kind, target, writer, class, workspace) in [
            (
                GrantTargetKind::Rank,
                "colonel",
                "0-colonel",
                "direction",
                "all",
            ),
            (
                GrantTargetKind::Seat,
                "orbit-lt",
                "orbit-lt",
                "operator",
                "orbit",
            ),
        ] {
            tx.grants().insert(&NewGrant {
                effect: GrantEffect::Grant,
                target_kind,
                target,
                class,
                workspace,
                limit: None,
                lifetime: GrantLifetime::Day,
                origin: GrantOrigin::Room,
                source: "historical chat",
                entered_by: Some(writer),
                entered_at: 1,
                entered_at_ns: 0,
            })?;
        }
        Ok(())
    });
    let listed = ok_json(&root, &["grant", "list", "--group", &group, "--json"], &[]);
    let rows = listed["grants"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|row| row["self_entered"] == true));

    // Entered by colonel for lieutenant -> not self-entered.
    let other_grant = ok_json(
        &root,
        &[
            "grant",
            "add",
            "--to",
            "lieutenant",
            "--class",
            "design",
            "--workspace",
            "orbit",
            "--for",
            "day",
            "--source",
            "colonel chat",
        ],
        &[("CLAUDE_CODE_SESSION_ID", "sess-colonel")],
    );
    assert_eq!(other_grant["self_entered"], false);

    let group_text = run_bin(&root, &["grant", "list", "--group", &group], &[]);
    assert!(group_text.status.success());
    let text = String::from_utf8(group_text.stdout).unwrap();
    assert_eq!(text.matches("self-entered").count(), 2);

    let seat_text = run_bin(
        &root,
        &["grant", "list", "--group", &group, "--seat", "0-colonel"],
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
    let (root, group) = setup_group();
    let inbox_count = |seat: &str| -> usize {
        let doc = ok_json(
            &root,
            &["mail", "inbox", "--group", &group, "--as", seat],
            &[],
        );
        doc["messages"].as_array().unwrap().len()
    };

    // 1. Add grant for `colonel` -> only `0-colonel` changes and gets 1 envelope.
    let added = terminal_grant(
        &root,
        &[
            "grant",
            "add",
            "--group",
            &group,
            "--to",
            "colonel",
            "--class",
            "direction",
            "--workspace",
            "all",
            "--for",
            "day",
            "--source",
            "chat 1",
        ],
    );
    assert_eq!(inbox_count("0-colonel"), 1);
    assert_eq!(inbox_count("orbit-lt"), 0);
    assert_eq!(inbox_count("site-lt"), 0);

    // 2. Withhold `land` for `lieutenant` on `site` -> only `site-lt` gets 1 envelope.
    ok_json(
        &root,
        &[
            "grant",
            "withhold",
            "--as",
            "0-colonel",
            "--group",
            &group,
            "--to",
            "lieutenant",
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
    assert_eq!(inbox_count("0-colonel"), 1);
    assert_eq!(inbox_count("orbit-lt"), 0);
    assert_eq!(inbox_count("site-lt"), 1);

    // 3. Revoke colonel's grant -> only `0-colonel` gets 1 more envelope (total 2).
    let id_text = added["id"].as_i64().unwrap().to_string();
    ok_json(
        &root,
        &[
            "grant",
            "revoke",
            &id_text,
            "--group",
            &group,
            "--as",
            "0-colonel",
        ],
        &[],
    );
    assert_eq!(inbox_count("0-colonel"), 2);
    assert_eq!(inbox_count("orbit-lt"), 0);
    assert_eq!(inbox_count("site-lt"), 1);

    // 4. Grant to an unjoined seat (`0-major`) -> no joined seat changes, 0 envelopes.
    let unjoined = ok_json(
        &root,
        &[
            "grant",
            "add",
            "--as",
            "0-colonel",
            "--group",
            &group,
            "--to",
            "0-major",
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
    assert_eq!(inbox_count("0-colonel"), 2);
    assert_eq!(inbox_count("orbit-lt"), 0);
    assert_eq!(inbox_count("site-lt"), 1);
}

#[test]
fn a_sole_notice_takes_the_last_free_envelope_identifier() {
    let (root, group) = setup_group();
    seed_last_receipt(&root, &group);

    let added = terminal_grant(
        &root,
        &[
            "grant",
            "add",
            "--group",
            &group,
            "--to",
            "colonel",
            "--class",
            "direction",
            "--workspace",
            "all",
            "--for",
            "day",
            "--source",
            "chat 1",
        ],
    );
    assert_eq!(added["notified"], json!(["0-colonel"]));
    let inbox = ok_json(
        &root,
        &["mail", "inbox", "--group", &group, "--as", "0-colonel"],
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
    let (root, group) = setup_group();
    seed_last_receipt(&root, &group);

    // Withholding `land` from lieutenants changes both joined lieutenants. The second envelope has
    // no identifier left after `i64::MAX`, so the whole grant write is refused.
    assert_eq!(
        err_code(
            &root,
            &[
                "grant",
                "withhold",
                "--as",
                "0-colonel",
                "--group",
                &group,
                "--to",
                "lieutenant",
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
    let listed = ok_json(&root, &["grant", "list", "--group", &group, "--json"], &[]);
    assert_eq!(listed["grants"], json!([]));
    for seat in ["orbit-lt", "site-lt"] {
        let inbox = ok_json(
            &root,
            &["mail", "inbox", "--group", &group, "--as", seat],
            &[],
        );
        assert_eq!(inbox["messages"], json!([]));
    }
}

#[test]
fn every_grant_command_refuses_group_without_applied_roster() {
    let root = TempRoot::new("FORMATION").unwrap();
    let group = "g-1".to_owned();
    staffed::join(&home(&root), &group, "0-colonel", None);

    for args in [
        vec![
            "grant",
            "add",
            "--as",
            "0-colonel",
            "--group",
            &group,
            "--to",
            "colonel",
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
            "0-colonel",
            "--group",
            &group,
            "--to",
            "lieutenant",
            "--class",
            "land",
            "--workspace",
            "orbit",
            "--for",
            "day",
            "--source",
            "chat",
        ],
        vec![
            "grant",
            "revoke",
            "1",
            "--group",
            &group,
            "--as",
            "0-colonel",
        ],
        vec!["grant", "list", "--group", &group],
        vec!["grant", "list", "--group", &group, "--seat", "0-colonel"],
        vec![
            "grant",
            "check",
            "--group",
            &group,
            "--seat",
            "0-colonel",
            "--class",
            "direction",
        ],
    ] {
        assert_eq!(err_code(&root, &args, &[]), "no_roster", "{args:?}");
    }
}

#[test]
fn grant_refusals_follow_output_mode() {
    let (root, group) = setup_group();

    let list = || ok_json(&root, &["grant", "list", "--group", &group, "--json"], &[]);
    let before = list();

    // Readable on a terminal or with FORMATION_FORMAT=human: the first stderr line.
    let human = run_bin(
        &root,
        &["grant", "list", "--group", &group, "--seat", "nobody"],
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
            "grant", "list", "--group", &group, "--seat", "nobody", "--json",
        ],
        vec!["grant", "list", "--group", &group, "--seat", "nobody"],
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
        "--group",
        &group,
        "--as",
        "0-colonel",
        "--to",
        "colonel",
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
        "error: class `credentials` stays with the general and can never be granted\n"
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
                "grant",
                effect,
                "--group",
                &group,
                "--as",
                "0-colonel",
                "--to",
                target,
                "--class",
                class,
                "--source",
                "chat",
            ];
            assert_eq!(err_code(&root, &args, &[]), "unknown_seat", "{args:?}");
        }
    }

    // A valid target does not repair an unknown explicit caller; use a joined seat as `--as`.
    let invalid_caller = [
        "grant",
        "add",
        "--group",
        &group,
        "--as",
        "ghost-seat",
        "--to",
        "colonel",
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
        "seat `ghost-seat` is not in the applied roster or joined to this group"
    );

    assert_eq!(list(), before);
    let seat = ok_json(
        &root,
        &[
            "grant",
            "list",
            "--group",
            &group,
            "--seat",
            "0-colonel",
            "--json",
        ],
        &[],
    );
    assert_eq!(seat["seat"], "0-colonel");

    let recovered = [
        "grant",
        "add",
        "--group",
        &group,
        "--as",
        "0-colonel",
        "--to",
        "lieutenant",
        "--class",
        "operator",
        "--source",
        "chat",
    ];
    assert!(ok_json(&root, &recovered, &[])["id"].is_number());
}

/// The general enters grants to the colonel. The colonel records the other fixtures.
fn colonel_grant(
    root: &TempRoot,
    group: &str,
    effect: &str,
    to: &str,
    class: &str,
    workspace: &str,
) {
    if effect == "add" && matches!(to, "0-colonel" | "colonel") {
        terminal_grant(
            root,
            &[
                "grant",
                effect,
                "--group",
                group,
                "--to",
                to,
                "--class",
                class,
                "--workspace",
                workspace,
                "--source",
                "operator chat",
            ],
        );
        return;
    }
    ok_json(
        root,
        &[
            "grant",
            effect,
            "--group",
            group,
            "--as",
            "0-colonel",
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

fn authority(root: &TempRoot, group: &str, flags: &[&str]) -> Value {
    let mut args = vec!["grant", "list", "--group", group, "--json"];
    args.extend_from_slice(flags);
    ok_json(root, &args, &[])
}

fn section<'a>(doc: &'a Value, key: &str) -> &'a Value {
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
    let (root, group) = setup_group();
    colonel_grant(&root, &group, "add", "lieutenant", "operator", "all");
    colonel_grant(&root, &group, "add", "colonel", "operator", "all");

    let doc = authority(&root, &group, &["--class", "operator"]);
    assert_eq!(doc["by"], "class");
    assert_eq!(doc["filters"]["class"], "operator");
    assert_eq!(doc["groups"].as_array().unwrap().len(), 1, "{doc}");
    let operator = section(&doc, "operator");
    assert_eq!(operator["default_holder"], "general");
    // A grant entered for `all` reads `all` on every seat, whatever the seat's own workspace.
    assert_eq!(
        holders(operator),
        [
            ("0-colonel", "all", "all"),
            ("orbit-lt", "all", "orbit"),
            ("site-lt", "all", "site"),
        ]
    );
    let first = &operator["entries"][0];
    assert_eq!(first["rank"], "colonel");
    assert_eq!(first["effect"], "grant");
    assert_eq!(first["from"], "grant");
    assert_eq!(first["origin"], "room");
    assert_eq!(first["grant_id"], 2);
    assert_eq!(first["limit"], Value::Null);
}

#[test]
fn every_class_is_listed_by_default_and_a_class_nobody_holds_says_so() {
    let (root, group) = setup_group();
    let doc = authority(&root, &group, &["--by", "class"]);
    let keys: Vec<&str> = doc["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|group| group["key"].as_str().unwrap())
        .collect();
    assert_eq!(&keys[..3], ["repair", "ship", "land"], "{keys:?}");
    assert_eq!(keys.len(), 12, "{keys:?}");
    let land = section(&doc, "land");
    assert_eq!(
        holders(land),
        [("orbit-lt", "orbit", "orbit"), ("site-lt", "site", "site")]
    );
    assert_eq!(land["entries"][0]["origin"], "catalog");
    // The sergeant holds repair for orbit, so the lieutenant does not.
    assert_eq!(
        holders(section(&doc, "repair")),
        [("orbit-sgt", "orbit", "orbit"), ("site-lt", "site", "site")]
    );
    let override_class = section(&doc, "override");
    assert_eq!(override_class["default_holder"], "nobody");
    assert_eq!(override_class["entries"], json!([]));

    let one = authority(&root, &group, &["--class", "override"]);
    assert_eq!(one["groups"].as_array().unwrap().len(), 1);
    assert_eq!(section(&one, "override")["entries"], json!([]));
}

#[test]
fn a_withdrawn_house_class_with_a_day_grant_has_no_default_holder_in_the_class_view() {
    let (root, group) = setup_group();
    load_house_file(
        &root,
        &group,
        &json!({
            "version": 1,
            "classes": [{
                "name": "wording",
                "covers": "A wording fix to shared documents",
                "holder": "nobody"
            }]
        }),
    );
    colonel_grant(&root, &group, "add", "orbit-lt", "wording", "all");

    // Omitting the house class withdraws its definition but leaves its day grant active.
    load_house_file(&root, &group, &json!({"version": 1}));

    let doc = authority(&root, &group, &["--by", "class"]);
    let wording = section(&doc, "wording");
    assert_eq!(wording.get("default_holder"), Some(&Value::Null), "{doc}");
    assert_eq!(wording["entries"].as_array().unwrap().len(), 1, "{doc}");
    assert_eq!(wording["entries"][0]["effect"], "grant", "{doc}");
    assert_eq!(wording["entries"][0]["origin"], "room", "{doc}");
}

#[test]
fn a_withhold_and_a_limit_show_in_the_class_view() {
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
            "site-lt",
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
    colonel_grant(&root, &group, "withhold", "lieutenant", "land", "site");

    let doc = authority(&root, &group, &["--class", "override"]);
    let entry = &section(&doc, "override")["entries"][0];
    assert_eq!(entry["seat"], "site-lt");
    assert_eq!(entry["limit"], "own rows only");
    assert_eq!(entry["workspace"], "site");

    let doc = authority(&root, &group, &["--class", "land", "--workspace", "site"]);
    let entries = section(&doc, "land")["entries"].as_array().unwrap().clone();
    assert_eq!(entries.len(), 1, "{doc}");
    assert_eq!(entries[0]["seat"], "site-lt");
    assert_eq!(entries[0]["effect"], "withhold");
    assert_eq!(entries[0]["from"], "withhold");
}

#[test]
fn a_workspace_filter_shows_the_winner_grant_check_selects() {
    let (root, group) = setup_group();
    colonel_grant(&root, &group, "add", "0-colonel", "operator", "all");
    colonel_grant(&root, &group, "withhold", "0-colonel", "operator", "site");

    let checked = err_code(
        &root,
        &[
            "grant",
            "check",
            "--group",
            &group,
            "--seat",
            "0-colonel",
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
        &group,
        &[
            "--class",
            "operator",
            "--workspace",
            "site",
            "--seat",
            "0-colonel",
        ],
    );
    let entries = section(&doc, "operator")["entries"]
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
        &group,
        &[
            "--class",
            "operator",
            "--workspace",
            "site",
            "--seat",
            "0-colonel",
            "--origin",
            "room",
        ],
    );
    let entries = section(&doc, "operator")["entries"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(entries.len(), 1, "{doc}");
    assert_eq!(entries[0]["effect"], "withhold");

    // The unfiltered view keeps the all-workspaces summary row beside the specific one.
    let doc = authority(
        &root,
        &group,
        &["--class", "operator", "--seat", "0-colonel"],
    );
    let scopes: Vec<(&str, &str)> = section(&doc, "operator")["entries"]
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

fn check_args<'a>(group: &'a str, seat: &'a str, workspace: &'a str) -> Vec<&'a str> {
    vec![
        "grant",
        "check",
        "--group",
        group,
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
    section(doc, "operator")["entries"]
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
    let usage = include_str!("../../../docs/usage.md");
    assert!(
        usage.contains("`applies_in`: effective; `seat_workspace`: the seat's roster workspace")
    );
    assert!(usage.contains(concat!(
        "A grant entered for `all` reads `all` in the grouped `workspace`, ",
        "but the seat-only `workspace` can show the seat's own workspace instead."
    )));
    let (root, group) = setup_group();
    colonel_grant(&root, &group, "add", "orbit-lt", "operator", "all");

    // `grant check` accepts the seat in `site`, whatever workspace it is staffed in.
    let checked = ok_json(&root, &check_args(&group, "orbit-lt", "site"), &[]);
    assert_eq!(checked["grant_id"], 1, "{checked}");

    let doc = authority(
        &root,
        &group,
        &["--class", "operator", "--workspace", "site"],
    );
    assert_eq!(
        operator_lines(&doc),
        [(
            "orbit-lt".into(),
            "all".into(),
            "site".into(),
            "grant".into()
        )],
        "{doc}"
    );
    let entry = &section(&doc, "operator")["entries"][0];
    assert_eq!(entry["grant_id"], checked["grant_id"], "{doc}");
    assert_eq!(entry["seat_workspace"], "orbit");

    let seat = ok_json(
        &root,
        &[
            "grant", "list", "--group", &group, "--seat", "orbit-lt", "--json",
        ],
        &[],
    );
    let entry = seat["settles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["class"] == "operator")
        .unwrap();
    assert_eq!(entry["workspace"], "orbit");
    assert!(entry.get("applies_in").is_none());

    // A workspace nobody is staffed in is covered the same way.
    let doc = authority(
        &root,
        &group,
        &["--class", "operator", "--workspace", "elsewhere"],
    );
    assert_eq!(
        operator_lines(&doc),
        [(
            "orbit-lt".into(),
            "all".into(),
            "elsewhere".into(),
            "grant".into()
        )],
        "{doc}"
    );

    // The seat's own workspace and the unfiltered view still read as before.
    let doc = authority(
        &root,
        &group,
        &["--class", "operator", "--workspace", "orbit"],
    );
    assert_eq!(
        operator_lines(&doc),
        [(
            "orbit-lt".into(),
            "all".into(),
            "orbit".into(),
            "grant".into()
        )],
        "{doc}"
    );
    let doc = authority(&root, &group, &["--class", "operator"]);
    assert_eq!(
        operator_lines(&doc),
        [(
            "orbit-lt".into(),
            "all".into(),
            "orbit".into(),
            "grant".into()
        )],
        "{doc}"
    );
}

#[test]
fn a_rank_wildcard_grant_stays_in_the_seats_staffed_workspace() {
    let (root, group) = setup_group();
    colonel_grant(&root, &group, "add", "lieutenant", "operator", "all");
    colonel_grant(&root, &group, "add", "orbit-lt", "design", "all");

    // The rank grant never reaches another workspace for a staffed lieutenant.
    let refused = err_code(&root, &check_args(&group, "orbit-lt", "site"), &[]);
    assert_eq!(refused, "not_authorized");
    ok_json(&root, &check_args(&group, "site-lt", "site"), &[]);

    let doc = authority(
        &root,
        &group,
        &["--class", "operator", "--workspace", "site"],
    );
    assert_eq!(
        operator_lines(&doc),
        [(
            "site-lt".into(),
            "all".into(),
            "site".into(),
            "grant".into()
        )],
        "{doc}"
    );

    // The seat-targeted grant for another class does reach `site`, beside it.
    let doc = authority(&root, &group, &["--workspace", "site", "--by", "seat"]);
    let design: Vec<_> = section(&doc, "orbit-lt")["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["class"] == "design")
        .map(|entry| entry["applies_in"].as_str().unwrap())
        .collect();
    assert_eq!(design, ["site"], "{doc}");
    assert!(
        section(&doc, "orbit-lt")["entries"]
            .as_array()
            .unwrap()
            .iter()
            .all(|entry| entry["class"] != "operator"),
        "{doc}"
    );
}

#[test]
fn a_workspace_specific_row_overrides_the_wildcard_seat_grant_in_the_filtered_workspace() {
    let (root, group) = setup_group();
    colonel_grant(&root, &group, "add", "orbit-lt", "operator", "all");
    colonel_grant(&root, &group, "withhold", "orbit-lt", "operator", "site");

    let refused = err_code(&root, &check_args(&group, "orbit-lt", "site"), &[]);
    assert_eq!(refused, "not_authorized");
    ok_json(&root, &check_args(&group, "orbit-lt", "elsewhere"), &[]);

    // The specific withhold wins in `site`; the `all` grant is not listed beside it.
    let doc = authority(
        &root,
        &group,
        &["--class", "operator", "--workspace", "site"],
    );
    assert_eq!(
        operator_lines(&doc),
        [(
            "orbit-lt".into(),
            "site".into(),
            "site".into(),
            "withhold".into()
        )],
        "{doc}"
    );
    // Another workspace still falls to the wildcard grant.
    let doc = authority(
        &root,
        &group,
        &["--class", "operator", "--workspace", "elsewhere"],
    );
    assert_eq!(
        operator_lines(&doc),
        [(
            "orbit-lt".into(),
            "all".into(),
            "elsewhere".into(),
            "grant".into()
        )],
        "{doc}"
    );
}

#[test]
fn a_workspace_filter_keeps_a_seat_wide_grant_that_beats_a_workspace_rank_withhold() {
    let (root, group) = setup_group();
    colonel_grant(&root, &group, "withhold", "lieutenant", "direction", "site");
    colonel_grant(&root, &group, "add", "site-lt", "direction", "all");

    // `grant check` lets the seat-targeted `all` grant beat the rank's `site` withhold.
    let checked = ok_json(
        &root,
        &[
            "grant",
            "check",
            "--group",
            &group,
            "--seat",
            "site-lt",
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
        &["--seat", "site-lt"][..],
        &["--seat", "site-lt", "--origin", "room"][..],
    ] {
        let mut args = vec!["--class", "direction", "--workspace", "site"];
        args.extend_from_slice(flags);
        let doc = authority(&root, &group, &args);
        let entries = section(&doc, "direction")["entries"]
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
        &group,
        &[
            "--class",
            "direction",
            "--workspace",
            "site",
            "--seat",
            "site-lt",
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
    let (root, group) = setup_group();
    colonel_grant(&root, &group, "add", "lieutenant", "operator", "all");
    colonel_grant(&root, &group, "add", "site-lt", "design", "site");

    // By workspace: the grant's own scope, with `all` first.
    let doc = authority(&root, &group, &["--by", "workspace", "--workspace", "site"]);
    let keys: Vec<&str> = doc["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|group| group["key"].as_str().unwrap())
        .collect();
    assert_eq!(keys, ["all", "site"], "{doc}");
    // The colonel's catalog default (`staffing`) is also scope `all`; the operator grant is the
    // one that reaches the site lieutenant.
    assert_eq!(
        holders(section(&doc, "all")),
        [("0-colonel", "all", "all"), ("site-lt", "all", "site")]
    );
    assert!(
        section(&doc, "site")["entries"]
            .as_array()
            .unwrap()
            .iter()
            .all(|entry| entry["seat"] == "site-lt")
    );
    assert!(!keys.contains(&"orbit"));

    // By rank.
    let doc = authority(&root, &group, &["--by", "rank", "--class", "operator"]);
    let keys: Vec<&str> = doc["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|group| group["key"].as_str().unwrap())
        .collect();
    assert_eq!(keys, ["lieutenant"]);
    let doc = authority(&root, &group, &["--rank", "sergeant"]);
    assert!(
        section(&doc, "repair")["entries"]
            .as_array()
            .unwrap()
            .iter()
            .all(|entry| entry["rank"] == "sergeant")
    );

    // By origin: the group's day grants apart from the catalog.
    let doc = authority(&root, &group, &["--by", "origin", "--origin", "room"]);
    assert_eq!(doc["groups"].as_array().unwrap().len(), 1);
    assert_eq!(doc["filters"]["origin"], "room");
    assert_eq!(
        section(&doc, "room")["entries"].as_array().unwrap().len(),
        3
    );

    // By seat, for one seat, in class order, including a withheld class before a granted one.
    colonel_grant(&root, &group, "withhold", "site-lt", "repair", "all");
    let doc = authority(&root, &group, &["--by", "seat", "--seat", "site-lt"]);
    assert_eq!(doc["groups"].as_array().unwrap().len(), 1);
    let entries = section(&doc, "site-lt")["entries"].as_array().unwrap();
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
    let (root, group) = setup_group();
    let human_env = [("FORMATION_FORMAT", "human")];

    for flags in [
        &["--by", "class"][..],
        &["--by", "origin"][..],
        &["--origin", "catalog"][..],
        &["--class", "land"][..],
    ] {
        let human = list_with(&root, &group, flags, &human_env);
        assert!(human.status.success(), "{flags:?}: {human:?}");
        let table = String::from_utf8(human.stdout).unwrap();
        let mut json_flags = flags.to_vec();
        json_flags.push("--json");
        let json = list_with(&root, &group, &json_flags, &[]);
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
    let (root, group) = setup_group();
    colonel_grant(&root, &group, "add", "lieutenant", "operator", "all");
    let out = run_bin(
        &root,
        &["grant", "list", "--group", &group, "--class", "operator"],
        &[("NO_COLOR", "1")],
    );
    assert!(out.status.success(), "{out:?}");
    let text = String::from_utf8(out.stdout).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 3, "{text}");
    assert!(lines[0].starts_with("CLASS"), "{text}");
    assert!(
        lines[1].contains("orbit-lt") && lines[1].contains("all"),
        "{text}"
    );
    assert!(lines[1].contains("grant 1"), "{text}");
    assert!(lines[2].contains("site-lt"), "{text}");

    let none = run_bin(
        &root,
        &[
            "grant",
            "list",
            "--group",
            &group,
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
    let usage = include_str!("../../../docs/usage.md");
    for claim in [
        "| Automatic (`FORMATION_FORMAT=auto` or unset), piped | Table on stdout |",
        "| `FORMATION_FORMAT=human` | Table on stdout |",
        "| `--json` or `FORMATION_FORMAT=json` | JSON on stdout |",
        "| Grouped (`--by`, or `--class`, `--workspace`, `--rank` or `--origin`, with or without `--seat`) | `groups[].entries` | Recorded |",
    ] {
        assert!(usage.contains(claim), "missing grant-list claim: {claim}");
    }
    let (root, group) = setup_group();
    colonel_grant(&root, &group, "add", "lieutenant", "operator", "all");
    // Automatic piped output is the table; only `--json` or `FORMATION_FORMAT=json` asks for JSON.
    let piped = list_with(&root, &group, &["--by", "class"], &[]);
    assert!(piped.status.success(), "{piped:?}");
    let text = String::from_utf8_lossy(&piped.stdout);
    assert!(text.starts_with("CLASS"), "{text}");
    let row = text
        .lines()
        .find(|line| line.contains("operator") && line.contains("orbit-lt"))
        .unwrap();
    assert!(row.split_whitespace().any(|cell| cell == "all"), "{row}");
    assert!(
        serde_json::from_slice::<Value>(&piped.stdout).is_err(),
        "{text}"
    );
    let human = list_with(
        &root,
        &group,
        &["--by", "class"],
        &[("FORMATION_FORMAT", "human")],
    );
    assert_eq!(human.stdout, piped.stdout);
    let json = list_with(&root, &group, &["--by", "class", "--json"], &[]);
    let doc: Value = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!(
        holders(section(&doc, "operator")),
        [("orbit-lt", "all", "orbit"), ("site-lt", "all", "site")]
    );
}

#[test]
fn the_seat_summary_can_omit_a_grant_that_still_covers_another_workspace() {
    let skill = include_str!("../../../plugin/skills/formation/references/authority.md");
    assert!(skill.contains(concat!(
        "`grant list --seat <seat>` is a summary. It can leave out a grant that covers every ",
        "repository, so an absent line is not a refusal. ",
        "`grant list --class <class>` shows who holds a class."
    )));
    let (root, group) = setup_group();
    colonel_grant(&root, &group, "add", "orbit-lt", "operator", "all");
    colonel_grant(&root, &group, "withhold", "orbit-lt", "operator", "orbit");
    let seat = ok_json(
        &root,
        &[
            "grant", "list", "--group", &group, "--seat", "orbit-lt", "--json",
        ],
        &[],
    );
    assert!(
        seat["settles"]
            .as_array()
            .unwrap()
            .iter()
            .all(|entry| entry["class"] != "operator")
    );
    let checked = ok_json(&root, &check_args(&group, "orbit-lt", "site"), &[]);
    assert_eq!(checked["allowed"], true);
    let grouped = authority(
        &root,
        &group,
        &["--class", "operator", "--workspace", "site"],
    );
    assert_eq!(
        holders(section(&grouped, "operator")),
        [("orbit-lt", "all", "site")]
    );
}

/// `grant list` for `group` with `flags` and the environment `env`, through a pipe.
fn list_with(root: &TempRoot, group: &str, flags: &[&str], env: &[(&str, &str)]) -> Output {
    let mut args = vec!["grant", "list", "--group", group];
    args.extend_from_slice(flags);
    run_bin(root, &args, env)
}

#[test]
fn the_format_variable_selects_the_grouped_json_document_as_the_json_flag_does() {
    let (root, group) = setup_group();
    colonel_grant(&root, &group, "add", "lieutenant", "operator", "all");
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
        let by_flag = list_with(&root, &group, &with_flag, &[]);
        let by_env = list_with(&root, &group, flags, &json_env);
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
    let (root, group) = setup_group();
    colonel_grant(&root, &group, "add", "lieutenant", "operator", "all");
    let human_env = [("FORMATION_FORMAT", "human")];
    let flag = list_with(&root, &group, &["--by", "class", "--json"], &human_env);
    let plain = list_with(&root, &group, &["--by", "class", "--json"], &[]);
    assert!(flag.status.success(), "{flag:?}");
    assert_eq!(flag.stdout, plain.stdout);
    serde_json::from_slice::<Value>(&flag.stdout).unwrap();
    // The same variable without the flag keeps the table.
    let table = list_with(&root, &group, &["--by", "class"], &human_env);
    let text = String::from_utf8(table.stdout).unwrap();
    assert!(text.starts_with("CLASS"), "{text}");
}

#[test]
fn the_group_and_seat_lists_follow_the_resolved_output_mode() {
    let (root, group) = setup_group();
    colonel_grant(&root, &group, "add", "lieutenant", "operator", "all");
    let json_env = [("FORMATION_FORMAT", "json")];
    let human_env = [("FORMATION_FORMAT", "human")];
    let cases: [(&[&str], &str); 2] = [(&[], "ID"), (&["--seat", "site-lt"], "CLASS")];
    for (flags, header) in cases {
        // The variable selects JSON; the flag keeps precedence over `human`.
        let json = list_with(&root, &group, flags, &json_env);
        assert!(json.status.success(), "{flags:?}: {json:?}");
        serde_json::from_slice::<Value>(&json.stdout).unwrap();

        let mut with_flag = flags.to_vec();
        with_flag.push("--json");
        let flagged = list_with(&root, &group, &with_flag, &human_env);
        assert!(flagged.status.success(), "{flags:?}: {flagged:?}");
        serde_json::from_slice::<Value>(&flagged.stdout).unwrap();

        // Human and the automatic piped default keep the table.
        for env in [&human_env[..], &[][..]] {
            let table = list_with(&root, &group, flags, env);
            assert!(table.status.success(), "{flags:?}: {table:?}");
            let text = String::from_utf8(table.stdout).unwrap();
            assert!(text.starts_with(header), "{flags:?}: {text}");
        }
    }
}

#[test]
fn the_authority_view_refuses_bad_names_and_accepts_a_well_formed_absent_workspace() {
    let (root, group) = setup_group();
    let base = ["grant", "list", "--group", &group, "--json"];
    for (flags, code) in [
        (["--class", "nonsense"], "unknown_class"),
        (["--rank", "general"], "unknown_rank"),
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
    // `all` and a name at the 96-byte limit. For `nowhere` only the colonel's row survives.
    let longest = "a".repeat(96);
    for workspace in ["all", "site", "nowhere", longest.as_str()] {
        let doc = authority(&root, &group, &["--by", "class", "--workspace", workspace]);
        assert_eq!(doc["filters"]["workspace"], workspace, "{doc}");
    }
    let nowhere = authority(&root, &group, &["--by", "class", "--workspace", "nowhere"]);
    assert_eq!(nowhere["groups"].as_array().unwrap().len(), 1, "{nowhere}");
    assert_eq!(
        holders(section(&nowhere, "staffing")),
        [("0-colonel", "all", "all")]
    );
    let out = run_bin(
        &root,
        &[&base[..], &["--origin", "elsewhere"]].concat(),
        &[],
    );
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn a_workspace_filter_keeps_a_group_wide_seat_grant_as_all_for_a_colonel() {
    let design = include_str!("../../../docs/design/delegated-authority/2_design.md");
    assert!(design.contains(concat!(
        "The colonel has no staffed workspace to confine it, so its seat-targeted or rank grant ",
        "for `all` is a group-wide row that the view retains with `applies_in` `all` under any ",
        "filtered workspace, unless the colonel has an entry for that workspace."
    )));
    let (root, group) = setup_group();
    colonel_grant(&root, &group, "add", "0-colonel", "operator", "all");

    // `grant check` accepts the colonel in any workspace.
    let checked = ok_json(&root, &check_args(&group, "0-colonel", "site"), &[]);
    assert_eq!(checked["grant_id"], 1, "{checked}");

    // The colonel serves the group, so the row is retained as `all` rather than rewritten to the
    // filtered workspace, with or without a staffed seat in it.
    for workspace in ["site", "elsewhere"] {
        let doc = authority(
            &root,
            &group,
            &["--class", "operator", "--workspace", workspace],
        );
        assert_eq!(
            operator_lines(&doc),
            [(
                "0-colonel".into(),
                "all".into(),
                "all".into(),
                "grant".into()
            )],
            "{doc}"
        );
        let entry = &section(&doc, "operator")["entries"][0];
        assert_eq!(entry["grant_id"], checked["grant_id"], "{doc}");
    }

    // A staffed lieutenant's row for the same grant is evaluated in the filtered workspace.
    colonel_grant(&root, &group, "add", "site-lt", "operator", "all");
    let doc = authority(
        &root,
        &group,
        &["--class", "operator", "--workspace", "site"],
    );
    assert_eq!(
        operator_lines(&doc),
        [
            (
                "0-colonel".into(),
                "all".into(),
                "all".into(),
                "grant".into()
            ),
            (
                "site-lt".into(),
                "all".into(),
                "site".into(),
                "grant".into()
            ),
        ],
        "{doc}"
    );
}

#[test]
fn a_colonel_wildcard_grant_beating_a_workspace_rank_withhold_lists_the_evaluated_workspace() {
    let (root, group) = setup_group();
    colonel_grant(&root, &group, "add", "0-colonel", "operator", "all");
    colonel_grant(&root, &group, "withhold", "colonel", "operator", "site");

    // The seat-targeted grant beats the rank's `site` withhold, so `grant check` selects it in
    // both a staffed workspace and one with no staffed seat.
    for workspace in ["site", "elsewhere"] {
        let checked = ok_json(&root, &check_args(&group, "0-colonel", workspace), &[]);
        assert_eq!(checked["allowed"], true, "{workspace}: {checked}");
        assert_eq!(checked["grant_id"], 1, "{workspace}: {checked}");
    }

    // The rank withhold is a lower-precedence contender for `site`, so the list selects the row
    // evaluated for `site`: the same grant, still entered for `all`, with `applies_in` `site`.
    let doc = authority(
        &root,
        &group,
        &[
            "--class",
            "operator",
            "--workspace",
            "site",
            "--seat",
            "0-colonel",
        ],
    );
    assert_eq!(
        operator_lines(&doc),
        [(
            "0-colonel".into(),
            "all".into(),
            "site".into(),
            "grant".into()
        )],
        "{doc}"
    );
    assert_eq!(
        section(&doc, "operator")["entries"][0]["grant_id"],
        1,
        "{doc}"
    );

    // With no contender entered for a workspace, the group-wide row stays `all`, staffed or not.
    for workspace in ["elsewhere", "nowhere"] {
        let doc = authority(
            &root,
            &group,
            &[
                "--class",
                "operator",
                "--workspace",
                workspace,
                "--seat",
                "0-colonel",
            ],
        );
        assert_eq!(
            operator_lines(&doc),
            [(
                "0-colonel".into(),
                "all".into(),
                "all".into(),
                "grant".into()
            )],
            "{workspace}: {doc}"
        );
        assert_eq!(
            section(&doc, "operator")["entries"][0]["grant_id"],
            1,
            "{doc}"
        );
    }

    // A write for a workspace no seat is staffed in is refused, so no contender
    // can be entered there and the group-wide row stays `all`.
    assert_eq!(
        err_code(
            &root,
            &[
                "grant",
                "withhold",
                "--group",
                &group,
                "--as",
                "0-colonel",
                "--to",
                "colonel",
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
        &group,
        &[
            "--class",
            "operator",
            "--workspace",
            "elsewhere",
            "--seat",
            "0-colonel",
        ],
    );
    assert_eq!(
        operator_lines(&doc),
        [(
            "0-colonel".into(),
            "all".into(),
            "all".into(),
            "grant".into()
        )],
        "{doc}"
    );
    assert_eq!(
        section(&doc, "operator")["entries"][0]["grant_id"],
        1,
        "{doc}"
    );
}

fn setup_literal_all_lieutenant_group() -> (TempRoot, String) {
    let root = TempRoot::new("FORMATION").unwrap();
    let group = "g-1".to_owned();
    for seat in ["0-colonel", "all-capt", "site-lt"] {
        staffed::join(&home(&root), &group, seat, None);
    }
    apply_roster(
        &root,
        &group,
        &json!({
            "version": 2,
            "seats": [
                {"name": "0-colonel", "role": "colonel", "host": "claude-desktop"},
                {
                    "name": "all-capt",
                    "role": "lieutenant",
                    "workspace": "all",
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
        }),
    );
    (root, group)
}

#[test]
fn a_lieutenant_assigned_literal_all_does_not_appear_as_group_wide_authority() {
    let (root, group) = setup_literal_all_lieutenant_group();
    colonel_grant(&root, &group, "add", "lieutenant", "operator", "all");

    // Defaults and rank grants for `all-capt` hold only in its literal workspace `all`.
    for class in ["repair", "ship", "land", "operator"] {
        assert_eq!(
            err_code(
                &root,
                &[
                    "grant",
                    "check",
                    "--group",
                    &group,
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
                "--group",
                &group,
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
                "--group",
                &group,
                "--seat",
                "site-lt",
                "--class",
                class,
                "--workspace",
                "site",
            ],
            &[],
        );
    }

    // Filtered by another workspace (`site`), only `site-lt` appears for defaults and the rank
    // grant, while `0-colonel` keeps genuine group-wide `staffing` authority.
    let site_view = authority(&root, &group, &["--by", "class", "--workspace", "site"]);
    for class in ["repair", "ship", "land", "operator"] {
        assert_eq!(
            holders(section(&site_view, class)),
            [(
                "site-lt",
                if class == "operator" { "all" } else { "site" },
                "site"
            )],
            "{class}: {site_view}"
        );
    }
    assert_eq!(
        holders(section(&site_view, "staffing")),
        [("0-colonel", "all", "all")],
        "{site_view}"
    );
    let all_capt_site = authority(
        &root,
        &group,
        &["--seat", "all-capt", "--workspace", "site", "--by", "class"],
    );
    assert_eq!(all_capt_site["groups"], json!([]), "{all_capt_site}");

    // Filtering by `all` itself or viewing unfiltered still shows `all-capt` in literal `all`.
    let all_view = authority(&root, &group, &["--by", "class", "--workspace", "all"]);
    for class in ["repair", "ship", "land", "operator"] {
        assert_eq!(
            holders(section(&all_view, class)),
            [("all-capt", "all", "all")],
            "{class}: {all_view}"
        );
    }
    assert_eq!(
        holders(section(&all_view, "staffing")),
        [("0-colonel", "all", "all")],
        "{all_view}"
    );

    let unfiltered = authority(&root, &group, &["--class", "land"]);
    assert_eq!(
        holders(section(&unfiltered, "land")),
        [("all-capt", "all", "all"), ("site-lt", "site", "site")],
        "{unfiltered}"
    );
}

#[test]
fn a_literal_all_lieutenant_keeps_seat_wildcard_grants_beside_group_wide_colonel_rows() {
    let (root, group) = setup_literal_all_lieutenant_group();
    colonel_grant(&root, &group, "add", "0-colonel", "direction", "all");
    colonel_grant(&root, &group, "add", "all-capt", "design", "all");
    colonel_grant(&root, &group, "add", "all-capt", "land", "all");

    let check_dir = ok_json(
        &root,
        &[
            "grant",
            "check",
            "--group",
            &group,
            "--seat",
            "0-colonel",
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
            "--group",
            &group,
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
            "--group",
            &group,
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

    let site_view = authority(&root, &group, &["--by", "class", "--workspace", "site"]);
    assert_eq!(
        holders(section(&site_view, "direction")),
        [("0-colonel", "all", "all")],
        "{site_view}"
    );
    assert_eq!(
        section(&site_view, "direction")["entries"][0]["grant_id"],
        check_dir["grant_id"]
    );
    assert_eq!(
        holders(section(&site_view, "design")),
        [("all-capt", "all", "site")],
        "{site_view}"
    );
    assert_eq!(
        section(&site_view, "design")["entries"][0]["grant_id"],
        check_design["grant_id"]
    );
    assert_eq!(
        holders(section(&site_view, "land")),
        [("all-capt", "all", "site"), ("site-lt", "site", "site")],
        "{site_view}"
    );
    assert_eq!(
        section(&site_view, "land")["entries"][0]["grant_id"],
        check_land["grant_id"]
    );
    // Classes with only catalog defaults stay absent for `all-capt` in `site`.
    assert_eq!(
        holders(section(&site_view, "ship")),
        [("site-lt", "site", "site")],
        "{site_view}"
    );

    // A workspace-specific seat withhold overrides the seat wildcard grant in `site` only.
    colonel_grant(&root, &group, "withhold", "all-capt", "design", "site");
    assert_eq!(
        err_code(
            &root,
            &[
                "grant",
                "check",
                "--group",
                &group,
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
    let site_design = authority(&root, &group, &["--class", "design", "--workspace", "site"]);
    assert_eq!(
        holders(section(&site_design, "design")),
        [("all-capt", "site", "site")],
        "{site_design}"
    );
    assert_eq!(
        section(&site_design, "design")["entries"][0]["effect"],
        "withhold"
    );
    let elsewhere_design = authority(
        &root,
        &group,
        &["--class", "design", "--workspace", "elsewhere"],
    );
    assert_eq!(
        holders(section(&elsewhere_design, "design")),
        [("all-capt", "all", "elsewhere")],
        "{elsewhere_design}"
    );
    assert_eq!(
        section(&elsewhere_design, "design")["entries"][0]["effect"],
        "grant"
    );
}

#[test]
fn a_staffed_seats_seat_wildcard_rows_appear_under_workspace_all_as_grant_check_decides() {
    let (root, group) = setup_literal_all_lieutenant_group();
    colonel_grant(&root, &group, "add", "site-lt", "design", "all");
    colonel_grant(&root, &group, "withhold", "site-lt", "land", "all");
    // A grant for another workspace and a rank grant stay out of the `all` view.
    colonel_grant(&root, &group, "add", "site-lt", "operator", "site");
    colonel_grant(&root, &group, "add", "lieutenant", "staffing", "all");

    let all_view = authority(&root, &group, &["--by", "class", "--workspace", "all"]);
    assert_eq!(
        holders(section(&all_view, "design")),
        [("site-lt", "all", "all")],
        "{all_view}"
    );
    let design_id = section(&all_view, "design")["entries"][0]["grant_id"].clone();
    let design_check = ok_json(
        &root,
        &[
            "grant",
            "check",
            "--group",
            &group,
            "--seat",
            "site-lt",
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
            "--group",
            &group,
            "--seat",
            "site-lt",
            "--class",
            "land",
            "--workspace",
            "all",
        ],
        &[],
    );
    assert_eq!(land_err, "not_authorized");
    let land = section(&all_view, "land");
    assert_eq!(
        land["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| (entry["seat"].as_str().unwrap(), entry["effect"].as_str()))
            .collect::<Vec<_>>(),
        [("all-capt", Some("grant")), ("site-lt", Some("withhold"))],
        "{all_view}"
    );

    // Defaults, rank grants and other-workspace seat grants of the staffed seat stay omitted,
    // and the literal-`all` lieutenant's own rows remain.
    let site_capt_rows: Vec<_> = all_view["groups"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|group| group["entries"].as_array().unwrap())
        .filter(|entry| entry["seat"] == "site-lt")
        .map(|entry| entry["class"].as_str().unwrap())
        .collect();
    assert_eq!(site_capt_rows, ["land", "design"], "{all_view}");
    assert_eq!(
        holders(section(&all_view, "repair")),
        [("all-capt", "all", "all")],
        "{all_view}"
    );
}

#[test]
fn retiring_the_only_sergeant_returns_repair_to_the_lieutenant() {
    let (root, group) = setup_group();
    let check = [
        "grant", "check", "--seat", "orbit-lt", "--class", "repair", "--group", &group, "--json",
    ];
    // A planned sergeant counts even before joining.
    assert_eq!(err_code(&root, &check, &[]), "not_authorized");
    ok_json(
        &root,
        &[
            "roster",
            "retire",
            "orbit-sgt",
            "--confirm",
            "--group",
            &group,
            "--json",
        ],
        &[],
    );
    let checked = ok_json(&root, &check, &[]);
    assert_eq!(checked["from"], "catalog");
    assert_eq!(checked["workspace"], "orbit");
    let view = authority(&root, &group, &["--class", "repair"]);
    assert_eq!(
        holders(section(&view, "repair")),
        [("orbit-lt", "orbit", "orbit"), ("site-lt", "site", "site")]
    );
    let seat = authority(&root, &group, &["--seat", "orbit-lt"]);
    assert!(seat["settles"].as_array().unwrap().iter().any(|entry| {
        entry["class"] == "repair" && entry["workspace"] == "orbit" && entry["from"] == "catalog"
    }));

    let settled = ok_json(
        &root,
        &[
            "request",
            "open",
            "--as",
            "orbit-lt",
            "--class",
            "repair",
            "--record",
            "fix",
            "--ask",
            "Repair now?",
            "--option",
            "a: Now",
            "--option",
            "b: Later",
            "--recommend",
            "a",
            "--settle",
            "a",
            "--group",
            &group,
            "--json",
        ],
        &[],
    );
    assert_eq!(settled["settlement"]["seat"], "orbit-lt");
}

#[test]
fn replacing_a_retired_colonel_keeps_group_reach_and_rank_grant_attribution() {
    let root = TempRoot::new("FORMATION").unwrap();
    let group = "g-replacement";
    apply_roster(
        &root,
        group,
        &json!({"seats": [{"name": "0-colonel", "role": "colonel"}]}),
    );
    // A historical rank grant predating the prohibition on self-grants.
    staffed::write(&home(&root), group, |tx| {
        tx.grants().insert(&NewGrant {
            effect: GrantEffect::Grant,
            target_kind: GrantTargetKind::Rank,
            target: "colonel",
            class: "operator",
            workspace: "all",
            limit: None,
            lifetime: GrantLifetime::Day,
            origin: GrantOrigin::Room,
            source: "historical chat",
            entered_by: Some("0-colonel"),
            entered_at: 1,
            entered_at_ns: 0,
        })?;
        Ok(())
    });
    ok_json(
        &root,
        &[
            "roster",
            "retire",
            "0-colonel",
            "--confirm",
            "--group",
            group,
            "--json",
        ],
        &[],
    );
    ok_json(
        &root,
        &[
            "roster", "add", "new-col", "--rank", "colonel", "--group", group, "--json",
        ],
        &[],
    );
    for flags in [&[][..], &["--history"][..]] {
        let listed = authority(&root, group, flags);
        assert_eq!(listed["grants"][0]["self_entered"], true);
    }
    let retired = authority(&root, group, &["--seat", "0-colonel"]);
    assert_eq!(retired["settles"], json!([]));
    let view = authority(&root, group, &["--by", "class", "--workspace", "orbit"]);
    for class in ["staffing", "operator"] {
        assert_eq!(holders(section(&view, class)), [("new-col", "all", "all")]);
    }
    let checked = ok_json(&root, &check_args(group, "new-col", "orbit"), &[]);
    assert_eq!(checked["self_entered"], true);
    assert_eq!(checked["relayed_by"], "0-colonel");

    let old = ok_json(
        &root,
        &["roster", "show", "0-colonel", "--group", group, "--json"],
        &[],
    );
    let lines = old["brief"]["lines"].as_array().unwrap();
    let settles = lines
        .iter()
        .find(|line| line["label"] == "settles")
        .unwrap();
    assert_eq!(settles["text"], "nothing");
}

#[test]
fn retired_seats_hold_no_grants_but_keep_their_history() {
    let root = TempRoot::new("FORMATION").unwrap();
    let group = "g-retirement";
    ok_json(&root, &["init", "--provider", "claude", "--json"], &[]);
    let mut open = root.command(env!("CARGO_BIN_EXE_formation"));
    open.env("FORMATION_HOME", home(&root)).args([
        "group",
        "add",
        "--attempt",
        "open",
        "--scribe-id",
        group,
        "--json",
    ]);
    let mut plan: Value =
        serde_json::from_slice(include_bytes!("../../../examples/plan.json")).unwrap();
    let units = plan["units"].as_array_mut().unwrap();
    for unit in &mut *units {
        if unit["id"] == "orbit" || unit["id"] == "scribe" {
            unit["parent"] = json!("tools");
        }
    }
    units.push(json!({"id": "tools", "kind": "company", "parent": "hq"}));
    let out =
        support::output_with_input(&mut open, root.path(), &serde_json::to_vec(&plan).unwrap());
    assert!(out.status.success(), "{out:?}");
    let colonel = [("CLAUDE_CODE_SESSION_ID", "sess-colonel")];
    ok_json(
        &root,
        &["mail", "join", "0-colonel", "--group", group, "--json"],
        &colonel,
    );

    let seats = ["canon-lt", "scribe-lt"];
    for seat in seats {
        let check = [
            "grant", "check", "--seat", seat, "--class", "ship", "--group", group, "--json",
        ];
        assert_eq!(ok_json(&root, &check, &colonel)["allowed"], true, "{seat}");
        colonel_grant(&root, group, "add", seat, "operator", "all");
    }
    colonel_grant(&root, group, "withhold", "canon-lt", "land", "canon");
    let history = authority(&root, group, &["--history"]);
    assert_eq!(history["grants"].as_array().unwrap().len(), 3);

    ok_json(
        &root,
        &[
            "roster",
            "retire",
            "canon-lt",
            "--confirm",
            "--group",
            group,
            "--json",
        ],
        &colonel,
    );
    let retired = ok_json(
        &root,
        &[
            "unit",
            "retire",
            "platoon",
            "scribe",
            "--confirm",
            "--claims",
            "no pending claims",
            "--evidence",
            "handoff-complete",
            "--worktree",
            "none",
            "--helper-results",
            "none",
            "--group",
            group,
            "--json",
        ],
        &colonel,
    );
    assert_eq!(retired["retired_seats"], json!(["scribe-lt"]));

    for seat in seats {
        let check = [
            "grant", "check", "--seat", seat, "--class", "ship", "--group", group, "--json",
        ];
        let out = run_bin(&root, &check, &colonel);
        assert_eq!(out.status.code(), Some(1), "{seat}: {out:?}");
        let refusal: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(refusal["code"], "seat_retired");
        assert!(
            refusal["error"]
                .as_str()
                .unwrap()
                .contains(&format!("seat `{seat}` is retired"))
        );

        let list = authority(&root, group, &["--seat", seat]);
        assert_eq!(list["settles"], json!([]));
        assert_eq!(list["withheld"], json!([]));
        assert_eq!(
            authority(&root, group, &["--seat", seat, "--class", "ship"])["groups"],
            json!([])
        );

        for action in ["add", "withhold"] {
            let args = [
                "grant",
                action,
                "--to",
                seat,
                "--class",
                "operator",
                "--source",
                "operator chat",
                "--group",
                group,
                "--json",
            ];
            assert_eq!(err_code(&root, &args, &colonel), "seat_retired");
        }
    }
    assert_eq!(authority(&root, group, &[])["grants"], json!([]));
    assert_eq!(authority(&root, group, &["--history"]), history);
    // Only the surviving platoon contributes a workspace to its captain's reach.
    colonel_grant(&root, group, "add", "tools-capt", "design", "all");
    let design = authority(&root, group, &["--class", "design"]);
    assert_eq!(
        holders(section(&design, "design")),
        [("tools-capt", "all", "orbit")]
    );
    assert_eq!(
        err_code(
            &root,
            &[
                "grant",
                "check",
                "--seat",
                "tools-capt",
                "--class",
                "design",
                "--workspace",
                "scribe",
                "--group",
                group,
                "--json",
            ],
            &[],
        ),
        "not_authorized"
    );
    let out = run_bin(
        &root,
        &[
            "grant",
            "check",
            "--seat",
            "orbit-lt",
            "--class",
            "operator",
            "--workspace",
            "canon",
            "--group",
            group,
            "--json",
        ],
        &colonel,
    );
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let refusal: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(refusal["code"], "not_authorized");
    assert!(
        refusal["error"]
            .as_str()
            .unwrap()
            .contains("default holder: general")
    );
    assert_eq!(
        holders(section(
            &authority(&root, group, &["--class", "ship"]),
            "ship"
        )),
        [
            ("formation-lt", "formation", "formation"),
            ("orbit-lt", "orbit", "orbit")
        ],
    );

    colonel_grant(&root, group, "add", "lieutenant", "operator", "all");
    colonel_grant(&root, group, "withhold", "lieutenant", "land", "all");
    assert_eq!(
        holders(section(
            &authority(&root, group, &["--class", "operator"]),
            "operator"
        )),
        [
            ("formation-lt", "all", "formation"),
            ("orbit-lt", "all", "orbit")
        ],
    );
    let land = authority(&root, group, &["--class", "land"]);
    let entries = section(&land, "land")["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 2);
    for entry in entries {
        assert!(matches!(
            entry["seat"].as_str(),
            Some("formation-lt" | "orbit-lt")
        ));
        assert_eq!(entry["effect"], "withhold");
    }
}

#[test]
fn a_closed_group_ends_its_day_grants_and_refuses_grant_writes() {
    // The colonel opens the group from its session, so it keeps the group and may close it.
    let root = TempRoot::new("FORMATION").unwrap();
    let group = "g-1".to_owned();
    staffed::join(&home(&root), &group, "0-colonel", Some("sess-colonel"));
    for seat in ["orbit-lt", "site-lt"] {
        staffed::join(&home(&root), &group, seat, None);
    }
    apply_roster(&root, &group, &standard_roster());
    let site_check = [
        "grant",
        "check",
        "--group",
        &group,
        "--seat",
        "site-lt",
        "--class",
        "operator",
        "--workspace",
        "site",
    ];
    let site_withhold = [
        "grant",
        "withhold",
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
        "colonel chat",
    ];
    ok_json(&root, &site_withhold, &[]);
    let added = ok_json(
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
            "operator",
            "--workspace",
            "site",
            "--source",
            "colonel chat",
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
            "--group",
            &group,
            "--as",
            "site-lt",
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

    // While the group is open the day grant authorizes.
    let checked = ok_json(&root, &site_check, &[]);
    assert_eq!(checked["allowed"], true, "{checked}");
    assert_eq!(checked["grant_id"].to_string(), id, "{checked}");

    staffed::close(&home(&root), &group, "0-colonel");

    // The day grant ended with the group: the check no longer takes it, and a closed group refuses
    // every request write, delegated settlement included, before it reads the grant.
    assert_eq!(err_code(&root, &site_check, &[]), "not_authorized");
    let settle = [
        "request", "settle", "--group", &group, "--as", "site-lt", "--json", request, "--option",
        "a",
    ];
    assert_eq!(err_code(&root, &settle, &[]), "group_state");
    let seat = ok_json(
        &root,
        &[
            "grant", "list", "--group", &group, "--seat", "site-lt", "--json",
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
                "--group",
                &group,
                "--seat",
                "site-lt",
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
            "grant",
            "check",
            "--group",
            &group,
            "--seat",
            "0-colonel",
            "--class",
            "staffing",
        ],
        &[],
    );

    // Grant writes refuse and store and mail nothing.
    let grants = ok_json(&root, &["grant", "list", "--group", &group, "--json"], &[]);
    let mail = || {
        ["0-colonel", "orbit-lt", "site-lt"].map(|seat| staffed::unread(&home(&root), &group, seat))
    };
    let mail_before = mail();
    let add = [
        "grant",
        "add",
        "--group",
        &group,
        "--as",
        "0-colonel",
        "--to",
        "lieutenant",
        "--class",
        "operator",
        "--workspace",
        "orbit",
        "--source",
        "colonel chat",
    ];
    let revoke = [
        "grant",
        "revoke",
        "--group",
        &group,
        "--as",
        "0-colonel",
        &id,
    ];
    for args in [&add[..], &site_withhold[..], &revoke[..]] {
        assert_eq!(err_code(&root, args, &[]), "group_state", "{args:?}");
    }
    assert_eq!(
        ok_json(&root, &["grant", "list", "--group", &group, "--json"], &[]),
        grants
    );
    assert_eq!(mail(), mail_before);
}

#[test]
fn platoon_grant_defaults_reach_withholds_and_house_bindings() {
    use formation_store::{GroupId, HomeStore, RosterSeat};

    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.path().join("formation-home");
    let group = "g-grants";

    let run = |session: Option<&str>, args: &[&str]| {
        let mut cmd = root.command(env!("CARGO_BIN_EXE_formation"));
        cmd.env("FORMATION_HOME", &home)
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
            &["mail", "join", &entry.name, "--group", group],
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

    let ok = |session: Option<&str>, args: &[&str]| -> Value {
        let out = run(session, args);
        assert!(
            out.status.success(),
            "failed: {args:?} -> {}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    };
    let code_of = |session: Option<&str>, args: &[&str]| -> String {
        let out = run(session, args);
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        serde_json::from_slice::<Value>(&out.stderr).unwrap()["code"]
            .as_str()
            .unwrap()
            .to_owned()
    };

    // Catalog defaults by rank:
    // - orbit-sgt settles repair in orbit
    // - orbit-lt settles ship & land in orbit (not repair because orbit-sgt exists)
    // - canon-lt settles repair, ship & land in canon (no sergeant in canon)
    // - tools-capt & arch-major have NO catalog defaults
    // - 0-colonel settles staffing across the group
    let sgt_list = ok(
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

    let orbit_lt_list = ok(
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

    let canon_lt_list = ok(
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
        let list = ok(
            None,
            &[
                "grant", "list", "--group", group, "--seat", empty_seat, "--json",
            ],
        );
        assert_eq!(list["settles"], json!([]), "{empty_seat}: {list}");
    }

    let col_list = ok(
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
    let by_class = ok(
        None,
        &[
            "grant", "list", "--group", group, "--by", "class", "--class", "design", "--json",
        ],
    );
    assert_eq!(by_class["groups"][0]["default_holder"], "general");

    // Non-grantable classes and reserved/private targets are refused.
    assert_eq!(
        code_of(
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
        code_of(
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
        code_of(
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

    // House file with a `general` class holder and a withhold on lieutenant/land/orbit.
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
        code_of(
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
    let canon_ok = ok(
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
    let col_rules = ok(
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
    let maj_rules = ok(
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

    let orbit_check = ok(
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
        code_of(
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
