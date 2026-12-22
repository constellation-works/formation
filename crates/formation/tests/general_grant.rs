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
    COLONEL, Home, json_of, refused, terminal_readable_refused, terminal_refused,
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
                "grant 1: design to lieutenant in site; limit: review only",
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
                "withhold 2: land to lieutenant in site",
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
                "lieutenant may settle design in site (grant 1); limit: review only",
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
