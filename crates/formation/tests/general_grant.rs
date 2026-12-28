//! General integration tests.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "fixture failures should panic")]
#![allow(
    clippy::disallowed_methods,
    reason = "test fixtures run the built binary"
)]

#[allow(dead_code, reason = "this crate needs only the terminal helper")]
mod support;

use serde_json::json;

use support::general::{
    COLONEL, Home, LIEUTENANT, json_of, refused, terminal_readable_refused, terminal_refused,
};

#[test]
fn grants_from_the_terminal_use_general_without_self_entered_and_sessions_cannot_impersonate() {
    let home = Home::new();
    home.apply_roster("trial");

    let added = json_of(&home.terminal_cmd(
        None,
        &[
            "grant",
            "add",
            "--group",
            "trial",
            "--to",
            "colonel",
            "--class",
            "direction",
            "--workspace",
            "all",
            "--json",
        ],
    ));
    let grant_id = added["id"].as_i64().unwrap();
    assert_eq!(added["entered_by"], "general");
    assert_eq!(added["source"], "general");
    assert_eq!(added["self_entered"], false);
    assert_eq!(added["relayed_by"], json!(null));
    assert_eq!(added["notified"], json!(["colonel"]));

    let listed =
        json_of(&home.terminal_cmd(None, &["grant", "list", "--group", "trial", "--json"]));
    assert_eq!(listed["grants"][0]["source"], "general");
    assert_eq!(listed["grants"][0]["entered_by"], "general");
    assert_eq!(listed["grants"][0]["self_entered"], false);

    let table = home.terminal_cmd(None, &["grant", "list", "--group", "trial"]);
    assert!(table.status.success(), "{}", table.stderr);
    assert!(table.stdout.contains("general"), "{}", table.stdout);
    assert!(!table.stdout.contains("self-entered"), "{}", table.stdout);

    let colonel_mail = home.ok(COLONEL, &["inbox"]);
    assert_eq!(colonel_mail["messages"][0]["sender"], "general");
    assert_eq!(colonel_mail["messages"][0]["terminal"], true);

    let withheld = json_of(&home.terminal_cmd(
        None,
        &[
            "grant",
            "withhold",
            "--group",
            "trial",
            "--to",
            "lieutenant",
            "--class",
            "land",
            "--workspace",
            "site",
            "--json",
        ],
    ));
    assert_eq!(withheld["entered_by"], "general");
    assert_eq!(withheld["source"], "general");
    assert_eq!(withheld["self_entered"], false);

    let id_text = grant_id.to_string();
    let revoked = json_of(&home.terminal_cmd(
        None,
        &["grant", "revoke", &id_text, "--group", "trial", "--json"],
    ));
    assert_eq!(revoked["revoked"], true);
    assert_eq!(revoked["revoked_by"], "general");

    let history = json_of(&home.terminal_cmd(
        None,
        &["grant", "list", "--history", "--group", "trial", "--json"],
    ));
    let removed = &history["grants"][0];
    assert_eq!(removed["id"], grant_id);
    assert_eq!(removed["entered_by"], "general");
    assert_eq!(removed["revoked_via"], "terminal");
    assert_eq!(removed["revoked_by"], "general");
    assert_eq!(history["grants"][1]["revoked_via"], json!(null));

    terminal_refused(
        &home.terminal_cmd(
            Some("stranger"),
            &["grant", "list", "--history", "--group", "trial", "--json"],
        ),
        "unauthorized_session",
    );

    let events = home.audit();
    for command in ["grant add", "grant withhold", "grant revoke"] {
        let event = events
            .iter()
            .find(|event| event["command"] == command)
            .unwrap();
        assert_eq!(event["caller"], "general", "{command}");
        assert_eq!(event["terminal"], true, "{command}");
    }

    // Sessions cannot impersonate general, and unjoined sessions stay refused on a terminal.
    // A grant refusal on a terminal is the readable line; its code is in the piped JSON form.
    let as_general = [
        "grant",
        "add",
        "--group",
        "trial",
        "--as",
        "general",
        "--to",
        "colonel",
        "--class",
        "direction",
    ];
    terminal_readable_refused(
        &home.terminal_cmd(Some(COLONEL), &as_general),
        "`general` is the operator's reserved seat; pass this session's own seat",
    );
    refused(
        &home
            .command(Some(COLONEL))
            .args(as_general)
            .output()
            .unwrap(),
        "reserved_seat",
    );
    let unjoined = [
        "grant",
        "add",
        "--group",
        "trial",
        "--to",
        "colonel",
        "--class",
        "direction",
    ];
    terminal_readable_refused(
        &home.terminal_cmd(Some("stranger"), &unjoined),
        "session is not bound to an active seat in this group",
    );
    refused(
        &home
            .command(Some("stranger"))
            .args(unjoined)
            .output()
            .unwrap(),
        "unauthorized_session",
    );
    terminal_refused(
        &home.terminal_cmd(
            Some(COLONEL),
            &[
                "request", "--group", "trial", "--as", "general", "--json", "list",
            ],
        ),
        "reserved_seat",
    );
}

#[test]
fn the_general_lists_the_grants_a_seat_recorded_and_the_holder_reads_who_relayed_them() {
    let home = Home::new();
    home.apply_roster("trial");
    let add = |to: &'static str, class: &'static str| {
        vec![
            "grant",
            "add",
            "--group",
            "trial",
            "--to",
            to,
            "--class",
            class,
            "--workspace",
            "all",
        ]
    };
    json_of(&home.terminal_cmd(
        None,
        &[add("lieutenant", "design"), vec!["--json"]].concat(),
    ));
    for class in ["design", "direction"] {
        let to = if class == "design" {
            "colonel"
        } else {
            "lieutenant"
        };
        let mut cmd = home.command(Some(COLONEL));
        cmd.args(add(to, class))
            .args(["--source", "colonel chat", "--json"]);
        let out =
            support::SpawnedChild::spawn(&mut cmd).wait_within(std::time::Duration::from_secs(10));
        assert!(out.status.success(), "{out:?}");
        let added: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(added["relayed_by"], "colonel");
        assert_eq!(added["self_entered"], to == "colonel");
    }

    let list = ["grant", "list", "--group", "trial"];
    let listed = json_of(&home.terminal_cmd(None, &[&list[..], &["--json", "--relayed"]].concat()));
    let entries = listed["grants"].as_array().unwrap();
    assert_eq!(entries.len(), 2, "{listed}");
    assert!(entries.iter().all(|entry| entry["relayed_by"] == "colonel"));
    let all = json_of(&home.terminal_cmd(None, &[&list[..], &["--json"]].concat()));
    assert_eq!(all["grants"].as_array().unwrap().len(), 3, "{all}");

    let bodies: Vec<String> = home.ok(LIEUTENANT, &["inbox"])["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|message| {
            format!(
                "{}: {}",
                message["sender"].as_str().unwrap(),
                message["body"].as_str().unwrap()
            )
        })
        .collect();
    assert!(
        bodies.iter().any(|body| body.starts_with("colonel: ")
            && body.contains("for the general, relayed by colonel")),
        "{bodies:?}"
    );
    assert!(
        bodies
            .iter()
            .any(|body| body.starts_with("general: ") && !body.contains("relayed by")),
        "{bodies:?}"
    );
}

#[test]
fn history_preserves_unknown_writers_and_the_standing_grant_migration() {
    let home = Home::new();
    home.apply_roster("trial");
    // No current CLI can issue a positive standing grant. Seed older records.
    home.sql(
        "INSERT INTO group_grant
        (group_id,id,effect,target_kind,target,class,workspace,lifetime,
         source,entered_at,origin,revoked_at,revoked_by)
        VALUES ('trial',1,'grant','rank','lieutenant','land','all','standing',
                'old',100,'house_file',200,'migration'),
               ('trial',2,'grant','rank','lieutenant','ship','all','day',
                'old',100,'room',200,NULL),
               ('trial',3,'grant','rank','lieutenant','land','all','standing',
                'old',100,'house_file',NULL,'orphan');
         UPDATE group_grant SET entered_by = ' ', revoked_by = '' WHERE id = 2;",
    );
    let history = json_of(&home.terminal_cmd(
        None,
        &["grant", "list", "--history", "--group", "trial", "--json"],
    ));
    let rows = history["grants"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0]["entered_via"], "unknown");
    assert_eq!(rows[0]["revoked_via"], "migration");
    assert_eq!(rows[1]["entered_via"], "unknown");
    assert_eq!(rows[1]["relayed_by"], json!(null));
    assert_eq!(rows[1]["revoked"], true);
    assert_eq!(rows[2]["revoked"], false);
    assert_eq!(rows[2]["revoked_by"], json!(null));
    assert_eq!(rows[2]["revoked_via"], json!(null));
    assert_eq!(rows[1]["revoked_via"], "unknown");
    let active =
        json_of(&home.terminal_cmd(None, &["grant", "list", "--group", "trial", "--json"]));
    assert_eq!(active["grants"], json!([]));
}

#[test]
fn grant_success_output_obeys_terminal_environment_and_json_flag() {
    for (terminal, setting, flag, human) in [
        (true, "auto", false, true),
        (true, "human", true, false),
        (false, "human", false, true),
        (false, "human", true, false),
        (false, "json", false, false),
        (false, "auto", false, false),
    ] {
        let home = Home::new();
        home.apply_roster("trial");
        let cases: [(&[&str], &str, &str); 4] = [
            (
                &[
                    "add",
                    "--to",
                    "lieutenant",
                    "--class",
                    "design",
                    "--workspace",
                    "site",
                    "--limit",
                    "review only",
                ],
                "grant 1: design to lieutenant in site; limit: review only; for the general, relayed by colonel",
                "effect",
            ),
            (
                &[
                    "withhold",
                    "--to",
                    "lieutenant",
                    "--class",
                    "land",
                    "--workspace",
                    "site",
                ],
                "withhold 2: land to lieutenant in site; for the general, relayed by colonel",
                "effect",
            ),
            (
                &[
                    "check",
                    "--seat",
                    "lieutenant",
                    "--class",
                    "design",
                    "--workspace",
                    "site",
                ],
                "lieutenant may settle design in site (grant 1, relayed by colonel); limit: review only",
                "allowed",
            ),
            (&["revoke", "1"], "Revoked grant 1.", "revoked"),
        ];
        for (args, expected, json_key) in cases {
            let mut cmd = home.command(Some(COLONEL));
            cmd.env("FORMATION_FORMAT", setting)
                .args(["grant"])
                .args(args)
                .args(["--group", "trial"]);
            if args[0] != "check" {
                cmd.args(["--as", "colonel"]);
                if args[0] != "revoke" {
                    cmd.args(["--source", "test"]);
                }
            }
            if flag {
                cmd.arg("--json");
            }
            let stdout = if terminal {
                let out = support::on_terminal(cmd);
                assert!(out.status.success(), "{}", out.stderr);
                out.stdout
            } else {
                let out = support::SpawnedChild::spawn(&mut cmd)
                    .wait_within(std::time::Duration::from_secs(10));
                assert!(
                    out.status.success(),
                    "{}",
                    String::from_utf8_lossy(&out.stderr)
                );
                String::from_utf8(out.stdout).unwrap()
            };
            if human {
                assert_eq!(stdout.trim(), expected, "{args:?}");
            } else {
                let value: serde_json::Value = serde_json::from_str(&stdout).unwrap();
                assert!(!value[json_key].is_null(), "{args:?}: {value}");
            }
        }
    }
}
